use std::sync::{Arc, PoisonError};

use glintshot_core::pin::{self, PinEntry, pin_max_scale, pin_min_scale};
use tauri::{Manager, Runtime, WebviewWindow};

use super::{Arg, CommandResult, app_state, blocking, require_pin, shell};
use crate::dto::{PinActionView, PinView, PinZoomView};
use crate::error::CommandError;
use crate::pin_windows::{self, PIN_TITLE_KEY};

fn require_open<R: Runtime>(window: &WebviewWindow<R>) -> CommandResult<PinEntry> {
    let id = require_pin(window)?;
    app_state(window.app_handle())?
        .pins
        .get(id)
        .ok_or_else(CommandError::not_found)
}

fn pin_scale(value: f64) -> CommandResult<f64> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(CommandError::invalid_input())
    }
}

fn anchor(value: f64) -> CommandResult<f64> {
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(CommandError::invalid_input())
    }
}

#[tauri::command]
pub async fn pin_open<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<PinView> {
    let entry = require_open(&window)?;
    let state = app_state(window.app_handle())?;
    if state.shots.get(entry.shot).is_none() {
        return Err(CommandError::not_found());
    }
    let title = state
        .translator
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .t(PIN_TITLE_KEY);
    Ok(PinView {
        shot_id: entry.shot.0,
        logical_width: entry.base.width,
        logical_height: entry.base.height,
        scale: entry.scale,
        min_scale: pin_min_scale(entry.base),
        max_scale: pin_max_scale(entry.base),
        title,
    })
}

#[tauri::command]
pub async fn pin_drag_start<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    let id = require_open(&window)?.id;
    let shell = shell(window.app_handle())?;
    blocking("pin_drag_start", move || shell.drag_pin(id))
        .await?
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn pin_zoom<R: Runtime>(
    window: WebviewWindow<R>,
    scale: Arg<f64>,
    anchor_x: Arg<f64>,
    anchor_y: Arg<f64>,
) -> CommandResult<PinZoomView> {
    require_pin(&window)?;
    let scale = pin_scale(scale.get()?)?;
    let at = (anchor(anchor_x.get()?)?, anchor(anchor_y.get()?)?);
    let id = require_open(&window)?.id;
    let app = window.app_handle();
    let pins = Arc::clone(&app_state(app)?.pins);
    let shell = shell(app)?;
    let entry = blocking("pin_zoom", move || {
        shell.zoom_pin(id, Box::new(move || pins.zoom(id, scale, at)))
    })
    .await??
    .ok_or_else(CommandError::not_found)?;
    Ok(PinZoomView { scale: entry.scale })
}

#[tauri::command]
pub async fn pin_menu<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    let id = require_open(&window)?.id;
    let app = window.app_handle();
    let items = pin::pin_menu(
        &app_state(app)?
            .translator
            .read()
            .unwrap_or_else(PoisonError::into_inner),
        id,
    );
    let shell = shell(app)?;
    blocking("pin_menu", move || shell.show_pin_menu(id, &items))
        .await?
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn pin_action<R: Runtime>(
    window: WebviewWindow<R>,
    action: Arg<PinActionView>,
) -> CommandResult<()> {
    require_pin(&window)?;
    let action = action.get()?;
    let id = require_open(&window)?.id;
    let app = window.app_handle().clone();
    blocking("pin_action", move || {
        pin_windows::act(&app, id, action.into())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_scale_is_finite_and_above_zero() {
        for ok in [f64::MIN_POSITIVE, 0.1, 8.0, 1e300] {
            assert_eq!(pin_scale(ok), Ok(ok));
        }
        for bad in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(pin_scale(bad), Err(CommandError::invalid_input()), "{bad}");
        }
    }

    #[test]
    fn a_pin_anchor_is_inside_the_window() {
        for ok in [0.0, 0.5, 1.0] {
            assert_eq!(anchor(ok), Ok(ok));
        }
        for bad in [-0.001, 1.001, f64::NAN, f64::INFINITY] {
            assert_eq!(anchor(bad), Err(CommandError::invalid_input()), "{bad}");
        }
    }
}
