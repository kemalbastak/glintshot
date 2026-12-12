use std::ffi::c_void;
use std::num::NonZeroUsize;
use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::time::Instant;

use glintshot_core::capture::window_list::RawWindow;
use glintshot_core::capture::{
    CaptureError, Capturer, ColorProfile, Frame, check_capture_budget, check_monitor_budget,
    validate_frame, validate_frames,
};
use glintshot_core::geometry::{
    DesktopRect, DesktopSpace, LogicalRect, MonitorId, MonitorInfo, MonitorLayout, PhysSize,
    ScaleFactor,
};
use glintshot_core::image_ops::display_p3_to_srgb_in_place;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect,
    CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGContext,
    CGDataProvider, CGImage, CGImageAlphaInfo, CGInterpolationQuality,
    CGPreflightScreenCaptureAccess, CGRectMakeWithDictionaryRepresentation,
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGColorSpaceSRGB, kCGNullWindowID,
    kCGWindowAlpha, kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowNumber,
    kCGWindowOwnerPID,
};

use super::{
    ColorPath, ColorSpaceLog, DisplayColorSpace, color_path, fallback_after_generic_failure,
    icc_description,
};

static COLOR_SPACE_LOG: ColorSpaceLog = ColorSpaceLog::new();

unsafe extern "C-unwind" {
    fn CGDisplayCopyColorSpace(display: u32) -> Option<NonNull<CGColorSpace>>;
}

fn display_space(display: u32) -> Option<CFRetained<CGColorSpace>> {
    let raw = unsafe { CGDisplayCopyColorSpace(display) }?;
    Some(unsafe { CFRetained::from_raw(raw) })
}

fn describe(space: &CGColorSpace) -> DisplayColorSpace {
    let icc = CGColorSpace::icc_data(Some(space)).map(|data| data.to_vec());
    DisplayColorSpace {
        name: CGColorSpace::name(Some(space)).map(|name| name.to_string()),
        icc_description: icc.as_deref().and_then(icc_description),
        icc_len: icc.as_ref().map_or(0, Vec::len),
        wide_gamut: space.is_wide_gamut_rgb(),
    }
}

pub fn display_color_space(display: u32) -> Option<DisplayColorSpace> {
    display_space(display).map(|space| describe(&space))
}

unsafe extern "C-unwind" fn release_shared_pixels(
    info: *mut c_void,
    _data: NonNull<c_void>,
    _size: usize,
) {
    drop(unsafe { Arc::from_raw(info.cast_const().cast::<Vec<u8>>()) });
}

fn convert_generic(
    source: &Arc<Vec<u8>>,
    width: usize,
    height: usize,
    space: &CGColorSpace,
) -> Option<Vec<u8>> {
    let bytes_per_row = width.checked_mul(4)?;
    let len = bytes_per_row.checked_mul(height)?;
    if len == 0 || source.len() != len {
        return None;
    }
    let witness = Arc::into_raw(Arc::clone(source));
    let provider = unsafe {
        CGDataProvider::with_data(
            witness.cast_mut().cast(),
            source.as_ptr().cast(),
            len,
            Some(release_shared_pixels),
        )
    };
    let Some(provider) = provider else {
        drop(unsafe { Arc::from_raw(witness) });
        return None;
    };
    let bitmap_info = CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0);
    let image = unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            bytes_per_row,
            Some(space),
            bitmap_info,
            Some(&provider),
            ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentRelativeColorimetric,
        )
    }?;
    let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let mut out = vec![0_u8; len];
    let context = unsafe {
        CGBitmapContextCreate(
            out.as_mut_ptr().cast(),
            width,
            height,
            8,
            bytes_per_row,
            Some(&srgb),
            bitmap_info.0,
        )
    }?;
    CGContext::set_interpolation_quality(Some(&context), CGInterpolationQuality::None);
    CGContext::draw_image(
        Some(&context),
        CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(width as f64, height as f64),
        ),
        Some(&image),
    );
    drop(context);
    let (pixels, _) = out.as_chunks_mut::<4>();
    for pixel in pixels {
        pixel[3] = u8::MAX;
    }
    Some(out)
}

fn p3_fast_path(mut pixels: Vec<u8>, width: u32) -> Result<Vec<u8>, CaptureError> {
    let workers = std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    display_p3_to_srgb_in_place(&mut pixels, width, workers).map_err(|error| {
        CaptureError::Backend {
            operation: "display_p3_to_srgb",
            detail: error.to_string(),
        }
    })?;
    Ok(pixels)
}

pub(crate) fn apply_color_rule(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    profile: ColorProfile,
    space: Option<&CGColorSpace>,
) -> Result<(Vec<u8>, ColorPath), CaptureError> {
    match color_path(profile) {
        ColorPath::Keep => Ok((pixels, ColorPath::Keep)),
        ColorPath::P3FastPath => Ok((p3_fast_path(pixels, width)?, ColorPath::P3FastPath)),
        ColorPath::Generic => {
            let shared = Arc::new(pixels);
            let converted = space
                .and_then(|space| convert_generic(&shared, width as usize, height as usize, space));
            if let Some(out) = converted {
                return Ok((out, ColorPath::Generic));
            }
            let pixels =
                Arc::try_unwrap(shared).unwrap_or_else(|still_shared| (*still_shared).clone());
            let fallback = fallback_after_generic_failure(profile);
            tracing::warn!(?profile, ?fallback, "color_generic_failed");
            match fallback {
                ColorPath::P3FastPath => Ok((p3_fast_path(pixels, width)?, ColorPath::P3FastPath)),
                ColorPath::Keep | ColorPath::Generic => Ok((pixels, ColorPath::Keep)),
            }
        }
    }
}

pub fn convert_display_pixels(
    monitor: u32,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, ColorProfile, ColorPath), CaptureError> {
    let space = display_space(monitor);
    let profile = match space.as_deref().map(describe) {
        Some(described) => {
            if COLOR_SPACE_LOG.first_sighting(&described) {
                tracing::info!(
                    name = ?described.name,
                    icc_description = ?described.icc_description,
                    icc_len = described.icc_len,
                    wide_gamut = described.wide_gamut,
                    profile = ?described.profile(),
                    "display_color_space"
                );
            }
            described.profile()
        }
        None => {
            tracing::warn!(monitor, "display_color_space_unavailable");
            ColorProfile::Unknown { wide_gamut: false }
        }
    };
    let (pixels, path) = apply_color_rule(pixels, width, height, profile, space.as_deref())?;
    Ok((pixels, profile, path))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorCaptureStats {
    pub monitor: MonitorId,
    pub width: u32,
    pub height: u32,
    pub profile: ColorProfile,
    pub path: ColorPath,
    pub capture_ms: f64,
    pub convert_ms: f64,
}

fn backend(operation: &'static str) -> impl Fn(xcap::XCapError) -> CaptureError {
    move |error| CaptureError::Backend {
        operation,
        detail: error.to_string(),
    }
}

fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1_000.0
}

fn monitor_info(monitor: &xcap::Monitor) -> Result<MonitorInfo, CaptureError> {
    let id = monitor.id().map_err(backend("monitor_id"))?;
    let width = monitor.width().map_err(backend("monitor_width"))?;
    let height = monitor.height().map_err(backend("monitor_height"))?;
    let reported = f64::from(monitor.scale_factor().map_err(backend("monitor_scale"))?);
    let scale = if width == 0 {
        reported
    } else {
        (f64::from(width) * reported).round() / f64::from(width)
    };
    let scale = ScaleFactor::new(scale)?;
    Ok(MonitorInfo {
        id: MonitorId(id),
        name: monitor.name().map_err(backend("monitor_name"))?,
        logical: LogicalRect {
            x: f64::from(monitor.x().map_err(backend("monitor_x"))?),
            y: f64::from(monitor.y().map_err(backend("monitor_y"))?),
            width: f64::from(width),
            height: f64::from(height),
        },
        physical: PhysSize {
            width: (f64::from(width) * scale.get()).round() as u32,
            height: (f64::from(height) * scale.get()).round() as u32,
        },
        scale,
        work_area: None,
        is_primary: monitor.is_primary().map_err(backend("monitor_primary"))?,
    })
}

fn capture_one(
    info: &MonitorInfo,
    monitor: &xcap::Monitor,
) -> Result<(Frame, MonitorCaptureStats), CaptureError> {
    let started = Instant::now();
    let image = monitor.capture_image().map_err(backend("capture_image"))?;
    let capture_ms = elapsed_ms(started);
    let (width, height) = image.dimensions();
    let converting = Instant::now();
    let (pixels, profile, path) =
        convert_display_pixels(info.id.0, image.into_raw(), width, height)?;
    let convert_ms = elapsed_ms(converting);
    let frame = Frame::new(info.id, width, height, profile, pixels)?;
    tracing::debug!(
        monitor = info.id.0,
        width,
        height,
        ?path,
        capture_ms,
        convert_ms,
        "capture_monitor"
    );
    Ok((
        frame,
        MonitorCaptureStats {
            monitor: info.id,
            width,
            height,
            profile,
            path,
            capture_ms,
            convert_ms,
        },
    ))
}

type WindowInfo = CFDictionary<CFString, CFType>;

const NORMAL_LAYER: i64 = 0;

fn info_number(info: &WindowInfo, key: &CFString) -> Option<CFRetained<CFNumber>> {
    info.get(key)?.downcast().ok()
}

fn info_u32(info: &WindowInfo, key: &CFString) -> Option<u32> {
    u32::try_from(info_number(info, key)?.as_i64()?).ok()
}

fn info_bounds(info: &WindowInfo) -> Option<DesktopRect> {
    let bounds = info
        .get(unsafe { kCGWindowBounds })?
        .downcast::<CFDictionary>()
        .ok()?;
    let mut rect = CGRect::default();
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut rect) }.then_some(
        DesktopRect {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        },
    )
}

fn is_transparent(info: &WindowInfo) -> bool {
    info_number(info, unsafe { kCGWindowAlpha })
        .and_then(|alpha| alpha.as_f64())
        .is_some_and(|alpha| alpha <= 0.0)
}

fn raw_window(info: &WindowInfo) -> Option<RawWindow> {
    let layer = info_number(info, unsafe { kCGWindowLayer })?.as_i64()?;
    let on_screen = info
        .get(unsafe { kCGWindowIsOnscreen })
        .and_then(|value| value.downcast::<CFBoolean>().ok())
        .is_some_and(|value| value.as_bool());
    Some(RawWindow {
        id: info_u32(info, unsafe { kCGWindowNumber })?,
        pid: info_u32(info, unsafe { kCGWindowOwnerPID })?,
        title: None,
        app_name: None,
        bounds: info_bounds(info)?,
        minimized: false,
        on_screen,
        overlay_layer: layer != NORMAL_LAYER,
    })
}

fn raw_windows(infos: &CFArray<WindowInfo>) -> Vec<RawWindow> {
    let mut windows = Vec::with_capacity(infos.len());
    let mut incomplete = 0_usize;
    for info in infos.iter().filter(|info| !is_transparent(info)) {
        match raw_window(&info) {
            Some(window) => windows.push(window),
            None => incomplete += 1,
        }
    }
    if incomplete > 0 {
        tracing::warn!(code = "window_info_incomplete", incomplete);
    }
    windows
}

#[derive(Debug, Default, Clone, Copy)]
pub struct XcapCapturer;

impl XcapCapturer {
    pub fn new() -> Self {
        Self
    }

    pub fn capture_all_with_stats(
        &self,
        layout: &MonitorLayout,
    ) -> Result<(Vec<Frame>, Vec<MonitorCaptureStats>), CaptureError> {
        if !CGPreflightScreenCaptureAccess() {
            return Err(CaptureError::PermissionDenied);
        }
        check_capture_budget(layout)?;
        let monitors = xcap::Monitor::all().map_err(backend("monitor_all"))?;
        let mut targets = Vec::with_capacity(layout.monitors().len());
        for info in layout.monitors() {
            let monitor = monitors
                .iter()
                .find(|monitor| monitor.id().ok() == Some(info.id.0))
                .ok_or(CaptureError::MonitorGone { monitor: info.id.0 })?;
            targets.push((info, monitor));
        }

        let results: Vec<Result<(Frame, MonitorCaptureStats), CaptureError>> =
            std::thread::scope(|scope| {
                let handles: Vec<_> = targets
                    .iter()
                    .map(|&(info, monitor)| scope.spawn(move || capture_one(info, monitor)))
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle.join().unwrap_or_else(|_| {
                            Err(CaptureError::Backend {
                                operation: "capture_monitor",
                                detail: "capture thread panicked".to_owned(),
                            })
                        })
                    })
                    .collect()
            });

        let mut frames = Vec::with_capacity(results.len());
        let mut stats = Vec::with_capacity(results.len());
        for result in results {
            let (frame, stat) = result?;
            frames.push(frame);
            stats.push(stat);
        }
        validate_frames(layout, &frames)?;
        Ok((frames, stats))
    }
}

impl Capturer for XcapCapturer {
    fn monitors(&self) -> Result<MonitorLayout, CaptureError> {
        let monitors = xcap::Monitor::all().map_err(backend("monitor_all"))?;
        if monitors.is_empty() {
            return Err(CaptureError::NoMonitors);
        }
        let infos = monitors
            .iter()
            .map(monitor_info)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(MonitorLayout::new(infos)?)
    }

    fn capture_all(&self, layout: &MonitorLayout) -> Result<Vec<Frame>, CaptureError> {
        self.capture_all_with_stats(layout)
            .map(|(frames, _)| frames)
    }

    fn capture_monitor(
        &self,
        layout: &MonitorLayout,
        id: MonitorId,
    ) -> Result<Frame, CaptureError> {
        if !CGPreflightScreenCaptureAccess() {
            return Err(CaptureError::PermissionDenied);
        }
        let gone = CaptureError::MonitorGone { monitor: id.0 };
        let info = layout.get(id).ok_or(gone.clone())?;
        check_monitor_budget(info)?;
        let monitors = xcap::Monitor::all().map_err(backend("monitor_all"))?;
        let monitor = monitors
            .iter()
            .find(|monitor| monitor.id().ok() == Some(id.0))
            .ok_or(gone)?;
        let (frame, _) = capture_one(info, monitor)?;
        validate_frame(info, &frame)?;
        Ok(frame)
    }

    fn windows(&self, _layout: &MonitorLayout) -> Result<Vec<RawWindow>, CaptureError> {
        if !CGPreflightScreenCaptureAccess() {
            return Err(CaptureError::PermissionDenied);
        }
        let options =
            CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let infos = CGWindowListCopyWindowInfo(options, kCGNullWindowID).ok_or_else(|| {
            CaptureError::Backend {
                operation: "window_list",
                detail: "no window information".to_owned(),
            }
        })?;
        let infos = unsafe { CFRetained::cast_unchecked::<CFArray<WindowInfo>>(infos) };
        Ok(raw_windows(&infos))
    }

    fn desktop_space(&self) -> DesktopSpace {
        DesktopSpace::Points
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use objc2_core_graphics::{CGRectCreateDictionaryRepresentation, kCGColorSpaceDisplayP3};

    use super::*;

    fn named(name: &objc2_core_foundation::CFString) -> CFRetained<CGColorSpace> {
        CGColorSpace::with_name(Some(name)).unwrap()
    }

    fn noise(width: usize, height: usize) -> Vec<u8> {
        let mut state = 0x2545_f491_u32;
        (0..width * height * 4)
            .map(|i| {
                if i % 4 == 3 {
                    255
                } else {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    (state >> 24) as u8
                }
            })
            .collect()
    }

    #[test]
    fn colorsync_srgb_space_is_identity() {
        let input = noise(64, 48);
        let space = named(unsafe { kCGColorSpaceSRGB });
        let out = convert_generic(&Arc::new(input.clone()), 64, 48, &space).unwrap();
        assert_eq!(out, input);
    }

    #[test]
    fn colorsync_p3_matches_fast_path_within_2() {
        let (width, height) = (64_usize, 48_usize);
        let input = noise(width, height);
        let space = named(unsafe { kCGColorSpaceDisplayP3 });
        let generic = convert_generic(&Arc::new(input.clone()), width, height, &space).unwrap();
        let mut fast = input;
        display_p3_to_srgb_in_place(&mut fast, width as u32, NonZeroUsize::MIN).unwrap();
        let worst = generic
            .iter()
            .zip(&fast)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 2, "max channel difference {worst}");
    }

    #[test]
    fn generic_conversion_releases_the_shared_pixels() {
        let space = named(unsafe { kCGColorSpaceDisplayP3 });
        let source = Arc::new(noise(16, 16));
        assert!(convert_generic(&source, 16, 16, &space).is_some());
        assert_eq!(Arc::strong_count(&source), 1);
    }

    #[test]
    fn generic_conversion_rejects_mismatched_buffers() {
        let space = named(unsafe { kCGColorSpaceSRGB });
        assert!(convert_generic(&Arc::new(vec![0; 10]), 64, 48, &space).is_none());
        assert!(convert_generic(&Arc::new(Vec::new()), 0, 0, &space).is_none());
    }

    #[test]
    fn color_rule_keeps_srgb_frames_untouched() {
        let input = noise(8, 8);
        let (out, path) = apply_color_rule(input.clone(), 8, 8, ColorProfile::Srgb, None).unwrap();
        assert_eq!(path, ColorPath::Keep);
        assert_eq!(out, input);
    }

    #[test]
    fn color_rule_named_p3_uses_the_fast_path() {
        let input = noise(8, 8);
        let mut expected = input.clone();
        display_p3_to_srgb_in_place(&mut expected, 8, NonZeroUsize::MIN).unwrap();
        let (out, path) = apply_color_rule(input, 8, 8, ColorProfile::DisplayP3, None).unwrap();
        assert_eq!(path, ColorPath::P3FastPath);
        assert_eq!(out, expected);
    }

    #[test]
    fn color_rule_without_a_space_falls_back_by_gamut() {
        let input = noise(8, 8);
        let mut p3 = input.clone();
        display_p3_to_srgb_in_place(&mut p3, 8, NonZeroUsize::MIN).unwrap();
        let wide = apply_color_rule(
            input.clone(),
            8,
            8,
            ColorProfile::Unknown { wide_gamut: true },
            None,
        )
        .unwrap();
        assert_eq!(wide, (p3, ColorPath::P3FastPath));
        let narrow = apply_color_rule(
            input.clone(),
            8,
            8,
            ColorProfile::Unknown { wide_gamut: false },
            None,
        )
        .unwrap();
        assert_eq!(narrow, (input, ColorPath::Keep));
    }

    #[test]
    fn color_rule_unknown_with_a_space_uses_colorsync() {
        let input = noise(8, 8);
        let space = named(unsafe { kCGColorSpaceSRGB });
        let (out, path) = apply_color_rule(
            input.clone(),
            8,
            8,
            ColorProfile::Unknown { wide_gamut: false },
            Some(&space),
        )
        .unwrap();
        assert_eq!(path, ColorPath::Generic);
        assert_eq!(out, input);
    }

    fn window_info(skip: &[&CFString], layer: i32, alpha: f64) -> CFRetained<WindowInfo> {
        let number = CFNumber::new_i64(4_021);
        let pid = CFNumber::new_i32(501);
        let layer = CFNumber::new_i32(layer);
        let alpha = CFNumber::new_f64(alpha);
        let bounds = CGRectCreateDictionaryRepresentation(CGRect::new(
            CGPoint::new(-12.5, 40.0),
            CGSize::new(800.0, 600.0),
        ));
        let entries: [(&CFString, &CFType); 6] = unsafe {
            [
                (kCGWindowNumber, &number),
                (kCGWindowOwnerPID, &pid),
                (kCGWindowLayer, &layer),
                (kCGWindowAlpha, &alpha),
                (kCGWindowBounds, &bounds),
                (kCGWindowIsOnscreen, CFBoolean::new(true)),
            ]
        };
        let (keys, values): (Vec<&CFString>, Vec<&CFType>) = entries
            .into_iter()
            .filter(|(key, _)| !skip.contains(key))
            .unzip();
        CFDictionary::from_slices(&keys, &values)
    }

    fn read(infos: &[CFRetained<WindowInfo>]) -> Vec<RawWindow> {
        raw_windows(&CFArray::from_retained_objects(infos))
    }

    #[test]
    fn window_info_becomes_a_raw_window_without_title_and_app_name() {
        assert_eq!(
            read(&[window_info(&[], 0, 1.0)]),
            [RawWindow {
                id: 4_021,
                pid: 501,
                title: None,
                app_name: None,
                bounds: DesktopRect {
                    x: -12.5,
                    y: 40.0,
                    width: 800.0,
                    height: 600.0
                },
                minimized: false,
                on_screen: true,
                overlay_layer: false,
            }]
        );
    }

    #[test]
    fn windows_outside_the_normal_layer_are_marked() {
        let marked: Vec<bool> = read(&[
            window_info(&[], 25, 1.0),
            window_info(&[], 0, 1.0),
            window_info(&[], -1, 1.0),
        ])
        .into_iter()
        .map(|window| window.overlay_layer)
        .collect();
        assert_eq!(marked, [true, false, true]);
    }

    #[test]
    fn transparent_and_incomplete_windows_are_skipped() {
        let required: [&CFString; 4] = unsafe {
            [
                kCGWindowNumber,
                kCGWindowOwnerPID,
                kCGWindowLayer,
                kCGWindowBounds,
            ]
        };
        let mut infos = vec![window_info(&[], 0, 0.0)];
        infos.extend(required.map(|key| window_info(&[key], 0, 1.0)));
        assert_eq!(read(&infos), []);
        let (alpha, on_screen) = unsafe { (kCGWindowAlpha, kCGWindowIsOnscreen) };
        let optional = read(&[window_info(&[alpha, on_screen], 0, 1.0)]);
        assert_eq!(optional.len(), 1);
        assert!(!optional[0].on_screen);
    }

    #[test]
    fn described_srgb_space_classifies_as_srgb() {
        let space = named(unsafe { kCGColorSpaceSRGB });
        let described = describe(&space);
        assert_eq!(described.name.as_deref(), Some(super::super::CG_NAME_SRGB));
        assert!(!described.wide_gamut);
        assert_eq!(described.profile(), ColorProfile::Srgb);
    }
}
