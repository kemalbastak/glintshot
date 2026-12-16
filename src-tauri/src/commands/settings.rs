use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

use glintshot_core::fs_port::{FsError, FsPort};
use glintshot_core::i18n::resolve;
use glintshot_core::settings::{ClipboardSettings, SettingsPatch};
use glintshot_platform::current_platform;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use super::permissions::tracker;
use super::{Arg, CommandResult, WindowKind, app_state, blocking, require, shell, window_kind};
use crate::app_state::AppState;
use crate::dto::{PermissionView, SettingsPatchView, SettingsView, ToolDefaultsView};
use crate::error::{CommandError, ErrorCode};
use crate::events::{EventName, broadcast, emit_to};
use crate::hotkeys::ShortcutPatchError;
use crate::i18n;
use crate::scheduler::run_blocking;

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
        current_platform(),
    );
    let home = app.path().home_dir();
    if let Err(error) = &home {
        tracing::warn!(code = "home_dir_unavailable", error = %error);
    }
    SettingsView::new(
        &state.settings.get(),
        home.as_deref().ok(),
        current_platform(),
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

fn publish_tools<R: Runtime>(app: &AppHandle<R>, tools: &ToolDefaultsView) {
    for label in app.webview_windows().keys() {
        if let Some(WindowKind::Overlay(_) | WindowKind::Editor(_)) = window_kind(label)
            && let Err(error) = emit_to(app, label, EventName::ToolsChanged, tools)
        {
            tracing::warn!(code = "tools_changed_lost", error = %error);
        }
    }
}

fn set_launch_at_login(state: &AppState, on: bool) -> CommandResult<()> {
    let before = state.settings.get().general.launch_at_login;
    state.settings.apply(SettingsPatch::SetLaunchAtLogin(on))?;
    let outcome = state.autostart.set_enabled(on);
    *state
        .flags
        .launch_error
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = outcome.err();
    if outcome.is_err()
        && let Err(error) = state
            .settings
            .apply(SettingsPatch::SetLaunchAtLogin(before))
    {
        tracing::error!(code = "launch_setting_not_restored", error = %error);
    }
    outcome.map_err(CommandError::from)
}

fn change_shortcuts(state: &AppState, patch: SettingsPatch) -> CommandResult<()> {
    let outcome = state.shortcuts.patch(patch);
    if !matches!(outcome, Err(ShortcutPatchError::Settings(_))) || state.flags.hotkey_failed.any() {
        refresh_tray(state);
    }
    outcome.map_err(CommandError::from)
}

fn refresh_tray(state: &AppState) {
    if let Err(error) = state.ui.refresh_tray() {
        tracing::warn!(code = "tray_rebuild_failed", error = %error);
    }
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
    let shell = shell(app)?;
    if let Err(error) = shell.retitle() {
        tracing::warn!(code = "retitle_failed", error = %error);
    }
    if let Err(error) = shell.rebuild_app_menu() {
        tracing::warn!(code = "app_menu_failed", error = %error);
    }
    refresh_tray(state);
    Ok(())
}

fn is_shorter(before: Option<u32>, after: Option<u32>) -> bool {
    after.is_some_and(|after| before.is_none_or(|before| after < before))
}

fn tell_clipboard_change(state: &AppState, before: &ClipboardSettings) {
    let now = state.settings.get().clipboard;
    if now == *before {
        return;
    }
    if now.enabled != before.enabled {
        state.history.settings_changed();
    }
    state.shelf.follow_settings();
    if now.ocr_images != before.ocr_images {
        state.pictures.wake();
    }
    if is_shorter(before.retention_days, now.retention_days) {
        let history = Arc::clone(&state.history);
        run_blocking("history_cleanup", move || history.cleanup());
    }
}

pub(super) fn apply_patch<R: Runtime>(
    app: &AppHandle<R>,
    patch: SettingsPatch,
) -> CommandResult<SettingsView> {
    let state = app_state(app)?;
    let tools = state.tool_defaults();
    let clipboard = state.settings.get().clipboard;
    match patch {
        SettingsPatch::SetLaunchAtLogin(on) => set_launch_at_login(&state, on)?,
        SettingsPatch::SetLanguage(_) => {
            state.settings.apply(patch)?;
            switch_language(app, &state)?;
        }
        SettingsPatch::SetShortcut { .. }
        | SettingsPatch::ResetShortcuts
        | SettingsPatch::RestoreShortcuts(_) => change_shortcuts(&state, patch)?,
        SettingsPatch::SetAutoCheck(_) | SettingsPatch::SetAutoDownload(_) => {
            state.settings.apply(patch)?;
            state.updater.follow_switches();
        }
        _ => {
            state.settings.apply(patch)?;
        }
    }
    tell_clipboard_change(&state, &clipboard);
    let view = publish_settings(app, &state)?;
    let changed = state.tool_defaults();
    if changed != tools {
        publish_tools(app, &changed);
    }
    Ok(view)
}

#[tauri::command]
pub async fn settings_get<R: Runtime>(window: WebviewWindow<R>) -> CommandResult<SettingsView> {
    require(&window, &[WindowKind::Settings])?;
    let app = window.app_handle();
    let state = app_state(app)?;
    state.flags.shortcut_recording.page_loaded();
    settings_view(app, &state)
}

#[tauri::command]
pub async fn shortcut_recording<R: Runtime>(
    window: WebviewWindow<R>,
    active: Arg<bool>,
) -> CommandResult<()> {
    require(&window, &[WindowKind::Settings])?;
    let active = active.get()?;
    let state = app_state(window.app_handle())?;
    let recording = &state.flags.shortcut_recording;
    if !active {
        recording.stop();
    } else if !recording.start() {
        return Err(CommandError::invalid_input());
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_shorter_retention_asks_for_a_cleanup() {
        let table = [
            (Some(30), Some(7), true),
            (None, Some(3_650), true),
            (Some(7), Some(7), false),
            (Some(7), Some(30), false),
            (Some(7), None, false),
            (None, None, false),
        ];
        for (before, after, expected) in table {
            assert_eq!(is_shorter(before, after), expected, "{before:?} {after:?}");
        }
    }
}
