use std::sync::Arc;

use glintshot_core::drag_out::DragSource;
use glintshot_core::geometry::LogicalRect;
use glintshot_core::ui_port::UiError;
use glintshot_platform::drag::UnsupportedDragSource;
use tauri::menu::Menu;
use tauri::{App, AppHandle, Runtime, WebviewWindow};

const MAIN_THREAD_NAME: &str = "main";

pub fn set_accessory<R: Runtime>(_app: &mut App<R>) {}

pub fn set_dock_visible<R: Runtime>(_app: &AppHandle<R>, _on: bool) {}

pub fn drag_source<R: Runtime>(_app: &AppHandle<R>) -> Arc<dyn DragSource> {
    Arc::new(UnsupportedDragSource)
}

pub fn is_main_thread() -> bool {
    std::thread::current().name() == Some(MAIN_THREAD_NAME)
}

pub fn activate_app<R: Runtime>(_app: &AppHandle<R>) -> Result<(), UiError> {
    Ok(())
}

pub fn apply_overlay_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    w.set_always_on_top(true).map_err(|error| {
        tracing::warn!(code = "always_on_top_failed", error = %error);
        UiError::Tauri {
            operation: "always_on_top",
        }
    })
}

pub fn apply_card_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_overlay_policy(w)
}

pub fn apply_pin_policy<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    apply_overlay_policy(w)
}

pub fn set_alpha<R: Runtime>(_w: &WebviewWindow<R>, _a: f64) -> Result<(), UiError> {
    Ok(())
}

pub fn dismiss_overlay<R: Runtime>(_w: &WebviewWindow<R>) -> Result<(), UiError> {
    Ok(())
}

pub fn end_sheet<R: Runtime>(_w: &WebviewWindow<R>) -> Result<(), UiError> {
    Ok(())
}

pub fn install_should_terminate<R: Runtime>(_app: &AppHandle<R>) -> Result<(), UiError> {
    Ok(())
}

pub fn order_front_regardless<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), UiError> {
    w.show().map_err(|error| {
        tracing::warn!(code = "show_failed", error = %error);
        UiError::Tauri { operation: "show" }
    })
}

pub fn set_frame_exact<R: Runtime>(w: &WebviewWindow<R>, r: LogicalRect) -> Result<(), UiError> {
    let place = || -> tauri::Result<()> {
        w.set_position(tauri::LogicalPosition::new(r.x, r.y))?;
        w.set_size(tauri::LogicalSize::new(r.width, r.height))
    };
    place().map_err(|error| {
        tracing::warn!(code = "set_frame_failed", error = %error);
        UiError::Tauri {
            operation: "set_frame",
        }
    })
}

pub fn popup_menu<R: Runtime>(w: &WebviewWindow<R>, menu: Menu<R>) -> Result<(), UiError> {
    w.popup_menu(&menu).map_err(|error| {
        tracing::warn!(code = "popup_menu_failed", error = %error);
        UiError::Tauri {
            operation: "popup_menu",
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_thread_is_detected_by_the_runtime_thread_name() {
        let on_named_main = std::thread::Builder::new()
            .name(MAIN_THREAD_NAME.to_owned())
            .spawn(is_main_thread)
            .unwrap()
            .join()
            .unwrap();
        let on_worker = std::thread::Builder::new()
            .name("worker".to_owned())
            .spawn(is_main_thread)
            .unwrap()
            .join()
            .unwrap();
        assert!(on_named_main);
        assert!(!on_worker);
    }
}
