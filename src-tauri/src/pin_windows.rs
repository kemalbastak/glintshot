use glintshot_core::geometry::{LogicalPoint, LogicalRect};
use glintshot_core::pin::{PinAction, PinId, PinMenuItem, parse_pin_menu_id};
use glintshot_core::ui_port::UiError;
use tauri::menu::{Menu, MenuId, MenuItem};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow, WindowEvent};

use crate::app_state::AppState;
use crate::commands::app_state;
use crate::error::{CommandError, ErrorCode};
use crate::scheduler::run_blocking;
use crate::{editor_windows, managed_state, platform};

pub const PIN_PREFIX: &str = "pin-";
pub const PIN_TITLE_KEY: &str = "pin.image";

pub fn pin_label(id: PinId) -> String {
    format!("{PIN_PREFIX}{}", id.0)
}

pub fn pin_id(label: &str) -> Option<PinId> {
    label
        .strip_prefix(PIN_PREFIX)
        .and_then(|id| id.parse().ok())
        .map(PinId)
        .filter(|id| pin_label(*id) == label)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinWindowConfig {
    pub decorations: bool,
    pub transparent: bool,
    pub shadow: bool,
    pub resizable: bool,
    pub skip_taskbar: bool,
    pub always_on_top: bool,
    pub content_protected: bool,
    pub focused: bool,
    pub visible: bool,
}

pub fn pin_window_config() -> PinWindowConfig {
    PinWindowConfig {
        decorations: false,
        transparent: true,
        shadow: false,
        resizable: false,
        skip_taskbar: true,
        always_on_top: true,
        content_protected: true,
        focused: false,
        visible: false,
    }
}

pub trait PinSurface<R: Runtime>: Send + Sync {
    fn present(&self, window: &WebviewWindow<R>, frame: LogicalRect) -> Result<(), UiError>;
    fn set_frame(&self, window: &WebviewWindow<R>, frame: LogicalRect) -> Result<(), UiError>;
    fn end_sheet(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
}

pub struct NativePins;

impl<R: Runtime> PinSurface<R> for NativePins {
    fn present(&self, window: &WebviewWindow<R>, frame: LogicalRect) -> Result<(), UiError> {
        platform::apply_pin_policy(window)?;
        platform::set_frame_exact(window, frame)?;
        platform::order_front_regardless(window)
    }

    fn set_frame(&self, window: &WebviewWindow<R>, frame: LogicalRect) -> Result<(), UiError> {
        platform::set_frame_exact(window, frame)
    }

    fn end_sheet(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        platform::end_sheet(window)
    }
}

pub fn show_menu<R: Runtime>(
    app: &AppHandle<R>,
    window: &WebviewWindow<R>,
    items: &[PinMenuItem],
) -> tauri::Result<()> {
    let menu = Menu::new(app)?;
    for item in items {
        menu.append(&MenuItem::with_id(
            app,
            &item.id,
            &item.label,
            true,
            None::<&str>,
        )?)?;
    }
    window.popup_menu(&menu)
}

fn reporting_failure(
    state: &AppState,
    id: PinId,
    done: Result<(), CommandError>,
) -> Result<(), CommandError> {
    done.inspect_err(|error| {
        if !matches!(error.code, ErrorCode::LimitReached | ErrorCode::NotFound) {
            state.post.report_pin_failure(id);
        }
    })
}

pub fn act<R: Runtime>(
    app: &AppHandle<R>,
    id: PinId,
    action: PinAction,
) -> Result<(), CommandError> {
    let state = app_state(app)?;
    match action {
        PinAction::Copy => Ok(state.post.copy_pin(id)?),
        PinAction::Save => Ok(state.post.save_pin(id).map(|_| ())?),
        PinAction::Edit => {
            let shot = state.post.pinned_shot(id)?;
            let opened = editor_windows::open_from(app, shot).map(|_| ());
            reporting_failure(&state, id, opened)
        }
        PinAction::Close => {
            let closed = state.ui.close_pin(id).map_err(CommandError::from);
            reporting_failure(&state, id, closed)
        }
    }
}

pub fn on_menu<R: Runtime>(app: &AppHandle<R>, id: &MenuId) {
    let Some((pin, action)) = parse_pin_menu_id(id.as_ref()) else {
        return;
    };
    let app = app.clone();
    run_blocking("pin_menu_action", move || {
        if let Err(error) = act(&app, pin, action) {
            tracing::warn!(code = "pin_menu_action_failed", pin = pin.0, error = ?error.code);
        }
    });
}

pub fn on_window_event<R: Runtime>(app: &AppHandle<R>, id: PinId, event: &WindowEvent) {
    match event {
        WindowEvent::Moved(_) => on_moved(app, id),
        WindowEvent::Destroyed => on_destroyed(app, id),
        _ => {}
    }
}

fn on_moved<R: Runtime>(app: &AppHandle<R>, id: PinId) {
    let (Some(state), Some(window)) = (managed_state(app), app.get_webview_window(&pin_label(id)))
    else {
        return;
    };
    let origin = || -> tauri::Result<LogicalPoint> {
        let at = window
            .outer_position()?
            .to_logical::<f64>(window.scale_factor()?);
        Ok(LogicalPoint { x: at.x, y: at.y })
    };
    match origin() {
        Ok(origin) => state.pins.moved(id, origin),
        Err(error) => {
            tracing::warn!(code = "pin_position_failed", pin = id.0, error = %error);
        }
    }
}

pub fn on_destroyed<R: Runtime>(app: &AppHandle<R>, id: PinId) {
    if let Some(state) = managed_state(app) {
        state.post.pin_closed(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_labels_round_trip_and_reject_other_spellings() {
        assert_eq!(pin_label(PinId(3)), "pin-3");
        assert_eq!(pin_id("pin-3"), Some(PinId(3)));
        assert_eq!(pin_id("pin-4294967295"), Some(PinId(u32::MAX)));
        for label in [
            "pin-",
            "pin-x",
            "pin-01",
            "pin--1",
            "pin-+1",
            "pin-1a",
            "pin-4294967296",
            "pin-1 ",
            "pin-1-copy",
            "Pin-1",
            "pin",
            "editor-1",
            "",
        ] {
            assert_eq!(pin_id(label), None, "{label}");
        }
    }
}
