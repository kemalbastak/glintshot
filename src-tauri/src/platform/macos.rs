use glintshot_core::geometry::LogicalRect;
use glintshot_core::ui_port::UiError;
use glintshot_platform::on_main;
use glintshot_platform::window_native::{
    NativeWindow, NsWindowHandle, apply_policy, dismiss, overlay_policy, quick_card_policy,
};
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use tauri::{ActivationPolicy, App, AppHandle, Runtime, WebviewWindow};

use crate::main_thread::TauriMainThread;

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

pub fn set_alpha<R: Runtime>(w: &WebviewWindow<R>, a: f64) -> Result<(), UiError> {
    native(w)?.set_alpha(a);
    Ok(())
}

pub fn dismiss_overlay<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    dismiss(&native(w)?);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessory_policy_set() {
        assert!(matches!(
            STARTUP_ACTIVATION_POLICY,
            ActivationPolicy::Accessory
        ));
    }
}
