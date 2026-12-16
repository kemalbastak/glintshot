use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

use glintshot_core::ui_port::UiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventName {
    CaptureBegin,
    CaptureReading,
    CaptureEnd,
    SelectionClaimed,
    QuickCardShow,
    QuickCardHide,
    ToastShow,
    ToastHide,
    SettingsChanged,
    PermissionChanged,
    EditorSaveRequested,
    EditorSaved,
    ToolsChanged,
    SettingsShowTab,
    ShortcutPressed,
    UpdaterChanged,
    HistoryChanged,
    HistoryText,
    ShelfShow,
    ShelfHide,
    ShelfMoved,
}

impl EventName {
    pub const ALL: [EventName; 21] = [
        EventName::CaptureBegin,
        EventName::CaptureReading,
        EventName::CaptureEnd,
        EventName::SelectionClaimed,
        EventName::QuickCardShow,
        EventName::QuickCardHide,
        EventName::ToastShow,
        EventName::ToastHide,
        EventName::SettingsChanged,
        EventName::PermissionChanged,
        EventName::EditorSaveRequested,
        EventName::EditorSaved,
        EventName::ToolsChanged,
        EventName::SettingsShowTab,
        EventName::ShortcutPressed,
        EventName::UpdaterChanged,
        EventName::HistoryChanged,
        EventName::HistoryText,
        EventName::ShelfShow,
        EventName::ShelfHide,
        EventName::ShelfMoved,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::CaptureBegin => "capture:begin",
            Self::CaptureReading => "capture:reading",
            Self::CaptureEnd => "capture:end",
            Self::SelectionClaimed => "overlay:selection-claimed",
            Self::QuickCardShow => "quick-card:show",
            Self::QuickCardHide => "quick-card:hide",
            Self::ToastShow => "toast:show",
            Self::ToastHide => "toast:hide",
            Self::SettingsChanged => "settings:changed",
            Self::PermissionChanged => "permission:changed",
            Self::EditorSaveRequested => "editor:save-requested",
            Self::EditorSaved => "editor:saved",
            Self::ToolsChanged => "tools:changed",
            Self::SettingsShowTab => "settings:show-tab",
            Self::ShortcutPressed => "shortcut:pressed",
            Self::UpdaterChanged => "updater:changed",
            Self::HistoryChanged => "history:changed",
            Self::HistoryText => "history:text",
            Self::ShelfShow => "shelf:show",
            Self::ShelfHide => "shelf:hide",
            Self::ShelfMoved => "shelf:moved",
        }
    }
}

fn emit_failed(name: EventName) -> impl FnOnce(tauri::Error) -> UiError {
    move |error| {
        tracing::warn!(code = "emit_failed", event = name.as_str(), error = %error);
        UiError::Tauri {
            operation: name.as_str(),
        }
    }
}

pub fn emit_to<R: Runtime, T: Serialize>(
    app: &AppHandle<R>,
    label: &str,
    name: EventName,
    payload: &T,
) -> Result<(), UiError> {
    app.emit_to(label, name.as_str(), payload)
        .map_err(emit_failed(name))
}

pub fn broadcast<R: Runtime, T: Serialize>(
    app: &AppHandle<R>,
    name: EventName,
    payload: &T,
) -> Result<(), UiError> {
    app.emit(name.as_str(), payload).map_err(emit_failed(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TS_EVENTS: [&str; 21] = [
        "capture:begin",
        "capture:reading",
        "capture:end",
        "overlay:selection-claimed",
        "quick-card:show",
        "quick-card:hide",
        "toast:show",
        "toast:hide",
        "settings:changed",
        "permission:changed",
        "editor:save-requested",
        "editor:saved",
        "tools:changed",
        "settings:show-tab",
        "shortcut:pressed",
        "updater:changed",
        "history:changed",
        "history:text",
        "shelf:show",
        "shelf:hide",
        "shelf:moved",
    ];

    #[test]
    fn event_names_match_ts_and_tauri_charset() {
        let names: Vec<&str> = EventName::ALL.iter().map(|n| n.as_str()).collect();
        assert_eq!(names, TS_EVENTS);
        for name in names {
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-/:_".contains(c)),
                "{name}"
            );
        }
    }
}
