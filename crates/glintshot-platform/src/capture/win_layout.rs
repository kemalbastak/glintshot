use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use glintshot_core::capture::window_list::RawWindow;
use glintshot_core::capture::{
    CaptureError, Frame, check_capture_budget, check_monitor_budget, validate_frame,
    validate_frames,
};
use glintshot_core::geometry::{
    DesktopRect, DesktopSpace, GeometryError, LogicalRect, MonitorId, MonitorInfo, MonitorLayout,
    PhysSize, ScaleFactor, SignedPxRect, to_desktop,
};

pub struct RawMonitor {
    pub id: MonitorId,
    pub name: String,
    pub frame: SignedPxRect,
    pub work: SignedPxRect,
    pub dpi: u32,
    pub primary: bool,
}

const UNSCALED_DPI: f64 = 96.0;

fn to_logical(rect: SignedPxRect, scale: ScaleFactor) -> LogicalRect {
    let points = |px: i64| px as f64 / scale.get();
    LogicalRect {
        x: points(rect.x),
        y: points(rect.y),
        width: points(rect.width),
        height: points(rect.height),
    }
}

fn physical_size(rect: SignedPxRect) -> PhysSize {
    PhysSize {
        width: u32::try_from(rect.width).unwrap_or(0),
        height: u32::try_from(rect.height).unwrap_or(0),
    }
}

fn monitor_info(raw: &RawMonitor) -> Result<MonitorInfo, GeometryError> {
    let scale = ScaleFactor::new(f64::from(raw.dpi) / UNSCALED_DPI)?;
    Ok(MonitorInfo {
        id: raw.id,
        name: raw.name.clone(),
        logical: to_logical(raw.frame, scale),
        physical: physical_size(raw.frame),
        scale,
        work_area: Some(to_logical(raw.work, scale)),
        is_primary: raw.primary,
    })
}

pub fn build_layout(monitors: &[RawMonitor]) -> Result<MonitorLayout, CaptureError> {
    if monitors.is_empty() {
        return Err(CaptureError::NoMonitors);
    }
    let infos = monitors
        .iter()
        .map(monitor_info)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(MonitorLayout::new(infos)?)
}

pub fn handle_id(handle: usize) -> u32 {
    handle as u32
}

pub fn desktop_origin(monitor: &MonitorInfo) -> (i32, i32) {
    let frame = to_desktop(monitor, monitor.logical, DesktopSpace::Pixels);
    (frame.x as i32, frame.y as i32)
}

const BYTES_PER_PIXEL: u64 = 4;

pub fn backend_error(operation: &'static str, detail: &str) -> CaptureError {
    CaptureError::Backend {
        operation,
        detail: detail.to_owned(),
    }
}

pub fn rect_from_edges(left: i32, top: i32, right: i32, bottom: i32) -> SignedPxRect {
    let (x, y) = (i64::from(left), i64::from(top));
    SignedPxRect {
        x,
        y,
        width: i64::from(right) - x,
        height: i64::from(bottom) - y,
    }
}

const DEVICE_PREFIX: &str = r"\\.\";

pub fn device_name(device: &[u16]) -> String {
    let end = device.iter().position(|&unit| unit == 0);
    let name = String::from_utf16_lossy(&device[..end.unwrap_or(device.len())]);
    name.strip_prefix(DEVICE_PREFIX)
        .map_or_else(|| name.clone(), str::to_owned)
}

pub fn timed_capture(
    backend: &'static str,
    monitor: &MonitorInfo,
    capture: impl FnOnce(&MonitorInfo) -> Result<Frame, CaptureError>,
) -> Result<Frame, CaptureError> {
    let started = Instant::now();
    let frame = capture(monitor)?;
    tracing::debug!(
        backend,
        monitor = monitor.id.0,
        width = frame.width,
        height = frame.height,
        capture_ms = started.elapsed().as_secs_f64() * 1_000.0,
        "capture_monitor"
    );
    Ok(frame)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GdiArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub top_down_height: i32,
    pub lines: u32,
    pub bytes: usize,
}

impl GdiArea {
    pub fn new(monitor: &MonitorInfo, frame: SignedPxRect) -> Result<Self, CaptureError> {
        let size = physical_size(frame);
        if size != monitor.physical {
            return Err(CaptureError::SizeMismatch {
                monitor: monitor.id.0,
                expected: monitor.physical,
                actual: size,
            });
        }
        let bytes = check_monitor_budget(monitor)? * BYTES_PER_PIXEL;
        let side = |v: i64| {
            i32::try_from(v).map_err(|_| backend_error("gdi_area", "coordinate out of range"))
        };
        let height = side(frame.height)?;
        Ok(Self {
            x: side(frame.x)?,
            y: side(frame.y)?,
            width: side(frame.width)?,
            height,
            top_down_height: -height,
            lines: size.height,
            bytes: usize::try_from(bytes)
                .map_err(|_| backend_error("gdi_area", "buffer size out of range"))?,
        })
    }

    pub fn check_copied_lines(&self, copied: i32) -> Result<(), CaptureError> {
        if u32::try_from(copied) == Ok(self.lines) {
            Ok(())
        } else {
            Err(backend_error(
                "gdi_read_pixels",
                "not all lines were copied",
            ))
        }
    }
}

pub fn bgra_to_rgba(pixels: &mut [u8]) {
    let (pixels, _) = pixels.as_chunks_mut::<4>();
    for pixel in pixels {
        pixel.swap(0, 2);
        pixel[3] = u8::MAX;
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum WgcAttempt<T> {
    Finished(Result<T, CaptureError>),
    UseGdi { cause: String },
}

pub fn fallback_decision<T>(
    attempt: std::thread::Result<Result<T, CaptureError>>,
) -> WgcAttempt<T> {
    match attempt {
        Ok(result @ (Ok(_) | Err(CaptureError::MonitorGone { .. }))) => {
            WgcAttempt::Finished(result)
        }
        Ok(Err(error)) => WgcAttempt::UseGdi {
            cause: error.to_string(),
        },
        Err(_payload) => WgcAttempt::UseGdi {
            cause: "panic".to_owned(),
        },
    }
}

#[derive(Debug, Default)]
pub struct WgcSwitch {
    use_gdi: Mutex<bool>,
}

impl WgcSwitch {
    pub fn capture<T>(
        &self,
        wgc: impl FnOnce() -> Result<T, CaptureError>,
        gdi: impl FnOnce() -> Result<T, CaptureError>,
    ) -> Result<T, CaptureError> {
        let mut use_gdi = self.use_gdi.lock().unwrap_or_else(PoisonError::into_inner);
        if !*use_gdi {
            match fallback_decision(catch_unwind(AssertUnwindSafe(wgc))) {
                WgcAttempt::Finished(result) => return result,
                WgcAttempt::UseGdi { cause } => {
                    *use_gdi = true;
                    tracing::warn!(code = "wgc_failed", cause);
                }
            }
        }
        drop(use_gdi);
        gdi()
    }
}

pub fn capture_layout(
    layout: &MonitorLayout,
    capture: impl Fn(&MonitorInfo) -> Result<Frame, CaptureError> + Sync,
) -> Result<Vec<Frame>, CaptureError> {
    check_capture_budget(layout)?;
    let capture = &capture;
    let results: Vec<Result<Frame, CaptureError>> = std::thread::scope(|scope| {
        let handles: Vec<_> = layout
            .monitors()
            .iter()
            .map(|monitor| scope.spawn(move || capture(monitor)))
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
    let frames = results.into_iter().collect::<Result<Vec<_>, _>>()?;
    validate_frames(layout, &frames)?;
    Ok(frames)
}

pub fn capture_one(
    layout: &MonitorLayout,
    id: MonitorId,
    capture: impl Fn(&MonitorInfo) -> Result<Frame, CaptureError>,
) -> Result<Frame, CaptureError> {
    let gone = CaptureError::MonitorGone { monitor: id.0 };
    let monitor = layout.get(id).ok_or(gone)?;
    check_monitor_budget(monitor)?;
    let frame = capture(monitor)?;
    validate_frame(monitor, &frame)?;
    Ok(frame)
}

pub const TOOL_WINDOW_STYLE: u32 = 0x80;

pub trait WindowProbe {
    fn id(&self) -> u32;
    fn is_visible(&self) -> bool;
    fn is_desktop(&self) -> bool;
    fn pid(&self) -> Option<u32>;
    fn is_minimized(&self) -> bool;
    fn ex_style(&self) -> u32;
    fn has_title(&self) -> bool;
    fn is_cloaked(&self) -> Option<bool>;
    fn frame(&self) -> Option<SignedPxRect>;
}

enum WindowRead {
    Skipped,
    Incomplete,
    Window(RawWindow),
}

fn read_window(probe: &impl WindowProbe, own_pid: u32) -> WindowRead {
    if !probe.is_visible() {
        return WindowRead::Skipped;
    }
    let Some(pid) = probe.pid() else {
        return WindowRead::Incomplete;
    };
    if pid == own_pid || probe.is_desktop() {
        return WindowRead::Skipped;
    }
    let (Some(cloaked), Some(frame)) = (probe.is_cloaked(), probe.frame()) else {
        return WindowRead::Incomplete;
    };
    let tool_window = probe.ex_style() & TOOL_WINDOW_STYLE != 0;
    WindowRead::Window(RawWindow {
        id: probe.id(),
        pid,
        title: None,
        app_name: None,
        bounds: DesktopRect {
            x: frame.x as f64,
            y: frame.y as f64,
            width: frame.width as f64,
            height: frame.height as f64,
        },
        minimized: probe.is_minimized(),
        on_screen: !cloaked,
        overlay_layer: tool_window && !probe.has_title(),
    })
}

pub fn raw_windows<P: WindowProbe>(
    probes: impl IntoIterator<Item = P>,
    own_pid: u32,
) -> Vec<RawWindow> {
    let mut windows = Vec::new();
    let mut incomplete = 0_usize;
    for probe in probes {
        match read_window(&probe, own_pid) {
            WindowRead::Window(window) => windows.push(window),
            WindowRead::Incomplete => incomplete += 1,
            WindowRead::Skipped => {}
        }
    }
    if incomplete > 0 {
        tracing::warn!(code = "window_info_incomplete", incomplete);
    }
    windows
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use glintshot_core::capture::mock::MockCapturer;
    use glintshot_core::capture::window_list::{WindowTarget, window_targets};
    use glintshot_core::capture::{Capturer, ColorProfile};
    use glintshot_core::geometry::{PhysRect, expected_physical};

    use super::*;
    use crate::trace_capture::capture_trace;

    fn px(x: i64, y: i64, width: i64, height: i64) -> SignedPxRect {
        SignedPxRect {
            x,
            y,
            width,
            height,
        }
    }

    fn logical(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
        LogicalRect {
            x,
            y,
            width,
            height,
        }
    }

    fn raw(id: u32, frame: SignedPxRect, work: SignedPxRect, dpi: u32) -> RawMonitor {
        RawMonitor {
            id: MonitorId(id),
            name: format!("DISPLAY{id}"),
            frame,
            work,
            dpi,
            primary: id == 1,
        }
    }

    fn info(
        id: u32,
        logical: LogicalRect,
        (width, height): (u32, u32),
        scale: f64,
        work: LogicalRect,
    ) -> MonitorInfo {
        MonitorInfo {
            id: MonitorId(id),
            name: format!("DISPLAY{id}"),
            logical,
            physical: PhysSize { width, height },
            scale: ScaleFactor::new(scale).unwrap(),
            work_area: Some(work),
            is_primary: id == 1,
        }
    }

    #[test]
    fn a_mixed_dpi_desktop_becomes_a_layout_with_the_taskbars_left_out() {
        let taskbar_left = raw(1, px(0, 0, 3840, 2160), px(72, 0, 3768, 2160), 144);
        let taskbar_bottom_left_of_primary =
            raw(2, px(-1920, 40, 1920, 1080), px(-1920, 40, 1920, 1040), 96);
        let taskbar_hidden = raw(3, px(3840, 0, 1920, 1080), px(3840, 0, 1920, 1080), 120);
        let above_left = raw(
            4,
            px(-2880, -1800, 2880, 1800),
            px(-2880, -1800, 2880, 1704),
            192,
        );
        let layout = build_layout(&[
            above_left,
            taskbar_hidden,
            taskbar_left,
            taskbar_bottom_left_of_primary,
        ])
        .unwrap();
        assert_eq!(
            layout.monitors(),
            [
                info(
                    1,
                    logical(0.0, 0.0, 2560.0, 1440.0),
                    (3840, 2160),
                    1.5,
                    logical(48.0, 0.0, 2512.0, 1440.0),
                ),
                info(
                    2,
                    logical(-1920.0, 40.0, 1920.0, 1080.0),
                    (1920, 1080),
                    1.0,
                    logical(-1920.0, 40.0, 1920.0, 1040.0),
                ),
                info(
                    3,
                    logical(3072.0, 0.0, 1536.0, 864.0),
                    (1920, 1080),
                    1.25,
                    logical(3072.0, 0.0, 1536.0, 864.0),
                ),
                info(
                    4,
                    logical(-1440.0, -900.0, 1440.0, 900.0),
                    (2880, 1800),
                    2.0,
                    logical(-1440.0, -900.0, 1440.0, 852.0),
                ),
            ]
        );
    }

    #[test]
    fn every_windows_scale_gives_back_the_pixels_of_the_monitor() {
        for dpi in [96, 120, 144, 168, 192, 216, 288] {
            for (width, height) in [(1366, 768), (1920, 1200), (2560, 1440), (5120, 2880)] {
                let frame = px(-1367, 1081, width, height);
                let layout = build_layout(&[raw(1, frame, frame, dpi)]).unwrap();
                let monitor = &layout.monitors()[0];
                let expected = PhysSize {
                    width: width as u32,
                    height: height as u32,
                };
                assert_eq!(monitor.physical, expected, "{dpi}");
                assert_eq!(expected_physical(monitor), expected, "{dpi} {width}");
                assert_eq!(
                    to_desktop(monitor, monitor.logical, DesktopSpace::Pixels),
                    DesktopRect {
                        x: -1367.0,
                        y: 1081.0,
                        width: width as f64,
                        height: height as f64,
                    },
                    "{dpi} {width}"
                );
            }
        }
    }

    #[test]
    fn unusable_monitors_are_refused() {
        let good = px(0, 0, 1920, 1080);
        assert_eq!(build_layout(&[]), Err(CaptureError::NoMonitors));
        assert_eq!(
            build_layout(&[raw(1, good, good, 0)]),
            Err(CaptureError::Geometry(GeometryError::InvalidScale))
        );
        assert_eq!(
            build_layout(&[raw(5, px(0, 0, -1920, 1080), good, 96)]),
            Err(CaptureError::Geometry(GeometryError::ZeroSize { id: 5 }))
        );
        assert_eq!(
            build_layout(&[raw(1, good, good, 96), raw(1, good, good, 96)]),
            Err(CaptureError::Geometry(GeometryError::DuplicateMonitor {
                id: 1
            }))
        );
    }

    fn only_monitor(frame: SignedPxRect, dpi: u32) -> MonitorInfo {
        build_layout(&[raw(1, frame, frame, dpi)])
            .unwrap()
            .monitors()[0]
            .clone()
    }

    #[test]
    fn a_handle_is_known_by_its_low_32_bits() {
        assert_eq!(handle_id(0x0001_0005), 0x0001_0005);
        assert_eq!(handle_id(0xffff_ffff_8001_0005), 0x8001_0005);
    }

    #[test]
    fn the_desktop_origin_of_a_monitor_is_in_pixels() {
        let left = only_monitor(px(-2560, 1081, 2560, 1440), 168);
        assert_eq!(desktop_origin(&left), (-2560, 1081));
    }

    #[test]
    fn a_gdi_copy_is_top_down_with_four_bytes_per_pixel() {
        let frame = px(-1367, 40, 1366, 768);
        assert_eq!(
            GdiArea::new(&only_monitor(frame, 120), frame),
            Ok(GdiArea {
                x: -1367,
                y: 40,
                width: 1366,
                height: 768,
                top_down_height: -768,
                lines: 768,
                bytes: 4_196_352,
            })
        );
    }

    #[test]
    fn a_gdi_copy_is_refused_when_the_monitor_changed_or_is_too_large() {
        let monitor = only_monitor(px(0, 0, 1920, 1080), 96);
        for (width, height) in [(1920, 1081), (1919, 1080)] {
            assert_eq!(
                GdiArea::new(&monitor, px(0, 0, width, height)),
                Err(CaptureError::SizeMismatch {
                    monitor: 1,
                    expected: PhysSize {
                        width: 1920,
                        height: 1080
                    },
                    actual: PhysSize {
                        width: width as u32,
                        height: height as u32
                    },
                })
            );
        }
        let huge = px(0, 0, 20_000, 10_001);
        assert_eq!(
            GdiArea::new(&only_monitor(huge, 96), huge),
            Err(CaptureError::TooLarge {
                total_pixels: 200_020_000,
                limit: 200_000_000
            })
        );
    }

    #[test]
    fn a_gdi_copy_with_missing_lines_is_an_error() {
        let frame = px(0, 0, 4, 3);
        let area = GdiArea::new(&only_monitor(frame, 96), frame).unwrap();
        assert_eq!(area.check_copied_lines(3), Ok(()));
        for copied in [-1, 0, 2] {
            assert!(
                matches!(
                    area.check_copied_lines(copied),
                    Err(CaptureError::Backend {
                        operation: "gdi_read_pixels",
                        ..
                    })
                ),
                "{copied}"
            );
        }
    }

    #[test]
    fn gdi_pixels_become_opaque_rgba() {
        let mut pixels = [10, 20, 30, 0, 40, 50, 60, 128];
        bgra_to_rgba(&mut pixels);
        assert_eq!(pixels, [30, 20, 10, 255, 60, 50, 40, 255]);
    }

    fn broken() -> CaptureError {
        CaptureError::Backend {
            operation: "wgc",
            detail: "no device".to_owned(),
        }
    }

    const GONE: CaptureError = CaptureError::MonitorGone { monitor: 7 };

    #[test]
    fn fallback_table() {
        let panicked: std::thread::Result<Result<u8, CaptureError>> = Err(Box::new("SENTINEL"));
        let cases = [
            (Ok(Ok(5)), WgcAttempt::Finished(Ok(5))),
            (Ok(Err(GONE)), WgcAttempt::Finished(Err(GONE))),
            (
                Ok(Err(broken())),
                WgcAttempt::UseGdi {
                    cause: "wgc failed: no device".to_owned(),
                },
            ),
            (
                panicked,
                WgcAttempt::UseGdi {
                    cause: "panic".to_owned(),
                },
            ),
        ];
        for (attempt, expected) in cases {
            assert_eq!(fallback_decision(attempt), expected);
        }
    }

    #[test]
    fn wgc_is_used_until_it_breaks() {
        let switch = WgcSwitch::default();
        let (results, log) = capture_trace(|| {
            [
                switch.capture(|| Ok("wgc"), || Ok("gdi")),
                switch.capture(|| Err(GONE), || Ok("gdi")),
                switch.capture(|| Ok("wgc"), || Ok("gdi")),
            ]
        });
        assert_eq!(results, [Ok("wgc"), Err(GONE), Ok("wgc")]);
        assert_eq!(log, "");
    }

    #[test]
    fn a_broken_wgc_is_never_tried_again_and_logged_once() {
        let failures: [fn() -> Result<&'static str, CaptureError>; 2] =
            [|| Err(broken()), || panic!("SENTINEL")];
        for failing in failures {
            let switch = WgcSwitch::default();
            let (results, log) = capture_trace(|| {
                [
                    switch.capture(failing, || Ok("gdi")),
                    switch.capture(|| Ok("wgc"), || Ok("gdi")),
                    switch.capture(|| Ok("wgc"), || Err(GONE)),
                ]
            });
            assert_eq!(results, [Ok("gdi"), Ok("gdi"), Err(GONE)]);
            assert_eq!(log.matches("wgc_failed").count(), 1, "{log}");
            assert!(!log.contains("SENTINEL"), "{log}");
        }
    }

    #[test]
    fn monitors_waiting_for_a_broken_wgc_go_straight_to_gdi() {
        let switch = WgcSwitch::default();
        let attempts = AtomicUsize::new(0);
        let start = Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    let result = switch.capture(
                        || {
                            attempts.fetch_add(1, Ordering::SeqCst);
                            std::thread::sleep(Duration::from_millis(20));
                            Err(broken())
                        },
                        || Ok("gdi"),
                    );
                    assert_eq!(result, Ok("gdi"));
                });
            }
        });
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    fn small_desktop() -> MonitorLayout {
        let primary = px(0, 0, 30, 18);
        let right = px(30, 0, 25, 15);
        let left = px(-28, 0, 28, 14);
        build_layout(&[
            raw(1, primary, primary, 144),
            raw(2, right, right, 120),
            raw(3, left, left, 168),
        ])
        .unwrap()
    }

    fn frame_of(monitor: &MonitorInfo, width: u32) -> Result<Frame, CaptureError> {
        let height = monitor.physical.height;
        let pixels = vec![0; width as usize * height as usize * 4];
        Frame::new(monitor.id, width, height, ColorProfile::Srgb, pixels)
    }

    fn full_frame(monitor: &MonitorInfo) -> Result<Frame, CaptureError> {
        frame_of(monitor, monitor.physical.width)
    }

    #[test]
    fn mock_frames_match_logical_times_scale_at_windows_scales() {
        let layout = small_desktop();
        let frames = MockCapturer::new(layout.clone())
            .capture_all(&layout)
            .unwrap();
        let sizes: Vec<_> = frames.iter().map(|f| (f.width, f.height)).collect();
        assert_eq!(sizes, [(30, 18), (25, 15), (28, 14)]);
        assert_eq!(validate_frames(&layout, &frames), Ok(()));
    }

    #[test]
    fn all_monitors_are_captured_at_the_same_time() {
        let layout = small_desktop();
        let started = AtomicUsize::new(0);
        let deadline = Instant::now() + Duration::from_secs(5);
        let frames = capture_layout(&layout, |monitor| {
            started.fetch_add(1, Ordering::SeqCst);
            while started.load(Ordering::SeqCst) < 3 {
                if Instant::now() > deadline {
                    return Err(broken());
                }
                std::thread::yield_now();
            }
            full_frame(monitor)
        })
        .unwrap();
        let ids: Vec<u32> = frames.iter().map(|frame| frame.monitor.0).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn a_layout_capture_fails_when_one_monitor_fails() {
        let layout = small_desktop();
        let second = |broken: fn(&MonitorInfo) -> Result<Frame, CaptureError>| {
            capture_layout(&layout, |monitor| {
                if monitor.id == MonitorId(2) {
                    broken(monitor)
                } else {
                    full_frame(monitor)
                }
            })
        };
        assert_eq!(second(|_| Err(GONE)), Err(GONE));
        assert!(matches!(
            second(|_| panic!("SENTINEL")),
            Err(CaptureError::Backend {
                operation: "capture_monitor",
                detail,
            }) if detail == "capture thread panicked"
        ));
        assert!(matches!(
            second(|monitor| frame_of(monitor, 24)),
            Err(CaptureError::SizeMismatch { monitor: 2, .. })
        ));
    }

    #[test]
    fn one_monitor_is_captured_and_checked() {
        let layout = small_desktop();
        let frame = capture_one(&layout, MonitorId(3), full_frame).unwrap();
        assert_eq!((frame.monitor, frame.width), (MonitorId(3), 28));
        assert_eq!(capture_one(&layout, MonitorId(7), full_frame), Err(GONE));
        assert!(matches!(
            capture_one(&layout, MonitorId(2), |monitor| frame_of(monitor, 24)),
            Err(CaptureError::SizeMismatch { monitor: 2, .. })
        ));
    }

    #[test]
    fn captures_above_the_pixel_limit_never_start() {
        let (left, right) = (px(0, 0, 10_000, 10_000), px(10_000, 0, 10_000, 10_001));
        let layout = build_layout(&[raw(1, left, left, 96), raw(2, right, right, 96)]).unwrap();
        let never = |_: &MonitorInfo| -> Result<Frame, CaptureError> { Err(broken()) };
        assert!(matches!(
            capture_layout(&layout, never),
            Err(CaptureError::TooLarge {
                total_pixels: 200_010_000,
                ..
            })
        ));
        let huge = px(0, 0, 20_000, 10_001);
        let layout = build_layout(&[raw(1, huge, huge, 96)]).unwrap();
        assert!(matches!(
            capture_one(&layout, MonitorId(1), never),
            Err(CaptureError::TooLarge {
                total_pixels: 200_020_000,
                ..
            })
        ));
    }

    #[test]
    fn edges_become_a_rect_without_overflow() {
        assert_eq!(
            rect_from_edges(-1920, 40, 0, 1120),
            px(-1920, 40, 1920, 1080)
        );
        assert_eq!(
            rect_from_edges(i32::MIN, i32::MAX, i32::MAX, i32::MIN),
            px(-2_147_483_648, 2_147_483_647, 4_294_967_295, -4_294_967_295)
        );
    }

    #[test]
    fn a_device_name_ends_at_the_first_zero_and_loses_its_prefix() {
        let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
        for (device, expected) in [
            ("\\\\.\\DISPLAY12\0\0old", "DISPLAY12"),
            ("\\\\.\\DISPLAY1", "DISPLAY1"),
            ("WinDisc\0", "WinDisc"),
            ("\0", ""),
        ] {
            assert_eq!(device_name(&units(device)), expected);
        }
    }

    #[test]
    fn a_frame_is_logged_with_its_backend_and_size_but_not_the_monitor_name() {
        let layout = small_desktop();
        let monitor = &layout.monitors()[1];
        let (frame, log) = capture_trace(|| timed_capture("gdi", monitor, full_frame));
        assert_eq!(frame, full_frame(monitor));
        for part in [
            "backend=\"gdi\"",
            "monitor=2",
            "width=25",
            "height=15",
            "capture_ms=",
        ] {
            assert!(log.contains(part), "{part} in {log}");
        }
        assert!(!log.contains("DISPLAY"), "{log}");

        let (failed, log) = capture_trace(|| timed_capture("gdi", monitor, |_| Err(GONE)));
        assert_eq!((failed, log.as_str()), (Err(GONE), ""));
    }

    const OWN_PID: u32 = 9100;

    #[derive(Clone)]
    struct FakeWindow<'a> {
        id: u32,
        visible: bool,
        desktop: bool,
        pid: Option<u32>,
        minimized: bool,
        ex_style: u32,
        titled: bool,
        cloaked: Option<bool>,
        frame: Option<SignedPxRect>,
        asked: &'a RefCell<Vec<&'static str>>,
    }

    impl FakeWindow<'_> {
        fn answer<T>(&self, question: &'static str, answer: T) -> T {
            self.asked.borrow_mut().push(question);
            answer
        }
    }

    impl WindowProbe for FakeWindow<'_> {
        fn id(&self) -> u32 {
            self.id
        }

        fn is_visible(&self) -> bool {
            self.answer("visible", self.visible)
        }

        fn is_desktop(&self) -> bool {
            self.answer("desktop", self.desktop)
        }

        fn pid(&self) -> Option<u32> {
            self.answer("pid", self.pid)
        }

        fn is_minimized(&self) -> bool {
            self.answer("minimized", self.minimized)
        }

        fn ex_style(&self) -> u32 {
            self.answer("ex_style", self.ex_style)
        }

        fn has_title(&self) -> bool {
            self.answer("title", self.titled)
        }

        fn is_cloaked(&self) -> Option<bool> {
            self.answer("cloaked", self.cloaked)
        }

        fn frame(&self) -> Option<SignedPxRect> {
            self.answer("frame", self.frame)
        }
    }

    fn window<'a>(id: u32, asked: &'a RefCell<Vec<&'static str>>) -> FakeWindow<'a> {
        FakeWindow {
            id,
            visible: true,
            desktop: false,
            pid: Some(1200),
            minimized: false,
            ex_style: 0x0004_0100,
            titled: false,
            cloaked: Some(false),
            frame: Some(px(-12, 4, 800, 600)),
            asked,
        }
    }

    fn raw_window(id: u32) -> RawWindow {
        RawWindow {
            id,
            pid: 1200,
            title: None,
            app_name: None,
            bounds: DesktopRect {
                x: -12.0,
                y: 4.0,
                width: 800.0,
                height: 600.0,
            },
            minimized: false,
            on_screen: true,
            overlay_layer: false,
        }
    }

    #[test]
    fn windows_keep_their_order_and_their_state() {
        let asked = RefCell::default();
        let plain = window(7, &asked);
        let minimized = FakeWindow {
            minimized: true,
            ..window(3, &asked)
        };
        let cloaked = FakeWindow {
            cloaked: Some(true),
            ..window(5, &asked)
        };
        let (windows, log) = capture_trace(|| raw_windows([plain, minimized, cloaked], OWN_PID));
        assert_eq!(
            windows,
            [
                raw_window(7),
                RawWindow {
                    minimized: true,
                    ..raw_window(3)
                },
                RawWindow {
                    on_screen: false,
                    ..raw_window(5)
                },
            ]
        );
        assert!(!asked.borrow().contains(&"title"));
        assert_eq!(log, "");
    }

    #[test]
    fn only_tool_windows_without_a_title_are_overlays() {
        let asked = RefCell::default();
        let cases = [
            (0x80, false, true),
            (0x0800_0088, false, true),
            (0x0800_0088, true, false),
            (0x0800_0008, false, false),
        ];
        for (ex_style, titled, expected) in cases {
            let probe = FakeWindow {
                ex_style,
                titled,
                ..window(1, &asked)
            };
            let windows = raw_windows([probe], OWN_PID);
            assert_eq!(windows[0].overlay_layer, expected, "{ex_style:#x} {titled}");
        }
    }

    #[test]
    fn hidden_own_and_desktop_windows_are_skipped_before_anything_else_is_asked() {
        let asked = RefCell::default();
        let cases = [
            (
                FakeWindow {
                    visible: false,
                    ..window(1, &asked)
                },
                vec!["visible"],
            ),
            (
                FakeWindow {
                    pid: Some(OWN_PID),
                    ..window(2, &asked)
                },
                vec!["visible", "pid"],
            ),
            (
                FakeWindow {
                    desktop: true,
                    ..window(3, &asked)
                },
                vec!["visible", "pid", "desktop"],
            ),
        ];
        for (probe, expected) in cases {
            asked.borrow_mut().clear();
            let (windows, log) = capture_trace(|| raw_windows([probe], OWN_PID));
            assert_eq!(windows, []);
            assert_eq!(*asked.borrow(), expected);
            assert_eq!(log, "");
        }
    }

    #[test]
    fn windows_that_do_not_answer_are_left_out_and_counted() {
        let asked = RefCell::default();
        let silent = [
            FakeWindow {
                pid: None,
                ..window(1, &asked)
            },
            FakeWindow {
                cloaked: None,
                ..window(2, &asked)
            },
            FakeWindow {
                frame: None,
                ..window(3, &asked)
            },
            window(4, &asked),
        ];
        let (windows, log) = capture_trace(|| raw_windows(silent, OWN_PID));
        assert_eq!(windows, [raw_window(4)]);
        assert!(log.contains("window_info_incomplete"), "{log}");
        assert!(log.contains("incomplete=3"), "{log}");
    }

    #[test]
    fn only_real_windows_of_a_mixed_dpi_desktop_become_targets() {
        let primary = px(0, 0, 3840, 2160);
        let right = px(3840, 0, 1920, 1080);
        let layout =
            build_layout(&[raw(1, primary, primary, 144), raw(2, right, right, 120)]).unwrap();
        let asked = RefCell::default();
        let at = |id, frame| FakeWindow {
            frame: Some(frame),
            ..window(id, &asked)
        };
        let windows = raw_windows(
            [
                at(1, px(3840, 0, 960, 1040)),
                FakeWindow {
                    cloaked: Some(true),
                    ..at(2, px(400, 300, 1200, 900))
                },
                FakeWindow {
                    ex_style: TOOL_WINDOW_STYLE,
                    ..at(3, px(400, 300, 120, 60))
                },
                FakeWindow {
                    minimized: true,
                    ..at(4, px(400, 300, 160, 28))
                },
                at(5, px(100, 100, 0, 0)),
                at(6, px(-7, -7, 3854, 2126)),
            ],
            OWN_PID,
        );
        let target = |id, monitor, width, height| WindowTarget {
            id,
            monitor: MonitorId(monitor),
            rect: PhysRect {
                x: 0,
                y: 0,
                width,
                height,
            },
        };
        assert_eq!(
            window_targets(&windows, &layout, DesktopSpace::Pixels, OWN_PID),
            [target(1, 2, 960, 1040), target(6, 1, 3840, 2119)]
        );
    }
}
