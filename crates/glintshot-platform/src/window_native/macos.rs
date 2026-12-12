use std::ffi::c_void;
use std::ptr::NonNull;

use glintshot_core::geometry::LogicalRect;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSScreen, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::{NativeWindow, appkit_frame};

pub struct NsWindowHandle {
    window: NonNull<NSWindow>,
}

impl NsWindowHandle {
    #[allow(clippy::missing_safety_doc)]
    pub unsafe fn from_raw(ns_window: *mut c_void) -> Option<Self> {
        NonNull::new(ns_window.cast::<NSWindow>()).map(|window| Self { window })
    }

    pub(crate) fn window(&self) -> Option<Retained<NSWindow>> {
        MainThreadMarker::new()?;
        unsafe { Retained::retain(self.window.as_ptr()) }
    }

    fn with_window(&self, op: &'static str, f: impl FnOnce(&NSWindow, MainThreadMarker)) {
        match MainThreadMarker::new() {
            Some(mtm) => f(unsafe { self.window.as_ref() }, mtm),
            None => tracing::warn!(op, "window_native_not_main_thread"),
        }
    }
}

impl NativeWindow for NsWindowHandle {
    fn set_level(&self, level: isize) {
        self.with_window("set_level", |window, _| window.setLevel(level));
    }

    fn set_collection_behavior(&self, bits: u64) {
        self.with_window("set_collection_behavior", |window, _| {
            window.setCollectionBehavior(NSWindowCollectionBehavior(bits as usize));
        });
    }

    fn set_order_animation(&self, on: bool) {
        self.with_window("set_order_animation", |window, _| {
            window.setAnimationBehavior(if on {
                NSWindowAnimationBehavior::Default
            } else {
                NSWindowAnimationBehavior::None
            });
        });
    }

    fn set_alpha(&self, a: f64) {
        self.with_window("set_alpha", |window, _| window.setAlphaValue(a));
    }

    fn order_front_regardless(&self) {
        self.with_window("order_front_regardless", |window, _| {
            window.orderFrontRegardless();
        });
    }

    fn end_sheet(&self) {
        self.with_window("end_sheet", |window, _| {
            if let Some(sheet) = window.attachedSheet() {
                window.endSheet(&sheet);
            }
        });
    }

    fn set_frame_exact(&self, r: LogicalRect) {
        self.with_window("set_frame_exact", |window, mtm| {
            let Some(primary) = NSScreen::screens(mtm).firstObject() else {
                tracing::warn!("window_native_no_screen");
                return;
            };
            let frame = appkit_frame(r, primary.frame().size.height);
            window.setFrame_display(
                NSRect::new(
                    NSPoint::new(frame.x, frame.y),
                    NSSize::new(frame.width, frame.height),
                ),
                true,
            );
        });
    }
}
