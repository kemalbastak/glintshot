pub mod app;
pub mod clipboard;
mod dialog;
pub mod editor;
pub mod images;
pub mod overlay;
pub mod permissions;
pub mod pin;
pub mod quick_card;
pub mod settings;
pub mod shelf;
pub mod updater;

use std::sync::Arc;

use glintshot_core::geometry::MonitorId;
use glintshot_core::pin::PinId;
use glintshot_core::shots::EditorId;
use serde::de::DeserializeOwned;
use tauri::ipc::{CommandArg, CommandItem, InvokeBody, InvokeError};
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};

use crate::app_state::AppState;
use crate::editor_windows::editor_id;
use crate::error::CommandError;
use crate::pin_windows::pin_id;
use crate::shelf_window::is_shelf;
use crate::window_manager::{
    ONBOARDING_LABEL, QUICK_CARD_LABEL, SETTINGS_LABEL, WindowShell, overlay_label,
};

pub const COMMANDS: [&str; 71] = [
    "overlay_ready",
    "overlay_painted",
    "overlay_cancel",
    "overlay_claim_selection",
    "overlay_finish",
    "insert_image_pick",
    "remember_tool_state",
    "quick_card_ready",
    "quick_card_action",
    "quick_card_hover",
    "quick_card_layout",
    "quick_card_hide",
    "quick_card_drag",
    "toast_action",
    "toast_dismiss",
    "settings_get",
    "settings_update",
    "pick_save_folder",
    "permission_status",
    "request_screen_recording",
    "open_screen_recording_settings",
    "onboarding_close",
    "onboarding_restart",
    "app_info",
    "open_link",
    "report_frontend_error",
    "editor_open",
    "editor_painted",
    "editor_dirty",
    "editor_export",
    "editor_close",
    "pin_open",
    "pin_drag_start",
    "pin_zoom",
    "pin_menu",
    "pin_action",
    "shortcut_recording",
    "updater_state",
    "updater_check",
    "updater_download",
    "updater_install",
    "clipboard_overview",
    "clipboard_clear",
    "running_apps",
    "pick_excluded_app",
    "open_pasteboard_settings",
    "shelf_ready",
    "shelf_close",
    "shelf_open_settings",
    "shelf_painted",
    "shelf_hidden",
    "shelf_items",
    "shelf_file_status",
    "shelf_paste",
    "shelf_pin",
    "shelf_delete",
    "shelf_reveal",
    "shelf_preview",
    "shelf_preview_frame",
    "shelf_copy_text",
    "shelf_edit",
    "shelf_resize",
    "shelf_set_position",
    "shelf_section_create",
    "shelf_section_rename",
    "shelf_section_delete",
    "shelf_section_move",
    "shelf_set_section",
    "shelf_queue_toggle",
    "shelf_queue_clear",
    "shelf_queue_paste",
];

pub type CommandResult<T> = Result<T, CommandError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arg<T> {
    key: &'static str,
    value: Option<T>,
}

impl<T> Arg<T> {
    pub fn get(self) -> CommandResult<T> {
        let key = self.key;
        self.value.ok_or_else(|| {
            tracing::warn!(code = "invalid_command_arg", arg = key);
            CommandError::invalid_input()
        })
    }
}

impl<'de, R: Runtime, T: DeserializeOwned> CommandArg<'de, R> for Arg<T> {
    fn from_command(command: CommandItem<'de, R>) -> Result<Self, InvokeError> {
        let value = match command.message.payload() {
            InvokeBody::Json(body) => body
                .get(command.key)
                .and_then(|value| T::deserialize(value).ok()),
            InvokeBody::Raw(_) => None,
        };
        Ok(Self {
            key: command.key,
            value,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Overlay(MonitorId),
    QuickCard,
    Settings,
    Onboarding,
    Editor(EditorId),
    Pin(PinId),
    Shelf,
}

pub fn window_kind(label: &str) -> Option<WindowKind> {
    match label {
        QUICK_CARD_LABEL => Some(WindowKind::QuickCard),
        SETTINGS_LABEL => Some(WindowKind::Settings),
        ONBOARDING_LABEL => Some(WindowKind::Onboarding),
        _ if is_shelf(label) => Some(WindowKind::Shelf),
        _ => label
            .strip_prefix("overlay-")
            .filter(|id| !id.is_empty() && id.len() <= 10 && id.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|id| id.parse().ok())
            .map(MonitorId)
            .filter(|id| overlay_label(*id) == label)
            .map(WindowKind::Overlay)
            .or_else(|| editor_id(label).map(WindowKind::Editor))
            .or_else(|| pin_id(label).map(WindowKind::Pin)),
    }
}

pub fn require_pin<R: Runtime>(window: &WebviewWindow<R>) -> CommandResult<PinId> {
    match caller(window)? {
        WindowKind::Pin(id) => Ok(id),
        _ => Err(CommandError::invalid_input()),
    }
}

pub fn require_editor<R: Runtime>(window: &WebviewWindow<R>) -> CommandResult<EditorId> {
    match caller(window)? {
        WindowKind::Editor(id) => Ok(id),
        _ => Err(CommandError::invalid_input()),
    }
}

pub fn caller<R: Runtime>(window: &WebviewWindow<R>) -> CommandResult<WindowKind> {
    window_kind(window.label()).ok_or_else(|| {
        tracing::warn!(code = "unknown_caller_window");
        CommandError::invalid_input()
    })
}

pub fn require_overlay<R: Runtime>(window: &WebviewWindow<R>) -> CommandResult<MonitorId> {
    match caller(window)? {
        WindowKind::Overlay(monitor) => Ok(monitor),
        _ => Err(CommandError::invalid_input()),
    }
}

pub fn require<R: Runtime>(window: &WebviewWindow<R>, allowed: &[WindowKind]) -> CommandResult<()> {
    if allowed.contains(&caller(window)?) {
        Ok(())
    } else {
        Err(CommandError::invalid_input())
    }
}

pub fn app_state<R: Runtime>(app: &AppHandle<R>) -> CommandResult<State<'_, AppState>> {
    app.try_state::<AppState>()
        .ok_or_else(|| CommandError::internal("app_state_missing", &"not managed"))
}

pub fn shell<R: Runtime>(app: &AppHandle<R>) -> CommandResult<Arc<dyn WindowShell>> {
    app.try_state::<Arc<dyn WindowShell>>()
        .map(|shell| Arc::clone(&shell))
        .ok_or_else(|| CommandError::internal("window_shell_missing", &"not managed"))
}

pub async fn blocking<T: Send + 'static>(
    op: &'static str,
    job: impl FnOnce() -> T + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|error| CommandError::internal(op, &error))
}

pub fn handler<R: Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        overlay::overlay_ready,
        overlay::overlay_painted,
        overlay::overlay_cancel,
        overlay::overlay_claim_selection,
        overlay::overlay_finish,
        images::insert_image_pick,
        overlay::remember_tool_state,
        quick_card::quick_card_ready,
        quick_card::quick_card_action,
        quick_card::quick_card_hover,
        quick_card::quick_card_layout,
        quick_card::quick_card_hide,
        quick_card::quick_card_drag,
        quick_card::toast_action,
        quick_card::toast_dismiss,
        settings::settings_get,
        settings::settings_update,
        settings::pick_save_folder,
        settings::shortcut_recording,
        updater::updater_state,
        updater::updater_check,
        updater::updater_download,
        updater::updater_install,
        permissions::permission_status,
        permissions::request_screen_recording,
        permissions::open_screen_recording_settings,
        permissions::onboarding_close,
        permissions::onboarding_restart,
        app::app_info,
        app::open_link,
        app::report_frontend_error,
        editor::editor_open,
        editor::editor_painted,
        editor::editor_dirty,
        editor::editor_export,
        editor::editor_close,
        pin::pin_open,
        pin::pin_drag_start,
        pin::pin_zoom,
        pin::pin_menu,
        pin::pin_action,
        clipboard::clipboard_overview,
        clipboard::clipboard_clear,
        clipboard::running_apps,
        clipboard::pick_excluded_app,
        clipboard::open_pasteboard_settings,
        shelf::shelf_ready,
        shelf::shelf_close,
        shelf::shelf_open_settings,
        shelf::shelf_painted,
        shelf::shelf_hidden,
        shelf::shelf_items,
        shelf::shelf_file_status,
        shelf::shelf_paste,
        shelf::shelf_pin,
        shelf::shelf_delete,
        shelf::shelf_reveal,
        shelf::shelf_preview,
        shelf::shelf_preview_frame,
        shelf::shelf_copy_text,
        shelf::shelf_edit,
        shelf::shelf_resize,
        shelf::shelf_set_position,
        shelf::shelf_section_create,
        shelf::shelf_section_rename,
        shelf::shelf_section_delete,
        shelf::shelf_section_move,
        shelf::shelf_set_section,
        shelf::shelf_queue_toggle,
        shelf::shelf_queue_clear,
        shelf::shelf_queue_paste,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_kind_parses_only_known_labels() {
        assert_eq!(window_kind("quick-card"), Some(WindowKind::QuickCard));
        assert_eq!(window_kind("settings"), Some(WindowKind::Settings));
        assert_eq!(window_kind("onboarding"), Some(WindowKind::Onboarding));
        assert_eq!(window_kind("shelf"), Some(WindowKind::Shelf));
        assert_eq!(window_kind("shelf-2"), Some(WindowKind::Shelf));
        assert_eq!(
            window_kind("overlay-12"),
            Some(WindowKind::Overlay(MonitorId(12)))
        );
        assert_eq!(
            window_kind("editor-1"),
            Some(WindowKind::Editor(EditorId(1)))
        );
        assert_eq!(
            window_kind("editor-12"),
            Some(WindowKind::Editor(EditorId(12)))
        );
        assert_eq!(window_kind("pin-1"), Some(WindowKind::Pin(PinId(1))));
        assert_eq!(window_kind("pin-12"), Some(WindowKind::Pin(PinId(12))));
        for label in [
            "pin-",
            "pin-x",
            "pin-01",
            "pin--1",
            "pin-4294967296",
            "pin-1-copy",
            "pins-1",
            "editor-",
            "editor-x",
            "editor-01",
            "editor--1",
            "editor-4294967296",
            "editors-1",
            "overlay-",
            "overlay-01",
            "overlay--1",
            "overlay-1a",
            "overlay-4294967296",
            "overlay-x",
            "main",
            "Settings",
            "shelf-1",
            "Shelf",
            "shelf ",
            "",
        ] {
            assert_eq!(window_kind(label), None, "{label}");
        }
    }

    #[test]
    fn build_script_lists_the_same_commands() {
        let build = include_str!("../../build.rs");
        let listed: Vec<&str> = build
            .split('"')
            .skip(1)
            .step_by(2)
            .filter(|s| s.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
            .collect();
        assert_eq!(listed, COMMANDS);
    }
}
