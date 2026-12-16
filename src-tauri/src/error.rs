use std::collections::BTreeMap;

use glintshot_core::capture::CaptureError;
use glintshot_core::capture::driver::DriverError;
use glintshot_core::capture::export::ExportError;
use glintshot_core::clipboard::ClipboardError;
use glintshot_core::drag_out::DragOutError;
use glintshot_core::errors::PlatformError;
use glintshot_core::fs_port::FsError;
use glintshot_core::history::{PasteFailed, QueueFull, ShelfError};
use glintshot_core::post_capture::PostCaptureError;
use glintshot_core::save::SaveError;
use glintshot_core::settings::SettingsError;
use glintshot_core::store::{HistoryError, SectionError};
use glintshot_core::system::AutostartError;
use glintshot_core::ui_port::UiError;
use glintshot_core::updater::RequestRefused;
use serde::Serialize;

use crate::hotkeys::ShortcutPatchError;

pub const LAUNCH_ERROR_KEY: &str = "settings.general.launchError";
pub const FOLDER_INVALID_KEY: &str = "settings.general.folderInvalid";
pub const NOT_AN_APP_KEY: &str = "settings.clipboard.notAnApp";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    InvalidInput,
    NotFound,
    CaptureInactive,
    PermissionDenied,
    CaptureFailed,
    TooLarge,
    DisplayChanged,
    ClipboardFailed,
    ClipboardBusy,
    SaveFailed,
    SaveFolderInvalid,
    SettingsInvalid,
    AutostartFailed,
    DialogCancelled,
    Unsupported,
    ImageInvalid,
    SaveTargetInvalid,
    LimitReached,
    DragFailed,
    ShortcutNeedsModifier,
    ShortcutDuplicate,
    ShortcutReserved,
    ShortcutInUse,
    ToolKeyInvalid,
    ToolKeyDuplicate,
    UpdaterBusy,
    UpdaterUnconfigured,
    HistoryFailed,
    Internal,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 29] = [
        Self::InvalidInput,
        Self::NotFound,
        Self::CaptureInactive,
        Self::PermissionDenied,
        Self::CaptureFailed,
        Self::TooLarge,
        Self::DisplayChanged,
        Self::ClipboardFailed,
        Self::ClipboardBusy,
        Self::SaveFailed,
        Self::SaveFolderInvalid,
        Self::SettingsInvalid,
        Self::AutostartFailed,
        Self::DialogCancelled,
        Self::Unsupported,
        Self::ImageInvalid,
        Self::SaveTargetInvalid,
        Self::LimitReached,
        Self::DragFailed,
        Self::ShortcutNeedsModifier,
        Self::ShortcutDuplicate,
        Self::ShortcutReserved,
        Self::ShortcutInUse,
        Self::ToolKeyInvalid,
        Self::ToolKeyDuplicate,
        Self::UpdaterBusy,
        Self::UpdaterUnconfigured,
        Self::HistoryFailed,
        Self::Internal,
    ];

    pub fn message_key(self) -> &'static str {
        match self {
            Self::InvalidInput => "error.invalid-input",
            Self::NotFound => "error.not-found",
            Self::CaptureInactive => "error.capture-inactive",
            Self::PermissionDenied => "error.permission-denied",
            Self::CaptureFailed => "error.capture-failed",
            Self::TooLarge => "error.too-large",
            Self::DisplayChanged => "error.display-changed",
            Self::ClipboardFailed => "error.clipboard-failed",
            Self::ClipboardBusy => "error.clipboard-busy",
            Self::SaveFailed => "error.save-failed",
            Self::SaveFolderInvalid => "error.save-folder-invalid",
            Self::SettingsInvalid => "error.settings-invalid",
            Self::AutostartFailed => "error.autostart-failed",
            Self::DialogCancelled => "error.dialog-cancelled",
            Self::Unsupported => "error.unsupported",
            Self::ImageInvalid => "error.image-invalid",
            Self::SaveTargetInvalid => "error.save-target-invalid",
            Self::LimitReached => "error.limit-reached",
            Self::DragFailed => "error.drag-failed",
            Self::ShortcutNeedsModifier => "error.shortcut-needs-modifier",
            Self::ShortcutDuplicate => "error.shortcut-duplicate",
            Self::ShortcutReserved => "error.shortcut-reserved",
            Self::ShortcutInUse => "error.shortcut-in-use",
            Self::ToolKeyInvalid => "error.tool-key-invalid",
            Self::ToolKeyDuplicate => "error.tool-key-duplicate",
            Self::UpdaterBusy => "error.updater-busy",
            Self::UpdaterUnconfigured => "error.updater-unconfigured",
            Self::HistoryFailed => "error.history-failed",
            Self::Internal => "error.internal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: ErrorCode,
    pub message_key: &'static str,
    pub params: BTreeMap<&'static str, String>,
}

impl CommandError {
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            message_key: code.message_key(),
            params: BTreeMap::new(),
        }
    }

    pub fn with_key(code: ErrorCode, message_key: &'static str) -> Self {
        Self {
            message_key,
            ..Self::new(code)
        }
    }

    pub fn with_param(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.params.insert(name, value.into());
        self
    }

    pub fn invalid_input() -> Self {
        Self::new(ErrorCode::InvalidInput)
    }

    pub fn not_found() -> Self {
        Self::new(ErrorCode::NotFound)
    }

    pub fn internal(code: &'static str, error: &dyn std::fmt::Display) -> Self {
        tracing::warn!(code, error = %error);
        Self::new(ErrorCode::Internal)
    }
}

impl From<ExportError> for CommandError {
    fn from(error: ExportError) -> Self {
        Self::new(match error {
            ExportError::CaptureNotActive => ErrorCode::CaptureInactive,
            ExportError::DimensionsOutOfRange { width, height } if width > 0 && height > 0 => {
                ErrorCode::TooLarge
            }
            ExportError::LargerThanMonitor | ExportError::OverPixelBudget => ErrorCode::TooLarge,
            ExportError::InvalidMeta
            | ExportError::LargerThanSource
            | ExportError::ScaleMismatch
            | ExportError::UnknownMonitor
            | ExportError::DimensionsOutOfRange { .. }
            | ExportError::LengthMismatch { .. }
            | ExportError::RectOutsideMonitor
            | ExportError::RectSizeMismatch => ErrorCode::InvalidInput,
        })
    }
}

impl From<SettingsError> for CommandError {
    fn from(error: SettingsError) -> Self {
        match error {
            SettingsError::Invalid { .. } => Self::new(ErrorCode::SettingsInvalid),
            SettingsError::ShortcutNeedsModifier => Self::with_key(
                ErrorCode::ShortcutNeedsModifier,
                "shortcuts.error.needsModifier",
            ),
            SettingsError::ShortcutDuplicate(id) => {
                Self::with_key(ErrorCode::ShortcutDuplicate, "shortcuts.error.duplicate")
                    .with_param("id", id.as_str())
            }
            SettingsError::ShortcutReserved => {
                Self::with_key(ErrorCode::ShortcutReserved, "shortcuts.warning.reserved")
            }
            SettingsError::ExcludedAppsFull => Self::new(ErrorCode::LimitReached),
            SettingsError::ToolKeyInvalid => {
                Self::with_key(ErrorCode::ToolKeyInvalid, "shortcuts.error.toolKey")
            }
            SettingsError::ToolKeyDuplicate(tool) => {
                Self::with_key(ErrorCode::ToolKeyDuplicate, "shortcuts.error.toolDuplicate")
                    .with_param("tool", tool.as_str())
            }
            other => Self::internal("settings_failed", &other),
        }
    }
}

impl From<ShortcutPatchError> for CommandError {
    fn from(error: ShortcutPatchError) -> Self {
        match error {
            ShortcutPatchError::Settings(error) => Self::from(error),
            ShortcutPatchError::Change(failed) => {
                tracing::warn!(code = "shortcut_in_use", shortcut = failed.id.as_str());
                Self::with_key(ErrorCode::ShortcutInUse, "shortcuts.error.inUse")
            }
        }
    }
}

impl From<PostCaptureError> for CommandError {
    fn from(error: PostCaptureError) -> Self {
        match error {
            PostCaptureError::UnknownShot { .. } => Self::new(ErrorCode::NotFound),
            PostCaptureError::Clipboard(ClipboardError::Busy) => {
                Self::new(ErrorCode::ClipboardBusy)
            }
            PostCaptureError::Clipboard(_) => Self::new(ErrorCode::ClipboardFailed),
            PostCaptureError::Save(SaveError::TargetInvalid) => {
                Self::new(ErrorCode::SaveTargetInvalid)
            }
            PostCaptureError::Save(_) => Self::new(ErrorCode::SaveFailed),
            PostCaptureError::UnknownPin { .. } => Self::new(ErrorCode::NotFound),
            PostCaptureError::EditorLimit | PostCaptureError::PinLimit => {
                Self::new(ErrorCode::LimitReached)
            }
            PostCaptureError::Encode(_) => Self::new(ErrorCode::CaptureFailed),
            other @ (PostCaptureError::Recents(_) | PostCaptureError::Ui(_)) => {
                Self::internal("post_capture_failed", &other)
            }
        }
    }
}

impl From<DragOutError> for CommandError {
    fn from(error: DragOutError) -> Self {
        if error == DragOutError::NotFound {
            return Self::not_found();
        }
        tracing::warn!(code = "card_drag_failed", error = %error);
        Self::new(ErrorCode::DragFailed)
    }
}

impl From<FsError> for CommandError {
    fn from(error: FsError) -> Self {
        tracing::warn!(code = "save_folder_invalid", error = %error);
        Self::with_key(ErrorCode::SaveFolderInvalid, FOLDER_INVALID_KEY)
    }
}

impl From<HistoryError> for CommandError {
    fn from(error: HistoryError) -> Self {
        if error == HistoryError::NotFound {
            return Self::not_found();
        }
        tracing::warn!(code = "history_failed", error = %error);
        Self::new(ErrorCode::HistoryFailed)
    }
}

impl From<SectionError> for CommandError {
    fn from(error: SectionError) -> Self {
        let refused = |key| Self::with_key(ErrorCode::InvalidInput, key);
        match error {
            SectionError::NotFound => Self::not_found(),
            SectionError::NameInvalid => refused("shelf.section.invalid"),
            SectionError::NameTaken => refused("shelf.section.taken"),
            SectionError::TooMany => refused("shelf.section.limit"),
            SectionError::History(error) => Self::from(error),
        }
    }
}

impl From<PasteFailed> for CommandError {
    fn from(error: PasteFailed) -> Self {
        match error {
            PasteFailed::NotFound => Self::not_found(),
            PasteFailed::InvalidInput => Self::invalid_input(),
            PasteFailed::Busy | PasteFailed::Clipboard(ClipboardError::Busy) => {
                Self::new(ErrorCode::ClipboardBusy)
            }
            PasteFailed::Clipboard(_) => Self::new(ErrorCode::ClipboardFailed),
            PasteFailed::History(error) => Self::from(error),
        }
    }
}

impl From<QueueFull> for CommandError {
    fn from(_: QueueFull) -> Self {
        Self::with_key(ErrorCode::LimitReached, "shelf.queue.full")
    }
}

impl From<ShelfError> for CommandError {
    fn from(error: ShelfError) -> Self {
        match error {
            ShelfError::NotOpen => Self::invalid_input(),
            ShelfError::Ui(error) => Self::from(error),
            ShelfError::Settings(error) => Self::from(error),
        }
    }
}

impl From<AutostartError> for CommandError {
    fn from(_: AutostartError) -> Self {
        Self::with_key(ErrorCode::AutostartFailed, LAUNCH_ERROR_KEY)
    }
}

impl From<PlatformError> for CommandError {
    fn from(error: PlatformError) -> Self {
        match error {
            PlatformError::Unsupported { .. } => Self::new(ErrorCode::Unsupported),
            other => Self::internal("platform_failed", &other),
        }
    }
}

impl From<UiError> for CommandError {
    fn from(error: UiError) -> Self {
        Self::internal("ui_failed", &error)
    }
}

impl From<RequestRefused> for CommandError {
    fn from(refused: RequestRefused) -> Self {
        Self::new(match refused {
            RequestRefused::Busy => ErrorCode::UpdaterBusy,
            RequestRefused::Unconfigured => ErrorCode::UpdaterUnconfigured,
            RequestRefused::NotNow => ErrorCode::InvalidInput,
        })
    }
}

impl From<DriverError> for CommandError {
    fn from(error: DriverError) -> Self {
        match error {
            DriverError::Capture(CaptureError::PermissionDenied) => {
                Self::new(ErrorCode::PermissionDenied)
            }
            other => Self::internal("dispatch_failed", &other),
        }
    }
}

#[cfg(test)]
mod tests {
    use glintshot_core::drag_out::DragError;

    use super::*;

    #[test]
    fn export_errors_map_to_the_design_codes() {
        let cases = [
            (ExportError::InvalidMeta, ErrorCode::InvalidInput),
            (ExportError::CaptureNotActive, ErrorCode::CaptureInactive),
            (ExportError::UnknownMonitor, ErrorCode::InvalidInput),
            (
                ExportError::DimensionsOutOfRange {
                    width: 0,
                    height: 0,
                },
                ErrorCode::InvalidInput,
            ),
            (
                ExportError::DimensionsOutOfRange {
                    width: 100_000,
                    height: 100_000,
                },
                ErrorCode::TooLarge,
            ),
            (
                ExportError::LengthMismatch {
                    expected: 8,
                    actual: 7,
                },
                ErrorCode::InvalidInput,
            ),
            (ExportError::LargerThanMonitor, ErrorCode::TooLarge),
            (ExportError::RectOutsideMonitor, ErrorCode::InvalidInput),
            (ExportError::RectSizeMismatch, ErrorCode::InvalidInput),
            (ExportError::LargerThanSource, ErrorCode::InvalidInput),
            (ExportError::ScaleMismatch, ErrorCode::InvalidInput),
            (ExportError::OverPixelBudget, ErrorCode::TooLarge),
        ];
        for (error, code) in cases {
            assert_eq!(CommandError::from(error).code, code, "{error:?}");
        }
    }

    #[test]
    fn post_capture_errors_map_without_content() {
        assert_eq!(
            CommandError::from(PostCaptureError::UnknownShot { id: 9 }),
            CommandError::new(ErrorCode::NotFound)
        );
        assert_eq!(
            CommandError::from(PostCaptureError::Save(SaveError::FolderUnavailable)).code,
            ErrorCode::SaveFailed
        );
        assert_eq!(
            CommandError::from(PostCaptureError::Save(SaveError::TargetInvalid)),
            CommandError::new(ErrorCode::SaveTargetInvalid)
        );
        assert_eq!(
            CommandError::from(PostCaptureError::EditorLimit),
            CommandError::new(ErrorCode::LimitReached)
        );
        assert_eq!(
            CommandError::from(PostCaptureError::PinLimit),
            CommandError::new(ErrorCode::LimitReached)
        );
        assert_eq!(
            CommandError::from(PostCaptureError::UnknownPin { id: 9 }),
            CommandError::new(ErrorCode::NotFound)
        );
        assert_eq!(
            CommandError::from(PostCaptureError::Clipboard(ClipboardError::Unavailable)).code,
            ErrorCode::ClipboardFailed
        );
        assert_eq!(
            CommandError::from(PostCaptureError::Clipboard(ClipboardError::Busy)),
            CommandError::with_key(ErrorCode::ClipboardBusy, "error.clipboard-busy")
        );
        assert_eq!(
            CommandError::from(PostCaptureError::Ui(UiError::Tauri { operation: "x" })).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn only_a_missing_item_is_told_apart_from_a_failed_history() {
        assert_eq!(
            CommandError::from(HistoryError::NotFound),
            CommandError::new(ErrorCode::NotFound)
        );
        for error in [
            HistoryError::Open,
            HistoryError::Newer,
            HistoryError::Corrupt,
            HistoryError::Full,
            HistoryError::Fs(FsError::PermissionDenied),
            HistoryError::Db { code: 5 },
        ] {
            assert_eq!(
                CommandError::from(error),
                CommandError::with_key(ErrorCode::HistoryFailed, "error.history-failed")
            );
        }
    }

    #[test]
    fn a_second_paste_is_told_as_a_busy_clipboard() {
        assert_eq!(
            CommandError::from(PasteFailed::Busy),
            CommandError::new(ErrorCode::ClipboardBusy)
        );
    }

    #[test]
    fn only_a_missing_card_is_told_apart_from_a_failed_drag() {
        assert_eq!(
            CommandError::from(DragOutError::NotFound),
            CommandError::new(ErrorCode::NotFound)
        );
        for error in [
            DragOutError::File(SaveError::CollisionLimit),
            DragOutError::Folder(FsError::NoSpace),
            DragOutError::Drag(DragError::Busy),
            DragOutError::Drag(DragError::Platform(PlatformError::Unsupported {
                operation: "drag",
            })),
        ] {
            assert_eq!(
                CommandError::from(error),
                CommandError::with_key(ErrorCode::DragFailed, "error.drag-failed")
            );
        }
    }

    #[test]
    fn settings_autostart_platform_and_fs_errors_map() {
        assert_eq!(
            CommandError::from(SettingsError::Invalid {
                field: "f",
                reason: "r"
            })
            .code,
            ErrorCode::SettingsInvalid
        );
        assert_eq!(
            CommandError::from(SettingsError::Corrupt).code,
            ErrorCode::Internal
        );
        assert_eq!(
            CommandError::from(AutostartError::Unsupported),
            CommandError::with_key(ErrorCode::AutostartFailed, LAUNCH_ERROR_KEY)
        );
        assert_eq!(
            CommandError::from(PlatformError::Unsupported { operation: "x" }).code,
            ErrorCode::Unsupported
        );
        assert_eq!(
            CommandError::from(PlatformError::Os {
                operation: "x",
                code: 1
            })
            .code,
            ErrorCode::Internal
        );
        assert_eq!(
            CommandError::from(FsError::PermissionDenied),
            CommandError::with_key(ErrorCode::SaveFolderInvalid, FOLDER_INVALID_KEY)
        );
        assert_eq!(
            CommandError::from(DriverError::Capture(CaptureError::PermissionDenied)).code,
            ErrorCode::PermissionDenied
        );
    }
}
