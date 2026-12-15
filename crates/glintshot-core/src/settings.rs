use crate::fs_port::FsError;
use crate::shortcut::ShortcutId;
use crate::shortcut::rules::ToolKey;

mod decode;
mod encode;
mod migrate;
mod patch;
mod schema;
mod store;

pub use decode::decode;
pub(crate) use decode::{Obj, Reader, color, named, number, stroke};
pub use encode::encode;
pub use migrate::migrate;
pub(crate) use migrate::{migrate_with, stroke_name_to_points};
pub use patch::{FONT_SIZES_PT, SHELF_HEIGHT, SHELF_WIDTH, SettingsPatch, offered_app};
pub(crate) use schema::named_enum;
pub use schema::{
    AfterCapture, ArrowStyle, ClipboardSettings, ClipboardTypeKey, ClipboardTypes, Editor,
    ExcludedApp, Extras, General, HexColor, LanguagePref, MosaicMode, SaveSettings, Settings,
    ShelfPosition, ShortcutPair, Shortcuts, StrokePt, ToolKeys, Updates,
};
pub use store::SettingsStore;
pub(crate) use store::{DefaultsCause, RawFile, read_raw, write_defaults};

pub const SETTINGS_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("settings file is corrupt")]
    Corrupt,
    #[error("settings io failed: {0}")]
    Io(#[from] FsError),
    #[error("invalid {field}: {reason}")]
    Invalid {
        field: &'static str,
        reason: &'static str,
    },
    #[error("cannot migrate settings from version {from}")]
    Migration { from: u32 },
    #[error("shortcut needs a modifier")]
    ShortcutNeedsModifier,
    #[error("shortcut is already used by {}", .0.as_str())]
    ShortcutDuplicate(ShortcutId),
    #[error("shortcut is reserved by the system")]
    ShortcutReserved,
    #[error("tool key is not one letter or digit")]
    ToolKeyInvalid,
    #[error("tool key is already used by {}", .0.as_str())]
    ToolKeyDuplicate(ToolKey),
    #[error("the list of excluded apps is full")]
    ExcludedAppsFull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarningReason {
    WrongType,
    OutOfRange,
    UnknownVariant,
    DroppedEntry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsWarning {
    pub path: String,
    pub reason: WarningReason,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadReport {
    pub warnings: Vec<SettingsWarning>,
    pub migrated_from: Option<u32>,
    pub recovered_corrupt: bool,
    pub created_default: bool,
    pub persist_failed: bool,
}
