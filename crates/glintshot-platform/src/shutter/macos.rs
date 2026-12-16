use std::cell::RefCell;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use glintshot_core::clock::Clock;
use glintshot_core::geometry::{LogicalRect, MonitorInfo};
use glintshot_core::system::ShutterEffect;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, exception};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSWindow, NSWindowSharingType, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::NSRect;
use objc2_quartz_core::CATransaction;

use super::motion_reduced;
use super::steps::{FlashDeps, FlashWindow, SteppedFlash};
use crate::main_thread::MainThreadRunner;
use crate::window_native::{NativeWindow, NsWindowHandle, apply_policy, overlay_policy};

thread_local! {
    static FLASH: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
}

struct MainWindow;

fn create_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::ZERO,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setBackgroundColor(Some(&NSColor::whiteColor()));
    window.setOpaque(false);
    window.setHasShadow(false);
    window.setIgnoresMouseEvents(true);
    window.setSharingType(NSWindowSharingType::None);
    window
}

impl FlashWindow for MainWindow {
    fn open(&self, area: LogicalRect, alpha: f64) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let window = create_window(mtm);
        let raw = Retained::as_ptr(&window).cast_mut().cast();
        let Some(handle) = (unsafe { NsWindowHandle::from_raw(raw) }) else {
            return false;
        };
        apply_policy(&handle, &overlay_policy());
        handle.set_frame_exact(area);
        handle.set_alpha(alpha);
        handle.order_front_regardless();
        CATransaction::flush();
        FLASH.set(Some(window));
        true
    }

    fn set_alpha(&self, alpha: f64) {
        FLASH.with_borrow(|slot| {
            if let Some(window) = slot {
                window.setAlphaValue(alpha);
            }
        });
    }

    fn close(&self) {
        if let Some(window) = FLASH.take() {
            window.close();
        }
    }
}

pub struct MacShutter {
    flash: SteppedFlash,
}

impl MacShutter {
    pub fn new(runner: Arc<dyn MainThreadRunner>, clock: Arc<dyn Clock>) -> Self {
        Self {
            flash: SteppedFlash::new(FlashDeps {
                runner,
                window: Arc::new(MainWindow),
                clock,
                sleep: Arc::new(|ms| thread::sleep(Duration::from_millis(ms))),
            }),
        }
    }
}

impl ShutterEffect for MacShutter {
    fn reduces_motion(&self) -> bool {
        motion_reduced(exception::catch(AssertUnwindSafe(|| {
            NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
        })))
    }

    fn flash(&self, area: LogicalRect, _monitor: &MonitorInfo) {
        self.flash.flash(area);
    }

    fn stop(&self) {
        self.flash.stop();
    }
}
