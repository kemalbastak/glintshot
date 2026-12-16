use glintshot_core::geometry::monitor_of_window;
use glintshot_core::history::HistoryState;
use glintshot_core::settings::{SettingsPatch, offered_app};
use glintshot_core::system::AppRef;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use super::dialog::OpenDialog;
use super::settings::apply_patch;
use super::{Arg, CommandResult, WindowKind, app_state, blocking, require, shell};
use crate::app_state::AppState;
use crate::dto::{AppRefView, ClipboardOverview, SettingsView};
use crate::error::{CommandError, ErrorCode, NOT_AN_APP_KEY};
use crate::window_manager::{SETTINGS_LABEL, primary_monitor};

fn overview<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    history: &HistoryState,
) -> CommandResult<ClipboardOverview> {
    let space = state.pins.space();
    let layout = state.driver.layout();
    let monitor = match shell(app)?.window_frame(SETTINGS_LABEL, space) {
        Ok(frame) => monitor_of_window(&layout, frame, space),
        Err(error) => {
            tracing::warn!(code = "settings_frame_unknown", error = %error);
            None
        }
    };
    let monitor = monitor.or_else(|| primary_monitor(&layout));
    Ok(ClipboardOverview::new(history, monitor))
}

#[tauri::command]
pub async fn clipboard_overview<R: Runtime>(
    window: WebviewWindow<R>,
) -> CommandResult<ClipboardOverview> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle().clone();
    blocking("clipboard_overview", move || {
        let state = app_state(&app)?;
        overview(&app, &state, &state.history.state()?)
    })
    .await?
}

#[tauri::command]
pub async fn clipboard_clear<R: Runtime>(
    window: WebviewWindow<R>,
    keep_pinned: Arg<bool>,
) -> CommandResult<ClipboardOverview> {
    require(&window, &[WindowKind::Settings])?;
    let keep_pinned = keep_pinned.get()?;
    let app = window.app_handle().clone();
    blocking("clipboard_clear", move || {
        let state = app_state(&app)?;
        let cleared = state.history.clear(keep_pinned);
        state.pictures.forget(None);
        if keep_pinned || cleared.is_err() {
            state.shelf.drop_gone();
        } else {
            state.shelf.clear_queue();
        }
        overview(&app, &state, &cleared?)
    })
    .await?
}

#[tauri::command]
pub async fn running_apps<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<Vec<AppRefView>> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle().clone();
    blocking("running_apps", move || {
        let running = app_state(&app)?
            .platform
            .app_info
            .running_apps()
            .map_err(|error| CommandError::internal("running_apps_failed", &error))?;
        Ok(running
            .into_iter()
            .filter_map(offered_app)
            .map(AppRefView::from)
            .collect())
    })
    .await?
}

pub fn pick_and_exclude<R: Runtime>(
    app: &AppHandle<R>,
    owner: &str,
) -> CommandResult<SettingsView> {
    let state = app_state(app)?;
    let dialog = OpenDialog::claim(&state.flags, |flags| &flags.app_dialog_open)?;
    let chosen = shell(app)?.pick_app(owner);
    drop(dialog);
    let path = chosen?.ok_or_else(|| CommandError::new(ErrorCode::DialogCancelled))?;
    let AppRef { id, name } = state
        .platform
        .app_info
        .identify(&path)?
        .and_then(offered_app)
        .ok_or_else(|| CommandError::with_key(ErrorCode::InvalidInput, NOT_AN_APP_KEY))?;
    apply_patch(app, SettingsPatch::AddExcludedApp { id, name })
}

#[tauri::command]
pub async fn pick_excluded_app<R: Runtime>(
    window: WebviewWindow<R>,
) -> CommandResult<SettingsView> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle().clone();
    let owner = window.label().to_owned();
    blocking("pick_excluded_app", move || pick_and_exclude(&app, &owner)).await?
}

#[tauri::command]
pub async fn open_pasteboard_settings<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<()> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle().clone();
    blocking("open_pasteboard_settings", move || {
        app_state(&app)?
            .platform
            .permissions
            .open_pasteboard_settings()
            .map_err(CommandError::from)
    })
    .await?
}
