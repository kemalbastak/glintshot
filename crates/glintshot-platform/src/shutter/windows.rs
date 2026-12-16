use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::{LogicalRect, MonitorInfo};
use glintshot_core::shutter::flash_alpha;
use glintshot_core::system::ShutterEffect;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, HBRUSH, WHITE_BRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_TOPMOST, LWA_ALPHA, MSG,
    PM_REMOVE, PeekMessageW, RegisterClassW, SET_WINDOW_POS_FLAGS, SPI_GETCLIENTAREAANIMATION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetLayeredWindowAttributes, SetWindowDisplayAffinity,
    SetWindowPos, SystemParametersInfoW, UnregisterClassW, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, Error, PCWSTR, w};

use super::win_layered::layered_alpha;
use super::{FLASH_THREAD, FlashNumber, STEP_MS, motion_reduced};
use crate::win_error::os_error;
use crate::window_native::win_policy::{SHOW_ON_TOP, WindowPx};

const CLASS_NAME: PCWSTR = w!("GlintshotShutter");

unsafe extern "system" fn window_proc(
    window: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(window, msg, wparam, lparam) }
}

struct WindowClass(HINSTANCE);

impl WindowClass {
    fn register() -> Result<Self, PlatformError> {
        let instance = unsafe { GetModuleHandleW(None) }
            .map_err(os_error("module_handle"))?
            .into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hbrBackground: HBRUSH(unsafe { GetStockObject(WHITE_BRUSH) }.0),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if unsafe { RegisterClassW(&class) } == 0 {
            return Err(os_error("register_flash_class")(Error::from_thread()));
        }
        Ok(Self(instance))
    }
}

impl Drop for WindowClass {
    fn drop(&mut self) {
        if let Err(error) = unsafe { UnregisterClassW(CLASS_NAME, Some(self.0)) } {
            tracing::warn!(code = "flash_class_left", os_code = error.code().0);
        }
    }
}

struct FlashWindow<'a> {
    window: HWND,
    _class: &'a WindowClass,
}

impl<'a> FlashWindow<'a> {
    fn create(class: &'a WindowClass, place: WindowPx) -> Result<Self, PlatformError> {
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW,
                CLASS_NAME,
                PCWSTR::null(),
                WS_POPUP,
                place.x,
                place.y,
                place.width,
                place.height,
                None,
                None,
                Some(class.0),
                None,
            )
        }
        .map_err(os_error("create_flash_window"))?;
        let created = Self {
            window,
            _class: class,
        };
        if let Err(error) = unsafe { SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE) } {
            tracing::warn!(code = "flash_in_captures", os_code = error.code().0);
        }
        Ok(created)
    }

    fn set_alpha(&self, alpha: f64) -> Result<(), PlatformError> {
        let opacity = layered_alpha(alpha);
        unsafe { SetLayeredWindowAttributes(self.window, COLORREF(0), opacity, LWA_ALPHA) }
            .map_err(os_error("fade_flash"))
    }

    fn show(&self) -> Result<(), PlatformError> {
        let flags = SET_WINDOW_POS_FLAGS(SHOW_ON_TOP);
        unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) }
            .map_err(os_error("show_flash"))
    }

    fn pump(&self) {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, Some(self.window), 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
    }
}

impl Drop for FlashWindow<'_> {
    fn drop(&mut self) {
        if let Err(error) = unsafe { DestroyWindow(self.window) } {
            tracing::warn!(code = "flash_window_left", os_code = error.code().0);
        }
    }
}

#[derive(Default)]
struct Shared {
    number: FlashNumber,
    only_window: Mutex<()>,
}

impl Shared {
    fn wait_for_window(&self) -> MutexGuard<'_, ()> {
        self.only_window
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self, number: u64, started: Instant, place: WindowPx) {
        let _only = self.wait_for_window();
        if let Err(error) = self.fade(number, started, place) {
            tracing::warn!(code = "flash_failed", error = %error);
        }
        self.number.settle(number);
    }

    fn alpha(&self, number: u64, started: Instant) -> Option<f64> {
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let alpha = flash_alpha(ms);
        (alpha > 0.0 && self.number.is_current(number)).then_some(alpha)
    }

    fn fade(&self, number: u64, started: Instant, place: WindowPx) -> Result<(), PlatformError> {
        let Some(alpha) = self.alpha(number, started) else {
            return Ok(());
        };
        let class = WindowClass::register()?;
        let window = FlashWindow::create(&class, place)?;
        window.set_alpha(alpha)?;
        window.show()?;
        tracing::debug!(
            code = "flash_shown",
            width = place.width,
            height = place.height
        );
        loop {
            window.pump();
            thread::sleep(Duration::from_millis(STEP_MS));
            let Some(alpha) = self.alpha(number, started) else {
                return Ok(());
            };
            window.set_alpha(alpha)?;
        }
    }
}

#[derive(Default)]
pub struct LayeredShutter {
    shared: Arc<Shared>,
}

impl LayeredShutter {
    pub fn new() -> Self {
        Self::default()
    }
}

fn client_area_animation() -> windows::core::Result<bool> {
    let mut animated = BOOL::default();
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut animated).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }?;
    Ok(animated.as_bool())
}

impl ShutterEffect for LayeredShutter {
    fn reduces_motion(&self) -> bool {
        motion_reduced(client_area_animation().map(|animated| !animated))
    }

    fn flash(&self, area: LogicalRect, monitor: &MonitorInfo) {
        let place = WindowPx::new(area, monitor);
        let number = self.shared.number.raise();
        let started = Instant::now();
        let shared = Arc::clone(&self.shared);
        let spawned = thread::Builder::new()
            .name(FLASH_THREAD.to_owned())
            .spawn(move || shared.run(number, started, place));
        if let Err(error) = spawned {
            tracing::warn!(code = "flash_thread_failed", error = %error);
        }
    }

    fn stop(&self) {
        if let Some(number) = self.shared.number.raise_if_busy() {
            let _gone = self.shared.wait_for_window();
            self.shared.number.settle(number);
        }
    }
}
