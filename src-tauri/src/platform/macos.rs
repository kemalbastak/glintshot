use glintshot_core::drag_out::DragSource;
use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::LogicalRect;
use glintshot_core::ui_port::UiError;
use glintshot_platform::drag::AppKitDragSource;
use glintshot_platform::main_loop::perform_on_main_loop;
use glintshot_platform::main_thread::MainJob;
use glintshot_platform::window_native::{
    NativeWindow, NsWindowHandle, apply_policy, dismiss, overlay_policy, pin_policy,
    quick_card_policy,
};
use glintshot_platform::{QueuedRunner, on_main};
use std::ffi::CStr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::NSApplication;
use tauri::menu::Menu;
use tauri::{ActivationPolicy, App, AppHandle, Manager, Runtime, WebviewWindow};

use crate::main_thread::TauriMainThread;
use crate::quit;
use crate::window_manager::QUICK_CARD_LABEL;

pub const STARTUP_ACTIVATION_POLICY: ActivationPolicy = ActivationPolicy::Accessory;

pub fn set_accessory<R: Runtime>(app: &mut App<R>) {
    app.set_activation_policy(STARTUP_ACTIVATION_POLICY);
}

pub fn set_dock_visible<R: Runtime>(app: &AppHandle<R>, on: bool) {
    if let Err(error) = app.set_dock_visibility(on) {
        tracing::warn!(code = "dock_visibility_failed", on, error = %error);
    }
}

pub fn is_main_thread() -> bool {
    MainThreadMarker::new().is_some()
}

pub fn activate_app<R: Runtime>(app: &AppHandle<R>) -> Result<(), UiError> {
    let runner = TauriMainThread::new(app.clone());
    on_main(&runner, "activate_app", || {
        if let Some(mtm) = MainThreadMarker::new() {
            #[allow(deprecated)]
            NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        }
    })
    .map_err(|error| {
        tracing::warn!(code = "activate_app_failed", error = %error);
        UiError::Tauri {
            operation: "activate_app",
        }
    })
}

fn native<R: Runtime>(w: &WebviewWindow<R>) -> Result<NsWindowHandle, UiError> {
    let raw = w.ns_window().map_err(|error| {
        tracing::warn!(code = "ns_window_failed", error = %error);
        UiError::Tauri {
            operation: "ns_window",
        }
    })?;
    unsafe { NsWindowHandle::from_raw(raw) }.ok_or_else(|| UiError::WindowMissing {
        label: w.label().to_owned(),
    })
}

pub fn apply_overlay_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_policy(&native(w)?, &overlay_policy());
    Ok(())
}

pub fn apply_card_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_policy(&native(w)?, &quick_card_policy());
    Ok(())
}

pub fn apply_pin_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_policy(&native(w)?, &pin_policy());
    Ok(())
}

pub fn set_alpha<R: Runtime>(w: &WebviewWindow<R>, a: f64) -> Result<(), UiError> {
    native(w)?.set_alpha(a);
    Ok(())
}

pub fn dismiss_overlay<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    dismiss(&native(w)?);
    Ok(())
}

pub fn drag_source<R: Runtime>(app: &AppHandle<R>) -> Arc<dyn DragSource> {
    let runner = QueuedRunner::new(Arc::new(perform_on_main_loop), Arc::new(is_main_thread));
    let app = app.clone();
    let card = move || {
        let window = app.get_webview_window(QUICK_CARD_LABEL)?;
        native(&window).ok()
    };
    Arc::new(AppKitDragSource::new(Arc::new(runner), Arc::new(card)))
}

type TerminateCheck = Box<dyn Fn() -> bool + Send + Sync>;
type ShouldTerminate = extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize;

static TERMINATE_CHECK: OnceLock<TerminateCheck> = OnceLock::new();
const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;
const SHOULD_TERMINATE_TYPES: &CStr = c"Q@:@";

pub fn terminate_reply(check: impl FnOnce() -> bool) -> usize {
    match catch_unwind(AssertUnwindSafe(check)) {
        Ok(false) => TERMINATE_CANCEL,
        Ok(true) => TERMINATE_NOW,
        Err(_) => {
            tracing::error!(code = "should_terminate_failed");
            TERMINATE_NOW
        }
    }
}

extern "C-unwind" fn should_terminate(
    _this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) -> usize {
    terminate_reply(|| TERMINATE_CHECK.get().is_none_or(|check| check()))
}

pub fn install_should_terminate<R: Runtime>(app: &AppHandle<R>) -> Result<(), UiError> {
    let unavailable = || UiError::Tauri {
        operation: "install_should_terminate",
    };
    let mtm = MainThreadMarker::new().ok_or_else(unavailable)?;
    let ns_app = NSApplication::sharedApplication(mtm);
    let delegate = ns_app.delegate().ok_or_else(unavailable)?;
    let handle = app.clone();
    TERMINATE_CHECK.get_or_init(|| {
        Box::new(move || {
            let may_terminate = quit::may_terminate(&handle);
            if !may_terminate {
                quit::request_quit(&handle);
            }
            may_terminate
        })
    });
    let object: &AnyObject = delegate.as_ref();
    let class = std::ptr::from_ref::<AnyClass>(object.class()).cast_mut();
    let added = unsafe {
        let imp = std::mem::transmute::<ShouldTerminate, Imp>(should_terminate);
        class_addMethod(
            class,
            sel!(applicationShouldTerminate:),
            imp,
            SHOULD_TERMINATE_TYPES.as_ptr(),
        )
    };
    if !added.as_bool() {
        return Err(unavailable());
    }
    ns_app.setDelegate(None);
    ns_app.setDelegate(Some(&delegate));
    Ok(())
}

pub fn end_sheet<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    native(w)?.end_sheet();
    Ok(())
}

pub fn order_front_regardless<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    native(w)?.order_front_regardless();
    Ok(())
}

pub fn set_frame_exact<R: Runtime>(w: &WebviewWindow<R>, r: LogicalRect) -> Result<(), UiError> {
    native(w)?.set_frame_exact(r);
    Ok(())
}

static MENU_OPEN: AtomicBool = AtomicBool::new(false);

struct MenuSlot(&'static AtomicBool);

impl MenuSlot {
    fn claim(open: &'static AtomicBool) -> Option<Self> {
        (!open.swap(true, Ordering::AcqRel)).then(|| Self(open))
    }
}

impl Drop for MenuSlot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn schedule_menu(
    open: &'static AtomicBool,
    schedule: impl FnOnce(MainJob) -> Result<(), PlatformError>,
    track: impl FnOnce() + Send + 'static,
) -> Result<(), PlatformError> {
    let Some(slot) = MenuSlot::claim(open) else {
        return Ok(());
    };
    schedule(Box::new(move || {
        let _slot = slot;
        track();
    }))
}

pub fn popup_menu<R: Runtime>(w: &WebviewWindow<R>, menu: Menu<R>) -> Result<(), UiError> {
    let window = w.clone();
    schedule_menu(&MENU_OPEN, perform_on_main_loop, move || {
        if let Err(error) = window.popup_menu(&menu) {
            tracing::warn!(code = "popup_menu_failed", error = %error);
        }
    })
    .map_err(|error| {
        tracing::warn!(code = "popup_menu_failed", error = %error);
        UiError::Tauri {
            operation: "popup_menu",
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use super::*;

    #[test]
    fn a_second_menu_is_dropped_until_the_first_one_is_closed() {
        static OPEN: AtomicBool = AtomicBool::new(false);
        let shown = Arc::new(AtomicU32::new(0));
        let ask = |queue: &mut Vec<MainJob>| {
            let shown = Arc::clone(&shown);
            schedule_menu(
                &OPEN,
                |job| {
                    queue.push(job);
                    Ok(())
                },
                move || {
                    shown.fetch_add(1, Ordering::SeqCst);
                    let mut nested = Vec::new();
                    schedule_menu(
                        &OPEN,
                        |job| {
                            nested.push(job);
                            Ok(())
                        },
                        || {},
                    )
                    .unwrap();
                    assert_eq!(nested.len(), 0, "while the menu is open");
                },
            )
        };
        let mut queue = Vec::new();
        for _ in 0..2 {
            ask(&mut queue).unwrap();
            ask(&mut queue).unwrap();
            assert_eq!(queue.len(), 1, "before the menu opens");
            queue.remove(0)();
        }
        assert_eq!(shown.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_menu_that_fails_or_never_opens_does_not_block_the_next_one() {
        static OPEN: AtomicBool = AtomicBool::new(false);
        let unavailable = PlatformError::Unavailable { operation: "test" };
        let refused = schedule_menu(&OPEN, |_| Err(unavailable), || {});
        assert_eq!(refused, Err(unavailable));

        let ask = |track: fn()| {
            let mut queued = None;
            schedule_menu(
                &OPEN,
                |job| {
                    queued = Some(job);
                    Ok(())
                },
                track,
            )
            .unwrap();
            queued
        };
        let broken = ask(|| panic!("menu failed")).unwrap();
        assert!(catch_unwind(AssertUnwindSafe(broken)).is_err());
        drop(ask(|| {}).unwrap());
        assert!(ask(|| {}).is_some());
    }

    #[test]
    fn termination_is_refused_only_while_it_may_not_happen() {
        assert_eq!(terminate_reply(|| true), 1);
        assert_eq!(terminate_reply(|| false), 0);
    }

    #[test]
    fn a_panicking_check_never_blocks_termination_and_does_not_unwind() {
        assert_eq!(terminate_reply(|| panic!("check failed")), 1);
    }

    #[test]
    fn accessory_policy_set() {
        assert!(matches!(
            STARTUP_ACTIVATION_POLICY,
            ActivationPolicy::Accessory
        ));
    }
}
