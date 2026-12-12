use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use glintshot_core::fs_port::{FsError, FsPort};
use glintshot_core::i18n::resolve;
use glintshot_core::settings::SettingsPatch;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use super::permissions::tracker;
use super::{Arg, CommandResult, WindowKind, app_state, blocking, require, shell};
use crate::app_state::AppState;
use crate::dto::{PermissionView, SettingsPatchView, SettingsView};
use crate::error::{CommandError, ErrorCode};
use crate::events::{EventName, broadcast};
use crate::i18n;

pub fn writable_folder(fs: &dyn FsPort, folder: &Path) -> CommandResult<PathBuf> {
    let canonical = fs.canonical_dir(folder)?;
    if fs.is_writable_dir(&canonical)? {
        Ok(canonical)
    } else {
        Err(CommandError::from(FsError::PermissionDenied))
    }
}

pub fn settings_view<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
) -> CommandResult<SettingsView> {
    let locale = state
        .translator
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .locale();
    let launch_error = *state
        .flags
        .launch_error
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let permission = PermissionView::new(
        state.platform.permissions.screen_recording(),
        tracker(app)?.requested(),
    );
    let home = app.path().home_dir();
    if let Err(error) = &home {
        tracing::warn!(code = "home_dir_unavailable", error = %error);
    }
    SettingsView::new(
        &state.settings.get(),
        home.as_deref().ok(),
        locale,
        i18n::system_locale().as_deref(),
        permission,
        launch_error,
    )
}

pub fn publish_settings<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
) -> CommandResult<SettingsView> {
    let view = settings_view(app, state)?;
    if let Err(error) = broadcast(app, EventName::SettingsChanged, &view) {
        tracing::warn!(code = "settings_broadcast_failed", error = %error);
    }
    Ok(view)
}

fn set_launch_at_login(state: &AppState, on: bool) -> CommandResult<()> {
    let outcome = state.autostart.set_enabled(on);
    *state
        .flags
        .launch_error
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = outcome.err();
    outcome.map_err(CommandError::from)
}

fn switch_language<R: Runtime>(app: &AppHandle<R>, state: &AppState) -> CommandResult<()> {
    let locale = resolve(
        &state.settings.get().general.language,
        i18n::system_locale().as_deref(),
    );
    let translator = i18n::translator(locale)
        .map_err(|error| CommandError::internal("translator_failed", &error))?;
    *state
        .translator
        .write()
        .unwrap_or_else(PoisonError::into_inner) = translator;
    if let Err(error) = shell(app)?.retitle() {
        tracing::warn!(code = "retitle_failed", error = %error);
    }
    if let Err(error) = state.ui.refresh_tray() {
        tracing::warn!(code = "tray_rebuild_failed", error = %error);
    }
    Ok(())
}

fn apply_patch<R: Runtime>(
    app: &AppHandle<R>,
    patch: SettingsPatch,
) -> CommandResult<SettingsView> {
    let state = app_state(app)?;
    if let SettingsPatch::SetLaunchAtLogin(on) = patch {
        set_launch_at_login(&state, on)?;
    }
    let language = matches!(patch, SettingsPatch::SetLanguage(_));
    state.settings.apply(patch)?;
    if language {
        switch_language(app, &state)?;
    }
    publish_settings(app, &state)
}

#[tauri::command]
pub async fn settings_get<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<SettingsView> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle();
    let state = app_state(app)?;
    settings_view(app, &state)
}

#[tauri::command]
pub async fn settings_update<R: Runtime>(
    window: WebviewWindow<R>,
    patch: Arg<SettingsPatchView>,
) -> CommandResult<SettingsView> {
    require(&window, &[WindowKind::Settings])?;
    let patch = patch.get()?.into_patch()?;
    let app = window.app_handle().clone();
    blocking("settings_update", move || apply_patch(&app, patch)).await?
}

fn pick_and_store<R: Runtime>(app: &AppHandle<R>) -> CommandResult<SettingsView> {
    let Some(folder) = shell(app)?.pick_folder()? else {
        return Err(CommandError::new(ErrorCode::DialogCancelled));
    };
    let state = app_state(app)?;
    let folder = writable_folder(state.platform.fs.as_ref(), &folder)?;
    state.settings.set_save_folder(folder)?;
    publish_settings(app, &state)
}

#[tauri::command]
pub async fn pick_save_folder<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<SettingsView> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle().clone();
    blocking("pick_save_folder", move || pick_and_store(&app)).await?
}
