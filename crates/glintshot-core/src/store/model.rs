use std::fmt;
use std::path::PathBuf;

use rusqlite::{ErrorCode, ffi};

use crate::clipboard::ClipboardKind;
use crate::fs_port::FsError;
use crate::history::{Classified, ItemId};
use crate::sensitive::{Finding, SensitiveKind};
use crate::system::AppIdentity;

#[derive(Clone)]
pub struct HistoryPaths {
    pub dir: PathBuf,
    pub db: PathBuf,
    pub images: PathBuf,
    pub thumbs: PathBuf,
}

#[derive(Debug, Clone)]
pub struct NewItem {
    pub item: Classified,
    pub source: Option<AppIdentity>,
    pub sensitive: Option<Finding>,
    pub scale: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSkip {
    LowDisk,
    PinnedFull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    Inserted(ItemId),
    Bumped(ItemId),
    ImageSkipped(ImageSkip),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SectionId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    All,
    Pinned,
    Screenshots,
    Links,
    Code,
    User(SectionId),
}

#[derive(Clone, PartialEq, Eq)]
pub struct UserSection {
    pub id: SectionId,
    pub name: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ItemQuery {
    pub section: Section,
    pub text: String,
    pub after: Option<(u64, ItemId)>,
    pub limit: u16,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ItemRow {
    pub id: ItemId,
    pub kind: ClipboardKind,
    pub sensitive: Option<SensitiveKind>,
    pub tail: Option<String>,
    pub preview: Option<String>,
    pub title: Option<String>,
    pub app: Option<String>,
    pub used_at: u64,
    pub pinned: bool,
    pub truncated: bool,
    pub reduced: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub chars: Option<u32>,
    pub bytes: u64,
    pub file_count: Option<u32>,
    pub plain: bool,
    pub section: Option<SectionId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemPage {
    pub rows: Vec<ItemRow>,
    pub total: u64,
    pub next: Option<(u64, ItemId)>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ItemContent {
    pub kind: ClipboardKind,
    pub text: Option<String>,
    pub html: Option<Vec<u8>>,
    pub rtf: Option<Vec<u8>>,
    pub png: Option<Vec<u8>>,
    pub files: Vec<PathBuf>,
    pub truncated: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub enum PictureText {
    Text(String),
    Empty,
    Hidden,
    Failed,
}

#[derive(Clone, PartialEq, Eq)]
pub enum OcrState {
    None,
    Pending,
    Done(Option<String>),
    Failed,
    Skipped,
}

#[derive(Clone, PartialEq)]
pub struct ItemPreview {
    pub row: ItemRow,
    pub created_at: u64,
    pub text: Option<String>,
    pub text_cut: bool,
    pub ocr: OcrState,
    pub scale: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub total: u64,
    pub pinned: u64,
    pub kept: u64,
    pub old_copy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreNotice {
    Reset,
    Newer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HistoryError {
    #[error("history database cannot be opened")]
    Open,
    #[error("history database was written by a newer version")]
    Newer,
    #[error("history database is damaged")]
    Corrupt,
    #[error("no space left for the history database")]
    Full,
    #[error("history item not found")]
    NotFound,
    #[error("history file failed: {0}")]
    Fs(#[from] FsError),
    #[error("history database failed with code {code}")]
    Db { code: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SectionError {
    #[error("section or history item not found")]
    NotFound,
    #[error("section name is empty, too long or holds a control character")]
    NameInvalid,
    #[error("section name is already in use")]
    NameTaken,
    #[error("no more sections can be added")]
    TooMany,
    #[error(transparent)]
    History(#[from] HistoryError),
}

impl From<rusqlite::Error> for HistoryError {
    fn from(error: rusqlite::Error) -> Self {
        let (rusqlite::Error::SqliteFailure(failure, _)
        | rusqlite::Error::SqlInputError { error: failure, .. }) = error
        else {
            return Self::Db {
                code: ffi::SQLITE_MISMATCH,
            };
        };
        match failure.code {
            ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase => Self::Corrupt,
            ErrorCode::DiskFull => Self::Full,
            ErrorCode::CannotOpen => Self::Open,
            _ => Self::Db {
                code: failure.extended_code.get(),
            },
        }
    }
}

impl fmt::Debug for UserSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserSection")
            .field("id", &self.id)
            .field("name_len", &self.name.len())
            .finish()
    }
}

impl fmt::Debug for ItemQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ItemQuery")
            .field("section", &self.section)
            .field("text_len", &self.text.len())
            .field("after", &self.after)
            .field("limit", &self.limit)
            .finish()
    }
}

impl fmt::Debug for ItemRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ItemRow")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("sensitive", &self.sensitive)
            .field("preview_len", &self.preview.as_ref().map(String::len))
            .field("title_len", &self.title.as_ref().map(String::len))
            .field("used_at", &self.used_at)
            .field("pinned", &self.pinned)
            .field("section", &self.section)
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ItemContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ItemContent")
            .field("kind", &self.kind)
            .field("text_len", &self.text.as_ref().map(String::len))
            .field("html_len", &self.html.as_ref().map(Vec::len))
            .field("rtf_len", &self.rtf.as_ref().map(Vec::len))
            .field("png_len", &self.png.as_ref().map(Vec::len))
            .field("file_count", &self.files.len())
            .field("truncated", &self.truncated)
            .finish()
    }
}

impl fmt::Debug for PictureText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => f
                .debug_struct("Text")
                .field("text_len", &text.len())
                .finish(),
            Self::Empty => f.write_str("Empty"),
            Self::Hidden => f.write_str("Hidden"),
            Self::Failed => f.write_str("Failed"),
        }
    }
}

impl fmt::Debug for OcrState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Pending => f.write_str("Pending"),
            Self::Done(text) => f
                .debug_struct("Done")
                .field("text_len", &text.as_ref().map(String::len))
                .finish(),
            Self::Failed => f.write_str("Failed"),
            Self::Skipped => f.write_str("Skipped"),
        }
    }
}

impl fmt::Debug for ItemPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ItemPreview")
            .field("row", &self.row)
            .field("created_at", &self.created_at)
            .field("text_len", &self.text.as_ref().map(String::len))
            .field("text_cut", &self.text_cut)
            .field("ocr", &self.ocr)
            .field("scale", &self.scale)
            .finish()
    }
}
