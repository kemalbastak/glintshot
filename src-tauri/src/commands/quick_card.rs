use std::path::Path;
use std::sync::Arc;

use glintshot_core::geometry::{LogicalPoint, LogicalSize};
use glintshot_core::shots::ShotId;
use glintshot_core::ui_port::{ToastAction, ToastId, UiError};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use super::settings::{publish_settings, writable_folder};
use super::{Arg, CommandResult, WindowKind, app_state, blocking, require, shell};
use crate::app_state::AppState;
use crate::dto::{CardActionView, QuickCardView, ToastActionId, ToastResultView};
use crate::error::CommandError;

pub const MAX_CARD_EXTENT: f64 = 800.0;

fn existing_shot(state: &AppState, id: u64) -> CommandResult<ShotId> {
    let shot = ShotId(id);
    match state.shots.get(shot) {
        Some(_) => Ok(shot),
        None => Err(CommandError::not_found()),
    }
}

fn card_extent(value: f64) -> CommandResult<f64> {
    if value.is_finite() && (1.0..=MAX_CARD_EXTENT).contains(&value) {
        Ok(value)
    } else {
        Err(CommandError::invalid_input())
    }
}

fn card_position(value: f64) -> CommandResult<f64> {
    if (0.0..=MAX_CARD_EXTENT).contains(&value) {
        Ok(value)
    } else {
        Err(CommandError::invalid_input())
    }
}

#[tauri::command]
pub async fn quick_card_ready<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    require(&window, &[WindowKind::QuickCard])?;
    let shell = shell(window.app_handle())?;
    blocking("quick_card_ready", move || shell.quick_card_ready())
        .await?
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn quick_card_action<R: Runtime>(
    window: WebviewWindow<R>,
    shot_id: Arg<u64>,
    action: Arg<CardActionView>,
) -> CommandResult<Option<QuickCardView>> {
    require(&window, &[WindowKind::QuickCard])?;
    let id = shot_id.get()?;
    let action = action.get()?;
    let state = app_state(window.app_handle())?;
    let shot = existing_shot(&state, id)?;
    let post = Arc::clone(&state.post);
    blocking("quick_card_action", move || {
        post.card_action(shot, action.into())
    })
    .await?
    .map_err(CommandError::from)
}

#[tauri::command]
pub async fn quick_card_hover<R: Runtime>(
    window: WebviewWindow<R>,
    shot_id: Arg<u64>,
    hovering: Arg<bool>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::QuickCard])?;
    let id = shot_id.get()?;
    let hovering = hovering.get()?;
    let state = app_state(window.app_handle())?;
    let shot = existing_shot(&state, id)?;
    let post = Arc::clone(&state.post);
    let clock = Arc::clone(&state.platform.clock);
    blocking("quick_card_hover", move || {
        post.card_hover(shot, hovering, clock.monotonic_ms());
    })
    .await
}

#[tauri::command]
pub async fn quick_card_layout<R: Runtime>(
    window: WebviewWindow<R>,
    width: Arg<f64>,
    height: Arg<f64>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::QuickCard])?;
    let size = LogicalSize {
        width: card_extent(width.get()?)?,
        height: card_extent(height.get()?)?,
    };
    let shell = shell(window.app_handle())?;
    blocking("quick_card_layout", move || shell.resize_quick_card(size))
        .await?
        .map_err(CommandError::from)
}

#[tauri::command]
pub async fn quick_card_hide<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    require(&window, &[WindowKind::QuickCard])?;
    let ui = Arc::clone(&app_state(window.app_handle())?.ui);
    let shell = shell(window.app_handle())?;
    blocking("quick_card_hide", move || {
        ui.hide_quick_card()?;
        shell.quick_card_emptied();
        Ok(())
    })
    .await?
    .map_err(|error: UiError| CommandError::from(error))
}

#[tauri::command]
pub async fn quick_card_drag<R: Runtime>(
    window: WebviewWindow<R>,
    shot_id: Arg<u64>,
    x: Arg<f64>,
    y: Arg<f64>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::QuickCard])?;
    let shot = ShotId(shot_id.get()?);
    let at = LogicalPoint {
        x: card_position(x.get()?)?,
        y: card_position(y.get()?)?,
    };
    let state = app_state(window.app_handle())?;
    let drag = Arc::clone(&state.drag);
    let post = Arc::clone(&state.post);
    blocking("quick_card_drag", move || drag.start(shot, at, post))
        .await?
        .map_err(CommandError::from)
}

fn save_into_chosen<R: Runtime>(
    app: &AppHandle<R>,
    toast: ToastId,
    shot: ShotId,
    folder: &Path,
) -> CommandResult<ToastResultView> {
    let state = app_state(app)?;
    let folder = writable_folder(state.platform.fs.as_ref(), folder)?;
    let outcome = state.post.save_after_folder_change(shot, &folder)?;
    if let Some(persist) = outcome.folder_to_persist() {
        state.settings.set_save_folder(persist.to_path_buf())?;
        publish_settings(app, &state)?;
    }
    state.post.close_toast(toast);
    Ok(ToastResultView::Saved {
        file_name: outcome.file_name,
    })
}

async fn choose_folder<R: Runtime>(
    app: AppHandle<R>,
    toast: ToastId,
) -> CommandResult<ToastResultView> {
    let shell = shell(&app)?;
    let lease = app_state(&app)?
        .toasts
        .lease_shot(toast)
        .ok_or_else(CommandError::not_found)?;
    blocking("toast_action", move || {
        let _hold = shell.hold_quick_card();
        let outcome = match shell.pick_folder() {
            Err(error) => Err(CommandError::from(error)),
            Ok(None) => Ok(ToastResultView::Cancelled),
            Ok(Some(folder)) => save_into_chosen(&app, toast, lease.shot(), &folder),
        };
        if matches!(outcome, Ok(ToastResultView::Saved { .. })) {
            return outcome;
        }
        let state = app_state(&app)?;
        let is_open = state.post.start_toast_timer(toast);
        let can_retry = state.toasts.lease_shot(toast).is_some();
        if is_open && !can_retry {
            return Err(CommandError::not_found());
        }
        outcome
    })
    .await?
}

fn open_accessibility<R: Runtime>(
    app: &AppHandle<R>,
    toast: ToastId,
) -> CommandResult<ToastResultView> {
    let state = app_state(app)?;
    if state.toasts.action(toast) != Some(ToastAction::OpenAccessibility) {
        return Err(CommandError::not_found());
    }
    state.platform.permissions.open_accessibility_settings()?;
    state.post.close_toast(toast);
    Ok(ToastResultView::Opened)
}

#[tauri::command]
pub async fn toast_action<R: Runtime>(
    window: WebviewWindow<R>,
    toast_id: Arg<u64>,
    action: Arg<ToastActionId>,
) -> CommandResult<ToastResultView> {
    require(&window, &[WindowKind::QuickCard])?;
    let toast = ToastId(toast_id.get()?);
    let action = action.get()?;
    let app = window.app_handle().clone();
    match action {
        ToastActionId::ChooseFolder => choose_folder(app, toast).await,
        ToastActionId::OpenAccessibility => {
            blocking("toast_action", move || open_accessibility(&app, toast)).await?
        }
    }
}

#[tauri::command]
pub async fn toast_dismiss<R: Runtime>(
    window: WebviewWindow<R>,
    toast_id: Arg<u64>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::QuickCard])?;
    let toast = ToastId(toast_id.get()?);
    let post = Arc::clone(&app_state(window.app_handle())?.post);
    blocking("toast_dismiss", move || post.close_toast(toast)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_position_is_within_0_to_800() {
        for ok in [0.0, 12.5, 800.0] {
            assert_eq!(card_position(ok), Ok(ok));
        }
        for bad in [-0.5, 800.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let refused = Err(CommandError::invalid_input());
            assert_eq!(card_position(bad), refused, "{bad}");
        }
    }

    #[test]
    fn card_extent_is_finite_and_within_1_to_800() {
        for ok in [1.0, 380.0, 800.0] {
            assert_eq!(card_extent(ok), Ok(ok));
        }
        for bad in [0.0, 0.5, -1.0, 800.5, 100_000.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                card_extent(bad),
                Err(CommandError::invalid_input()),
                "{bad}"
            );
        }
    }
}
