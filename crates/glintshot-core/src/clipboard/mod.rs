use std::fmt;
use std::sync::Arc;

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

#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardRead {
    pub bytes: Vec<u8>,
    pub full_len: usize,
}

impl fmt::Debug for ClipboardRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipboardRead")
            .field("len", &self.bytes.len())
            .field("full_len", &self.full_len)
            .finish()
    }
}

impl ClipboardRead {
    pub fn limited(format: &ClipboardFormat, content: &[u8], max_len: usize) -> Self {
        let full_len = content.len();
        let kept = if full_len <= max_len {
            full_len
        } else {
            match format {
                ClipboardFormat::Png | ClipboardFormat::Tiff => 0,
                ClipboardFormat::PlainText | ClipboardFormat::Html => {
                    char_boundary(content, max_len)
                }
                ClipboardFormat::FileUrls => content[..=max_len]
                    .iter()
                    .rposition(|byte| *byte == b'\n')
                    .unwrap_or(0),
                ClipboardFormat::Rtf | ClipboardFormat::Custom(_) => max_len,
            }
        };
        Self {
            bytes: content[..kept].to_vec(),
            full_len,
        }
    }
}

fn char_boundary(text: &[u8], at: usize) -> usize {
    const MAX_CONTINUATION_BYTES: usize = 3;
    (at.saturating_sub(MAX_CONTINUATION_BYTES)..=at)
        .rev()
        .find(|index| text[*index] & 0xc0 != 0x80)
        .unwrap_or(at)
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
    #[error("the system denies access to the clipboard")]
    Denied,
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
    ) -> Result<Option<ClipboardRead>, ClipboardError>;
    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipSample {
    pub token: ChangeToken,
    pub apps: Vec<AppIdentity>,
}

pub type ClipTick = Arc<dyn Fn() + Send + Sync>;

pub struct ClipSubscription {
    pub max_gap_ms: Option<u64>,
    pub guard: Box<dyn Send>,
}

pub trait ClipboardEvents: Send + Sync {
    fn subscribe(&self, tick: ClipTick) -> Result<ClipSubscription, PlatformError>;
    fn sample(&self) -> Result<ClipSample, PlatformError>;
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
    #[error("paste target runs with higher rights")]
    TargetElevated,
    #[error(transparent)]
    Platform(#[from] PlatformError),
}

pub trait PasteInjector: Send + Sync {
    fn is_available(&self) -> Result<bool, PasteError>;
    fn paste(&self, target: &AppIdentity, mode: PasteMode) -> Result<(), PasteError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: &[u8] = b"123456";

    #[test]
    fn a_read_keeps_what_fits_and_reports_the_whole_length() {
        use ClipboardFormat::*;
        let cases: [(ClipboardFormat, &[u8], usize, &[u8]); 11] = [
            (PlainText, b"abcd", 4, b"abcd"),
            (PlainText, b"abcd", 3, b"abc"),
            (PlainText, "ab\u{1F600}".as_bytes(), 5, b"ab"),
            (Html, "a\u{e9}".as_bytes(), 2, b"a"),
            (Rtf, &[0x61, 0xc3, 0xa9], 2, &[0x61, 0xc3]),
            (Custom("x".to_owned()), b"abcd", 2, b"ab"),
            (Png, IMAGE, IMAGE.len(), IMAGE),
            (Png, IMAGE, IMAGE.len() - 1, b""),
            (Tiff, IMAGE, IMAGE.len() - 1, b""),
            (FileUrls, b"/a\n/bc\n/d", 6, b"/a\n/bc"),
            (FileUrls, b"/a\n/bc\n/d", 5, b"/a"),
        ];
        for (format, content, max_len, kept) in cases {
            let read = ClipboardRead::limited(&format, content, max_len);
            assert_eq!(read.bytes, kept, "{format:?} {max_len}");
            assert_eq!(read.full_len, content.len());
        }
    }

    #[test]
    fn a_read_prints_lengths_only() {
        let read = ClipboardRead {
            bytes: b"SENTINEL".to_vec(),
            full_len: 9,
        };
        assert_eq!(format!("{read:?}"), "ClipboardRead { len: 8, full_len: 9 }");
    }
}
