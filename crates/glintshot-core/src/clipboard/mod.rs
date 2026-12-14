use std::fmt;

use crate::errors::PlatformError;
use crate::settings::named_enum;
use crate::system::AppIdentity;

#[cfg(any(test, feature = "mock"))]
pub mod mock;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ClipboardFormat {
    Png,
    Tiff,
    PlainText,
    Html,
    Rtf,
    FileUrls,
    Custom(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChangeToken(pub i64);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrivacyMarkers {
    pub transient: bool,
    pub concealed: bool,
    pub exclude_from_history: bool,
}

pub struct ClipboardWrite<'a> {
    pub entries: Vec<(ClipboardFormat, &'a [u8])>,
    pub markers: PrivacyMarkers,
}

impl fmt::Debug for ClipboardWrite<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entries: Vec<(&ClipboardFormat, usize)> = self
            .entries
            .iter()
            .map(|(format, bytes)| (format, bytes.len()))
            .collect();
        f.debug_struct("ClipboardWrite")
            .field("entries", &entries)
            .field("markers", &self.markers)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClipboardError {
    #[error("clipboard is unavailable")]
    Unavailable,
    #[error("another app holds the clipboard")]
    Busy,
    #[error("clipboard rejected the write")]
    WriteRejected,
    #[error("clipboard item of {len} bytes is too large")]
    TooLarge { len: usize },
    #[error("{operation} is not implemented before {milestone}")]
    NotImplemented {
        operation: &'static str,
        milestone: &'static str,
    },
    #[error(transparent)]
    Platform(#[from] PlatformError),
}

pub trait ClipboardBackend: Send + Sync {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError>;
    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError>;
    fn read(
        &self,
        format: &ClipboardFormat,
        max_len: usize,
    ) -> Result<Option<Vec<u8>>, ClipboardError>;
    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardKind {
    Text,
    RichText,
    Link,
    Image,
    File,
    Color,
    Code,
    Screenshot,
}

named_enum!(ClipboardKind {
    Text => "text",
    RichText => "rich_text",
    Link => "link",
    Image => "image",
    Screenshot => "screenshot",
    File => "file",
    Color => "color",
    Code => "code",
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteMode {
    Normal,
    PlainText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PasteError {
    #[error("accessibility permission is denied")]
    AccessibilityDenied,
    #[error("secure input is active")]
    SecureInput,
    #[error("paste target is gone")]
    TargetGone,
    #[error(transparent)]
    Platform(#[from] PlatformError),
}

pub trait PasteInjector: Send + Sync {
    fn is_available(&self) -> Result<bool, PasteError>;
    fn paste(&self, target: &AppIdentity, mode: PasteMode) -> Result<(), PasteError>;
}
