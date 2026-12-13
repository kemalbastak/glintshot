use std::mem::size_of;

use glintshot_core::capture::window_list::RawWindow;
use glintshot_core::capture::{CaptureError, Capturer, ColorProfile, Frame};
use glintshot_core::geometry::{
    DesktopSpace, MAX_MONITORS, MonitorId, MonitorInfo, MonitorLayout, SignedPxRect,
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW,
    HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFOEXW, MonitorFromPoint,
    ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetShellWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use super::win_layout::{
    GdiArea, RawMonitor, TOOL_WINDOW_STYLE, WgcSwitch, WindowProbe, backend_error, bgra_to_rgba,
    build_layout, capture_layout, capture_one, desktop_origin, device_name, handle_id, raw_windows,
    rect_from_edges, timed_capture,
};

const MAX_LISTED_WINDOWS: usize = 4_096;

const _: () = assert!(TOOL_WINDOW_STYLE == WS_EX_TOOLWINDOW.0);

#[derive(Debug, Default)]
pub struct WindowsCapturer {
    wgc: WgcSwitch,
}

impl WindowsCapturer {
    pub fn new() -> Self {
        Self::default()
    }

    fn capture_frame(&self, monitor: &MonitorInfo) -> Result<Frame, CaptureError> {
        self.wgc.capture(
            || timed_capture("wgc", monitor, capture_wgc),
            || timed_capture("gdi", monitor, capture_gdi),
        )
    }
}

impl Capturer for WindowsCapturer {
    fn monitors(&self) -> Result<MonitorLayout, CaptureError> {
        let monitors = list_monitors()?
            .into_iter()
            .map(raw_monitor)
            .collect::<Result<Vec<_>, _>>()?;
        build_layout(&monitors)
    }

    fn capture_all(&self, layout: &MonitorLayout) -> Result<Vec<Frame>, CaptureError> {
        capture_layout(layout, |monitor| self.capture_frame(monitor))
    }

    fn capture_monitor(
        &self,
        layout: &MonitorLayout,
        id: MonitorId,
    ) -> Result<Frame, CaptureError> {
        capture_one(layout, id, |monitor| self.capture_frame(monitor))
    }

    fn windows(&self, _layout: &MonitorLayout) -> Result<Vec<RawWindow>, CaptureError> {
        let shell = unsafe { GetShellWindow() };
        let probes = list_windows()?
            .into_iter()
            .map(|window| Win32Window { window, shell });
        Ok(raw_windows(probes, std::process::id()))
    }

    fn desktop_space(&self) -> DesktopSpace {
        DesktopSpace::Pixels
    }
}

fn failed<E: std::fmt::Display>(operation: &'static str) -> impl Fn(E) -> CaptureError {
    move |error| backend_error(operation, &error.to_string())
}

fn gone(monitor: &MonitorInfo) -> CaptureError {
    CaptureError::MonitorGone {
        monitor: monitor.id.0,
    }
}

fn signed_rect(rect: RECT) -> SignedPxRect {
    rect_from_edges(rect.left, rect.top, rect.right, rect.bottom)
}

fn monitor_id(monitor: HMONITOR) -> MonitorId {
    MonitorId(handle_id(monitor.0.addr()))
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    state: LPARAM,
) -> BOOL {
    let found = unsafe { &mut *(state.0 as *mut Vec<HMONITOR>) };
    if found.len() < found.capacity() {
        found.push(monitor);
    }
    TRUE
}

fn list_monitors() -> Result<Vec<HMONITOR>, CaptureError> {
    let mut found: Vec<HMONITOR> = Vec::with_capacity(MAX_MONITORS + 1);
    let state = LPARAM(&raw mut found as isize);
    unsafe { EnumDisplayMonitors(None, None, Some(collect_monitor), state) }
        .ok()
        .map_err(failed("monitor_list"))?;
    Ok(found)
}

unsafe extern "system" fn collect_window(window: HWND, state: LPARAM) -> BOOL {
    let found = unsafe { &mut *(state.0 as *mut Vec<HWND>) };
    if found.len() < found.capacity() {
        found.push(window);
    }
    TRUE
}

fn list_windows() -> Result<Vec<HWND>, CaptureError> {
    let mut found: Vec<HWND> = Vec::with_capacity(MAX_LISTED_WINDOWS);
    let state = LPARAM(&raw mut found as isize);
    unsafe { EnumWindows(Some(collect_window), state) }.map_err(failed("window_list"))?;
    Ok(found)
}

fn monitor_details(monitor: HMONITOR) -> Result<MONITORINFOEXW, CaptureError> {
    let mut details = MONITORINFOEXW::default();
    details.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe { GetMonitorInfoW(monitor, (&raw mut details).cast()) }
        .ok()
        .map_err(failed("monitor_info"))?;
    Ok(details)
}

fn raw_monitor(monitor: HMONITOR) -> Result<RawMonitor, CaptureError> {
    let details = monitor_details(monitor)?;
    let (mut dpi, mut vertical_dpi) = (0, 0);
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical_dpi) }
        .map_err(failed("monitor_dpi"))?;
    Ok(RawMonitor {
        id: monitor_id(monitor),
        name: device_name(&details.szDevice),
        frame: signed_rect(details.monitorInfo.rcMonitor),
        work: signed_rect(details.monitorInfo.rcWork),
        dpi,
        primary: details.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

fn capture_wgc(monitor: &MonitorInfo) -> Result<Frame, CaptureError> {
    let (x, y) = desktop_origin(monitor);
    let source = xcap::Monitor::from_point(x, y).map_err(|_| gone(monitor))?;
    if source.id().map_err(failed("monitor_id"))? != monitor.id.0 {
        return Err(gone(monitor));
    }
    let image = source.capture_image().map_err(failed("capture_image"))?;
    let (width, height) = image.dimensions();
    Frame::new(
        monitor.id,
        width,
        height,
        ColorProfile::Srgb,
        image.into_raw(),
    )
}

fn capture_gdi(monitor: &MonitorInfo) -> Result<Frame, CaptureError> {
    let (x, y) = desktop_origin(monitor);
    let handle = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    if handle.is_invalid() || monitor_id(handle) != monitor.id {
        return Err(gone(monitor));
    }
    let frame = signed_rect(monitor_details(handle)?.monitorInfo.rcMonitor);
    let mut pixels = copy_screen(&GdiArea::new(monitor, frame)?)?;
    bgra_to_rgba(&mut pixels);
    Frame::new(
        monitor.id,
        monitor.physical.width,
        monitor.physical.height,
        ColorProfile::Srgb,
        pixels,
    )
}

fn warn_unless(released: bool, object: &'static str) {
    if !released {
        tracing::warn!(code = "gdi_release_failed", object);
    }
}

struct ScreenDc(HDC);

impl ScreenDc {
    fn open() -> Result<Self, CaptureError> {
        let dc = unsafe { GetDC(None) };
        if dc.is_invalid() {
            return Err(backend_error("gdi_screen", "no device context"));
        }
        Ok(Self(dc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        warn_unless(unsafe { ReleaseDC(None, self.0) } == 1, "screen_dc");
    }
}

struct MemoryDc(HDC);

impl MemoryDc {
    fn for_screen(screen: &ScreenDc) -> Result<Self, CaptureError> {
        let dc = unsafe { CreateCompatibleDC(Some(screen.0)) };
        if dc.is_invalid() {
            return Err(backend_error("gdi_memory", "no device context"));
        }
        Ok(Self(dc))
    }
}

impl Drop for MemoryDc {
    fn drop(&mut self) {
        warn_unless(unsafe { DeleteDC(self.0) }.as_bool(), "memory_dc");
    }
}

struct Bitmap(HBITMAP);

impl Bitmap {
    fn for_screen(screen: &ScreenDc, area: &GdiArea) -> Result<Self, CaptureError> {
        let bitmap = unsafe { CreateCompatibleBitmap(screen.0, area.width, area.height) };
        if bitmap.is_invalid() {
            return Err(backend_error("gdi_bitmap", "no bitmap"));
        }
        Ok(Self(bitmap))
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        warn_unless(unsafe { DeleteObject(self.0.into()) }.as_bool(), "bitmap");
    }
}

struct Selection<'a> {
    dc: &'a MemoryDc,
    previous: HGDIOBJ,
}

impl<'a> Selection<'a> {
    fn new(dc: &'a MemoryDc, bitmap: &'a Bitmap) -> Result<Self, CaptureError> {
        let previous = unsafe { SelectObject(dc.0, bitmap.0.into()) };
        if previous.is_invalid() {
            return Err(backend_error("gdi_select", "bitmap not selected"));
        }
        Ok(Self { dc, previous })
    }
}

impl Drop for Selection<'_> {
    fn drop(&mut self) {
        let replaced = unsafe { SelectObject(self.dc.0, self.previous) };
        warn_unless(!replaced.is_invalid(), "selection");
    }
}

fn copy_screen(area: &GdiArea) -> Result<Vec<u8>, CaptureError> {
    let screen = ScreenDc::open()?;
    let bitmap = Bitmap::for_screen(&screen, area)?;
    let memory = MemoryDc::for_screen(&screen)?;
    let selection = Selection::new(&memory, &bitmap)?;
    unsafe {
        BitBlt(
            memory.0,
            0,
            0,
            area.width,
            area.height,
            Some(screen.0),
            area.x,
            area.y,
            SRCCOPY,
        )
    }
    .map_err(failed("gdi_copy"))?;
    drop(selection);

    let mut format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: area.width,
            biHeight: area.top_down_height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0_u8; area.bytes];
    let copied = unsafe {
        GetDIBits(
            memory.0,
            bitmap.0,
            0,
            area.lines,
            Some(pixels.as_mut_ptr().cast()),
            &mut format,
            DIB_RGB_COLORS,
        )
    };
    area.check_copied_lines(copied)?;
    Ok(pixels)
}

struct Win32Window {
    window: HWND,
    shell: HWND,
}

impl WindowProbe for Win32Window {
    fn id(&self) -> u32 {
        handle_id(self.window.0.addr())
    }

    fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.window) }.as_bool()
    }

    fn is_desktop(&self) -> bool {
        self.window == self.shell
    }

    fn pid(&self) -> Option<u32> {
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(self.window, Some(&mut pid)) };
        (thread != 0).then_some(pid)
    }

    fn is_minimized(&self) -> bool {
        unsafe { IsIconic(self.window) }.as_bool()
    }

    fn ex_style(&self) -> u32 {
        unsafe { GetWindowLongW(self.window, GWL_EXSTYLE) }.cast_unsigned()
    }

    fn has_title(&self) -> bool {
        unsafe { GetWindowTextLengthW(self.window) > 0 }
    }

    fn is_cloaked(&self) -> Option<bool> {
        let mut reason = 0_u32;
        let read = unsafe {
            DwmGetWindowAttribute(
                self.window,
                DWMWA_CLOAKED,
                (&raw mut reason).cast(),
                size_of::<u32>() as u32,
            )
        };
        read.is_ok().then_some(reason != 0)
    }

    fn frame(&self) -> Option<SignedPxRect> {
        let mut frame = RECT::default();
        let read = unsafe {
            DwmGetWindowAttribute(
                self.window,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut frame).cast(),
                size_of::<RECT>() as u32,
            )
        };
        read.is_ok().then(|| signed_rect(frame))
    }
}
