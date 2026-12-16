use std::collections::BTreeMap;
use std::fmt;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use glintshot_core::app_state::{ToolId, ToolState};
use glintshot_core::capture::controller::{CaptureIntent, CloseReason};
use glintshot_core::capture::frame_cache::{FrameEncoding, FrameMeta};
use glintshot_core::capture::window_list::WindowTarget;
use glintshot_core::clipboard::ClipboardKind;
use glintshot_core::filename::validate_pattern;
use glintshot_core::geometry::{LogicalRect, MonitorId, MonitorInfo, shelf_range};
use glintshot_core::history::{
    CopyOnlyCause, HistoryState, ItemId, PasteOutcome, decode_files, shown,
};
use glintshot_core::i18n::{Locale, native_name, resolve};
use glintshot_core::image_ops::ImageFormat;
use glintshot_core::ocr::ReadOutcome;
use glintshot_core::pin::PinAction;
use glintshot_core::post_capture::{CardAction, EditOutcome, EditorSaved};
use glintshot_core::sensitive::SensitiveKind;
use glintshot_core::settings::{
    ArrowStyle, ClipboardTypeKey, HexColor, LanguagePref, MosaicMode, Platform, SHELF_HEIGHT,
    SHELF_WIDTH, Settings, SettingsPatch, ShelfPosition, ShortcutPair, Shortcuts, StrokePt,
    ToolKeys, Updates, encode,
};
use glintshot_core::shortcut::ShortcutId;
use glintshot_core::shortcut::rules::ToolKey;
use glintshot_core::store::{
    ItemPage, ItemPreview, ItemQuery, ItemRow, MAX_PAGE, OcrState, Section, SectionId, UserSection,
};
use glintshot_core::system::{AppRef, AutostartError, PermissionState};
use glintshot_core::tray_model::SettingsTab;
use glintshot_core::ui_port::{ShelfFrame, ShelfOpen, ToastAction, ToastSpec};
use glintshot_core::updater::{CheckFailure, ReadyActivity, ReadyProblem, UpdaterState};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::error::{CommandError, ErrorCode};
use crate::windows_folder;

pub use glintshot_core::quick_card::{CardStatus, QuickCardView};

const TOOL_IDS: [ToolId; 12] = [
    ToolId::Rect,
    ToolId::Ellipse,
    ToolId::Line,
    ToolId::Arrow,
    ToolId::Pen,
    ToolId::Highlighter,
    ToolId::Mosaic,
    ToolId::Text,
    ToolId::Step,
    ToolId::Select,
    ToolId::Image,
    ToolId::Crop,
];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorView {
    pub id: u32,
    pub logical: LogicalRect,
    pub physical_width: u32,
    pub physical_height: u32,
    pub scale: f64,
}

impl From<&MonitorInfo> for MonitorView {
    fn from(m: &MonitorInfo) -> Self {
        Self {
            id: m.id.0,
            logical: m.logical,
            physical_width: m.physical.width,
            physical_height: m.physical.height,
            scale: m.scale.get(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FrameMetaView {
    pub width: u32,
    pub height: u32,
    pub encoding: &'static str,
}

impl From<&FrameMeta> for FrameMetaView {
    fn from(m: &FrameMeta) -> Self {
        Self {
            width: m.width,
            height: m.height,
            encoding: match m.encoding {
                FrameEncoding::Rgba8 => "rgba8",
                FrameEncoding::Png => "png",
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefaultsView {
    pub tool: Option<&'static str>,
    pub color: String,
    pub stroke: u8,
    pub font_size_pt: u8,
    pub mosaic_intensity: u8,
    pub mosaic_mode: &'static str,
    pub arrow_style: &'static str,
    pub tool_keys: BTreeMap<&'static str, String>,
    pub remember_last_tool: bool,
    pub save_retina_2x: bool,
}

impl ToolDefaultsView {
    pub fn new(settings: &Settings, last_tool: Option<&ToolState>) -> Self {
        let editor = &settings.editor;
        let keys = &settings.shortcuts.tools;
        let remembered = last_tool.filter(|_| editor.remember_last_tool);
        let tool_keys = TOOL_IDS
            .iter()
            .map(|id| {
                let key = match id {
                    ToolId::Rect => keys.rect,
                    ToolId::Ellipse => keys.ellipse,
                    ToolId::Line => keys.line,
                    ToolId::Arrow => keys.arrow,
                    ToolId::Pen => keys.pen,
                    ToolId::Highlighter => keys.highlight,
                    ToolId::Mosaic => keys.mosaic,
                    ToolId::Text => keys.text,
                    ToolId::Step => keys.step,
                    ToolId::Select => keys.select,
                    ToolId::Image => keys.image,
                    ToolId::Crop => keys.crop,
                };
                (id.as_str(), key.to_string())
            })
            .collect();
        Self {
            tool: remembered.and_then(|s| s.tool).map(ToolId::as_str),
            color: remembered
                .map_or(&editor.default_color, |s| &s.color)
                .as_str()
                .to_owned(),
            stroke: remembered.map_or(editor.stroke_width, |s| s.stroke).get(),
            font_size_pt: editor.font_size_pt,
            mosaic_intensity: editor.mosaic_intensity,
            mosaic_mode: editor.mosaic_mode.as_str(),
            arrow_style: editor.arrow_style.as_str(),
            tool_keys,
            remember_last_tool: editor.remember_last_tool,
            save_retina_2x: editor.save_retina_2x,
        }
    }
}

pub fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::MacOs => "macos",
        Platform::Windows => "windows",
    }
}

pub fn capture_intent_name(intent: CaptureIntent) -> &'static str {
    match intent {
        CaptureIntent::Capture => "capture",
        CaptureIntent::Text => "text",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WindowRectView {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl From<&WindowTarget> for WindowRectView {
    fn from(window: &WindowTarget) -> Self {
        Self {
            id: window.id,
            x: window.rect.x,
            y: window.rect.y,
            width: window.rect.width,
            height: window.rect.height,
        }
    }
}

pub fn windows_on(monitor: MonitorId, windows: &[WindowTarget]) -> Vec<WindowRectView> {
    windows
        .iter()
        .filter(|window| window.monitor == monitor)
        .map(WindowRectView::from)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureBeginEvent {
    pub capture_id: u64,
    pub monitor: MonitorView,
    pub frame: FrameMetaView,
    pub tools: ToolDefaultsView,
    pub platform: &'static str,
    pub cursor_here: bool,
    pub intent: &'static str,
    pub windows: Vec<WindowRectView>,
}

pub fn close_reason_name(reason: &CloseReason) -> &'static str {
    match reason {
        CloseReason::Finished(_) => "finished",
        CloseReason::Cancelled => "cancelled",
        CloseReason::DisplayChanged => "displayChanged",
        CloseReason::Failed => "failed",
        CloseReason::PaintTimeout => "paintTimeout",
        CloseReason::ReadTimeout => "read-timeout",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureEndEvent {
    pub capture_id: u64,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureReadingEvent {
    pub capture_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCardHideEvent {
    pub shot_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToastActionView {
    pub id: &'static str,
    pub label_key: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToastView {
    pub id: u64,
    pub key: &'static str,
    pub params: BTreeMap<&'static str, String>,
    pub action: Option<ToastActionView>,
}

impl From<&ToastSpec> for ToastView {
    fn from(spec: &ToastSpec) -> Self {
        Self {
            id: spec.id.0,
            key: spec.key.i18n_key(),
            params: spec.params.clone(),
            action: spec.action.map(|action| match action {
                ToastAction::ChooseFolder { .. } => ToastActionView {
                    id: "chooseFolder",
                    label_key: "toast.action.chooseFolder",
                },
                ToastAction::OpenAccessibility => ToastActionView {
                    id: "openAccessibility",
                    label_key: "toast.action.openAccessibility",
                },
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToastHideEvent {
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionClaimedEvent {
    pub capture_id: u64,
    pub monitor_id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinishActionView {
    Done,
    Copy,
    Save,
    Pin,
    Ocr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinishSourceView {
    Area,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PixelRectView {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishMetaView {
    pub capture: u64,
    pub monitor: u32,
    pub width: u32,
    pub height: u32,
    pub action: FinishActionView,
    pub rect: PixelRectView,
    pub source: FinishSourceView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FinishOutcomeView {
    Shot { shot_id: u64 },
    Text { status: TextStatus, chars: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextStatus {
    Copied,
    NoText,
    TooLarge,
    NoEngine,
    Busy,
    Failed,
    ClipboardFailed,
    TimedOut,
    Cancelled,
}

impl From<ReadOutcome> for FinishOutcomeView {
    fn from(outcome: ReadOutcome) -> Self {
        let (status, chars) = match outcome {
            ReadOutcome::Copied { chars } => (TextStatus::Copied, chars),
            ReadOutcome::NoText => (TextStatus::NoText, 0),
            ReadOutcome::TooLarge => (TextStatus::TooLarge, 0),
            ReadOutcome::NoEngine => (TextStatus::NoEngine, 0),
            ReadOutcome::Busy => (TextStatus::Busy, 0),
            ReadOutcome::Failed => (TextStatus::Failed, 0),
            ReadOutcome::ClipboardFailed => (TextStatus::ClipboardFailed, 0),
            ReadOutcome::TimedOut => (TextStatus::TimedOut, 0),
            ReadOutcome::Cancelled => (TextStatus::Cancelled, 0),
        };
        Self::Text { status, chars }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdaterStateName {
    Unconfigured,
    Idle,
    Checking,
    Available,
    Downloading,
    Ready,
    ManualOnly,
    CheckFailed,
    SignatureInvalid,
    InstallFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdaterActivity {
    Checking,
    Downloading,
    Installing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdaterProblem {
    Offline,
    Server,
    Invalid,
    Download,
    Signature,
}

impl From<CheckFailure> for UpdaterProblem {
    fn from(reason: CheckFailure) -> Self {
        match reason {
            CheckFailure::Offline => Self::Offline,
            CheckFailure::Server => Self::Server,
            CheckFailure::Invalid => Self::Invalid,
            CheckFailure::Download => Self::Download,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryStateView {
    pub total: u64,
    pub pinned: u64,
    pub kept: u64,
    pub old_copy: bool,
    pub read_denied: bool,
}

impl From<&HistoryState> for HistoryStateView {
    fn from(state: &HistoryState) -> Self {
        Self {
            total: state.counts.total,
            pinned: state.counts.pinned,
            kept: state.counts.kept,
            old_copy: state.counts.old_copy,
            read_denied: state.read_denied,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RangeView {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ClipboardOverview {
    #[serde(flatten)]
    pub history: HistoryStateView,
    pub horizontal: RangeView,
    pub vertical: RangeView,
}

impl ClipboardOverview {
    pub fn new(history: &HistoryState, monitor: Option<&MonitorInfo>) -> Self {
        let range = |position, stored: RangeInclusive<u32>| {
            let (min, max) = (f64::from(*stored.start()), f64::from(*stored.end()));
            monitor.map_or(RangeView { min, max }, |monitor| {
                let fitting = shelf_range(position, monitor);
                RangeView {
                    min: fitting.min,
                    max: fitting.max.min(max),
                }
            })
        };
        Self {
            history: HistoryStateView::from(history),
            horizontal: range(ShelfPosition::Bottom, SHELF_HEIGHT),
            vertical: range(ShelfPosition::Left, SHELF_WIDTH),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppRefView {
    pub id: String,
    pub name: String,
}

impl fmt::Debug for AppRefView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppRefView")
            .field("id_len", &self.id.len())
            .field("name_len", &self.name.len())
            .finish()
    }
}

impl From<AppRef> for AppRefView {
    fn from(AppRef { id, name }: AppRef) -> Self {
        Self { id, name }
    }
}

fn item_kind_name(kind: ClipboardKind) -> &'static str {
    match kind {
        ClipboardKind::RichText => "richText",
        ClipboardKind::Text
        | ClipboardKind::Link
        | ClipboardKind::Image
        | ClipboardKind::Screenshot
        | ClipboardKind::File
        | ClipboardKind::Color
        | ClipboardKind::Code => kind.as_str(),
    }
}

fn sensitive_kind_name(kind: SensitiveKind) -> &'static str {
    match kind {
        SensitiveKind::Card => "card",
        SensitiveKind::Iban => "iban",
        SensitiveKind::ApiKey => "accessKey",
        SensitiveKind::Jwt => "token",
        SensitiveKind::PrivateKey => "privateKey",
        SensitiveKind::Secret => "secret",
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfItem {
    pub id: i64,
    pub kind: &'static str,
    pub sensitive: Option<&'static str>,
    pub masked: bool,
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
    pub bytes: Option<u64>,
    pub file_count: Option<u32>,
    pub plain: bool,
    pub section: Option<i64>,
}

impl fmt::Debug for ShelfItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShelfItem")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("sensitive", &self.sensitive)
            .field("masked", &self.masked)
            .field("preview_len", &self.preview.as_ref().map(String::len))
            .field("title_len", &self.title.as_ref().map(String::len))
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

fn first_file_name(list: &str, stored_chars: Option<u32>) -> Option<String> {
    let is_whole = stored_chars.is_some_and(|stored| list.chars().count() >= stored as usize);
    if !is_whole && !list.contains('\n') {
        return None;
    }
    let first = decode_files(list).into_iter().next()?;
    Some(first.file_name()?.to_string_lossy().into_owned())
}

fn row_preview(row: &ItemRow) -> Option<String> {
    let preview = row.preview.as_deref()?;
    match row.kind {
        ClipboardKind::File => first_file_name(preview, row.chars),
        _ => Some(preview.to_owned()),
    }
}

impl From<(&ItemRow, bool)> for ShelfItem {
    fn from((row, mask_sensitive): (&ItemRow, bool)) -> Self {
        let view = shown(
            row.sensitive,
            row.tail.clone(),
            row_preview(row),
            row.title.clone(),
            mask_sensitive,
        );
        Self {
            id: row.id.0,
            kind: item_kind_name(row.kind),
            sensitive: row.sensitive.map(sensitive_kind_name),
            masked: view.masked,
            tail: view.tail,
            preview: view.preview,
            title: view.title,
            app: row.app.clone(),
            used_at: row.used_at,
            pinned: row.pinned,
            truncated: row.truncated,
            reduced: row.reduced,
            width: row.width,
            height: row.height,
            chars: row.chars.filter(|_| !view.masked),
            bytes: (!view.masked).then_some(row.bytes),
            file_count: row.file_count,
            plain: row.plain,
            section: row.section.map(|SectionId(id)| id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShelfCursor {
    pub used_at: u64,
    pub id: i64,
}

fn row_id(id: i64) -> Result<i64, &'static str> {
    (id > 0).then_some(id).ok_or("not a row id")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "i64")]
pub struct ShelfItemId(pub ItemId);

impl TryFrom<i64> for ShelfItemId {
    type Error = &'static str;

    fn try_from(id: i64) -> Result<Self, Self::Error> {
        row_id(id).map(|id| Self(ItemId(id)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShelfSection {
    All,
    Pinned,
    Screenshots,
    Links,
    Code,
    User(ShelfSectionId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "i64")]
pub struct ShelfSectionId(pub SectionId);

impl TryFrom<i64> for ShelfSectionId {
    type Error = &'static str;

    fn try_from(id: i64) -> Result<Self, Self::Error> {
        row_id(id).map(|id| Self(SectionId(id)))
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct TypedSectionName(pub String);

impl fmt::Debug for TypedSectionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TypedSectionName")
            .field(&self.0.len())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct ShelfSectionView {
    pub id: i64,
    pub name: String,
}

impl fmt::Debug for ShelfSectionView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShelfSectionView")
            .field("id", &self.id)
            .field("name_len", &self.name.len())
            .finish()
    }
}

impl From<&UserSection> for ShelfSectionView {
    fn from(section: &UserSection) -> Self {
        Self {
            id: section.id.0,
            name: section.name.clone(),
        }
    }
}

impl From<ShelfSection> for Section {
    fn from(section: ShelfSection) -> Self {
        match section {
            ShelfSection::All => Self::All,
            ShelfSection::Pinned => Self::Pinned,
            ShelfSection::Screenshots => Self::Screenshots,
            ShelfSection::Links => Self::Links,
            ShelfSection::Code => Self::Code,
            ShelfSection::User(ShelfSectionId(id)) => Self::User(id),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShelfQuery {
    section: ShelfSection,
    text: String,
    #[serde(deserialize_with = "Option::deserialize")]
    after: Option<ShelfCursor>,
    limit: u16,
}

impl fmt::Debug for ShelfQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShelfQuery")
            .field("section", &self.section)
            .field("text_len", &self.text.len())
            .field("after", &self.after)
            .field("limit", &self.limit)
            .finish()
    }
}

const MAX_SEARCH_CHARS: usize = 200;

impl ShelfQuery {
    pub fn into_query(self) -> Result<ItemQuery, CommandError> {
        let is_valid = self.text.chars().count() <= MAX_SEARCH_CHARS
            && (1..=MAX_PAGE).contains(&self.limit)
            && self.after.is_none_or(|after| after.id >= 0);
        if !is_valid {
            return Err(CommandError::invalid_input());
        }
        Ok(ItemQuery {
            section: self.section.into(),
            text: self.text,
            after: self.after.map(|after| (after.used_at, ItemId(after.id))),
            limit: self.limit,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ShelfFileStatus {
    pub id: i64,
    pub missing: bool,
    pub bytes: Option<u64>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct ShelfRevealView {
    pub text: String,
}

impl fmt::Debug for ShelfRevealView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShelfRevealView")
            .field("text_len", &self.text.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PictureState {
    Reading,
    Done,
    Empty,
    Failed,
    Off,
    Hidden,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct PicturePreview {
    pub state: PictureState,
    pub text: Option<String>,
}

impl fmt::Debug for PicturePreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PicturePreview")
            .field("state", &self.state)
            .field("text_len", &self.text.as_ref().map(String::len))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureReading {
    pub is_on: bool,
    pub can_read: bool,
}

impl PicturePreview {
    fn new(ocr: OcrState, reading: PictureReading) -> Self {
        let state = match &ocr {
            OcrState::Done(Some(_)) => PictureState::Done,
            OcrState::Done(None) => PictureState::Empty,
            OcrState::Failed => PictureState::Failed,
            OcrState::Skipped => PictureState::Hidden,
            OcrState::None | OcrState::Pending if !reading.is_on => PictureState::Off,
            OcrState::None | OcrState::Pending if !reading.can_read => PictureState::Failed,
            OcrState::None | OcrState::Pending => PictureState::Reading,
        };
        let text = match ocr {
            OcrState::Done(text) => text,
            _ => None,
        };
        Self { state, text }
    }
}

fn file_names(list: &str, is_cut: bool) -> Option<String> {
    let whole_paths = if is_cut {
        list.rsplit_once('\n')?.0
    } else {
        list
    };
    let names: Vec<String> = decode_files(whole_paths)
        .iter()
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    (!names.is_empty()).then(|| names.join("\n"))
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfPreview {
    pub item: ShelfItem,
    pub created_at: u64,
    pub text: Option<String>,
    pub text_cut: bool,
    pub picture: Option<PicturePreview>,
}

impl fmt::Debug for ShelfPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShelfPreview")
            .field("item", &self.item)
            .field("created_at", &self.created_at)
            .field("text_len", &self.text.as_ref().map(String::len))
            .field("text_cut", &self.text_cut)
            .field("picture", &self.picture)
            .finish()
    }
}

impl ShelfPreview {
    pub fn new(found: ItemPreview, mask_sensitive: bool, reading: PictureReading) -> Self {
        let item = ShelfItem::from((&found.row, mask_sensitive));
        let text = match (found.row.kind, found.text) {
            _ if item.masked => None,
            (ClipboardKind::File, Some(list)) => file_names(&list, found.text_cut),
            (_, text) => text,
        };
        let has_picture = found.row.sensitive.is_none()
            && matches!(
                found.row.kind,
                ClipboardKind::Image | ClipboardKind::Screenshot
            );
        Self {
            created_at: found.created_at,
            text,
            text_cut: found.text_cut && !item.masked,
            picture: has_picture.then(|| PicturePreview::new(found.ocr, reading)),
            item,
        }
    }

    pub fn is_reading(&self) -> bool {
        self.picture
            .as_ref()
            .is_some_and(|picture| picture.state == PictureState::Reading)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteCause {
    Accessibility,
    SecureInput,
    TargetGone,
    Elevated,
    Failed,
}

impl From<CopyOnlyCause> for PasteCause {
    fn from(cause: CopyOnlyCause) -> Self {
        match cause {
            CopyOnlyCause::Accessibility => Self::Accessibility,
            CopyOnlyCause::SecureInput => Self::SecureInput,
            CopyOnlyCause::TargetGone => Self::TargetGone,
            CopyOnlyCause::Elevated => Self::Elevated,
            CopyOnlyCause::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PasteResult {
    Pasted,
    Copied { cause: PasteCause },
}

impl From<PasteOutcome> for PasteResult {
    fn from(outcome: PasteOutcome) -> Self {
        match outcome {
            PasteOutcome::Pasted => Self::Pasted,
            PasteOutcome::CopiedOnly(cause) => Self::Copied {
                cause: cause.into(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ShelfEditResult {
    Opened,
    Limit,
}

impl From<EditOutcome> for ShelfEditResult {
    fn from(outcome: EditOutcome) -> Self {
        match outcome {
            EditOutcome::Created(_) | EditOutcome::FocusedSame(_) => Self::Opened,
            EditOutcome::LimitReached => Self::Limit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShelfPage {
    pub items: Vec<ShelfItem>,
    pub total: u64,
    pub next: Option<ShelfCursor>,
}

impl From<(&ItemPage, bool)> for ShelfPage {
    fn from((page, mask_sensitive): (&ItemPage, bool)) -> Self {
        Self {
            items: page
                .rows
                .iter()
                .map(|row| ShelfItem::from((row, mask_sensitive)))
                .collect(),
            total: page.total,
            next: page
                .next
                .map(|(used_at, ItemId(id))| ShelfCursor { used_at, id }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShelfItemsView {
    #[serde(flatten)]
    pub page: ShelfPage,
    pub queue: Vec<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ShelfFrameView {
    pub position: &'static str,
    pub size: f64,
    pub min: f64,
    pub max: f64,
}

impl From<&ShelfFrame> for ShelfFrameView {
    fn from(frame: &ShelfFrame) -> Self {
        Self {
            position: frame.position.as_str(),
            size: frame.size,
            min: frame.range.min,
            max: frame.range.max,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfView {
    pub generation: u64,
    #[serde(flatten)]
    pub frame: ShelfFrameView,
    pub saving: bool,
    pub saving_any: bool,
    pub saving_images: bool,
    pub mask_sensitive: bool,
    pub page: Option<ShelfPage>,
    pub sections: Vec<ShelfSectionView>,
    pub queue: Vec<i64>,
    pub has_queue_shortcut: bool,
}

pub fn queued_ids(queue: &[ItemId]) -> Vec<i64> {
    queue.iter().map(|id| id.0).collect()
}

impl ShelfView {
    pub fn new(open: &ShelfOpen, queue: &[ItemId], has_queue_shortcut: bool) -> Self {
        Self {
            generation: open.generation,
            frame: ShelfFrameView::from(&open.frame),
            saving: open.saving,
            saving_any: open.saving_any,
            saving_images: open.saving_images,
            mask_sensitive: open.mask_sensitive,
            page: open
                .page
                .as_ref()
                .map(|page| ShelfPage::from((page, open.mask_sensitive))),
            sections: open.sections.iter().map(ShelfSectionView::from).collect(),
            queue: queued_ids(queue),
            has_queue_shortcut,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HistoryTextEvent {
    pub id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ShelfShowEvent {
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ShelfHideEvent {
    pub generation: u64,
    pub animate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterView {
    pub state: UpdaterStateName,
    pub activity: Option<UpdaterActivity>,
    pub installs_on_quit: bool,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub percent: Option<u8>,
    pub problem: Option<UpdaterProblem>,
    pub problem_version: Option<String>,
    pub last_check: Option<u64>,
}

impl UpdaterView {
    fn plain(state: UpdaterStateName) -> Self {
        Self {
            state,
            activity: None,
            installs_on_quit: false,
            version: None,
            notes: None,
            percent: None,
            problem: None,
            problem_version: None,
            last_check: None,
        }
    }

    pub fn unconfigured() -> Self {
        Self::plain(UpdaterStateName::Unconfigured)
    }

    pub fn is_ready(&self) -> bool {
        self.state == UpdaterStateName::Ready
    }

    pub fn new(state: &UpdaterState, switches: Updates, last_check: Option<u64>) -> Self {
        let installs_on_quit = switches.auto_check && switches.auto_download;
        Self {
            last_check,
            ..Self::of(state, installs_on_quit)
        }
    }

    fn of(state: &UpdaterState, installs_on_quit: bool) -> Self {
        use UpdaterStateName as Name;
        match state {
            UpdaterState::Unconfigured => Self::plain(Name::Unconfigured),
            UpdaterState::Idle => Self::plain(Name::Idle),
            UpdaterState::Checking { .. } => Self::plain(Name::Checking),
            UpdaterState::Available { offer } => Self {
                version: Some(offer.version.clone()),
                notes: offer.notes.clone(),
                ..Self::plain(Name::Available)
            },
            UpdaterState::Downloading { offer, percent, .. } => Self {
                version: Some(offer.version.clone()),
                notes: offer.notes.clone(),
                percent: *percent,
                ..Self::plain(Name::Downloading)
            },
            UpdaterState::Ready {
                version,
                activity,
                problem,
            } => Self {
                installs_on_quit,
                ..Self::waiting(version, activity.as_ref(), problem.as_ref())
            },
            UpdaterState::Installing { version, .. } => Self {
                version: Some(version.clone()),
                activity: Some(UpdaterActivity::Installing),
                ..Self::plain(Name::Ready)
            },
            UpdaterState::ManualOnly { version } => Self {
                version: Some(version.clone()),
                ..Self::plain(Name::ManualOnly)
            },
            UpdaterState::CheckFailed { reason } => Self {
                problem: Some((*reason).into()),
                ..Self::plain(Name::CheckFailed)
            },
            UpdaterState::SignatureInvalid { version } => Self {
                problem: Some(UpdaterProblem::Signature),
                problem_version: Some(version.clone()),
                ..Self::plain(Name::SignatureInvalid)
            },
            UpdaterState::InstallFailed { version } => Self {
                version: Some(version.clone()),
                ..Self::plain(Name::InstallFailed)
            },
        }
    }

    fn waiting(
        version: &str,
        activity: Option<&ReadyActivity>,
        problem: Option<&ReadyProblem>,
    ) -> Self {
        let (activity, percent) = match activity {
            None => (None, None),
            Some(ReadyActivity::Checking) => (Some(UpdaterActivity::Checking), None),
            Some(ReadyActivity::Downloading { percent, .. }) => {
                (Some(UpdaterActivity::Downloading), *percent)
            }
        };
        let (problem, problem_version) = match problem {
            None => (None, None),
            Some(ReadyProblem::Check(reason)) => (Some((*reason).into()), None),
            Some(ReadyProblem::BadSignature { version }) => {
                (Some(UpdaterProblem::Signature), Some(version.clone()))
            }
        };
        Self {
            activity,
            version: Some(version.to_owned()),
            percent,
            problem,
            problem_version,
            ..Self::plain(UpdaterStateName::Ready)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolStateView {
    pub tool: Option<String>,
    pub color: String,
    pub stroke: u64,
}

impl ToolStateView {
    pub fn parse(&self) -> Result<ToolState, CommandError> {
        let tool = match &self.tool {
            Some(name) => ToolId::from_name(name)
                .ok_or_else(CommandError::invalid_input)?
                .as_last_tool(),
            None => None,
        };
        Ok(ToolState {
            tool,
            color: HexColor::parse(&self.color).ok_or_else(CommandError::invalid_input)?,
            stroke: StrokePt::new(self.stroke).ok_or_else(CommandError::invalid_input)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardActionView {
    Save,
    Copy,
    Close,
    Edit,
    Pin,
}

impl From<CardActionView> for CardAction {
    fn from(action: CardActionView) -> Self {
        match action {
            CardActionView::Save => Self::Save,
            CardActionView::Copy => Self::Copy,
            CardActionView::Close => Self::Close,
            CardActionView::Edit => Self::Edit,
            CardActionView::Pin => Self::Pin,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinView {
    pub shot_id: u64,
    pub logical_width: f64,
    pub logical_height: f64,
    pub scale: f64,
    pub min_scale: f64,
    pub max_scale: f64,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PinZoomView {
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PinActionView {
    Copy,
    Save,
    Edit,
    Close,
}

impl From<PinActionView> for PinAction {
    fn from(action: PinActionView) -> Self {
        match action {
            PinActionView::Copy => Self::Copy,
            PinActionView::Save => Self::Save,
            PinActionView::Edit => Self::Edit,
            PinActionView::Close => Self::Close,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToastActionId {
    ChooseFolder,
    OpenAccessibility,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToastResultView {
    #[serde(rename_all = "camelCase")]
    Saved {
        file_name: String,
    },
    Cancelled,
    Opened,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionView {
    pub screen_recording: &'static str,
    pub requested_this_session: bool,
}

impl PermissionView {
    pub fn new(state: PermissionState, requested_this_session: bool, platform: Platform) -> Self {
        Self {
            screen_recording: match (state, platform) {
                (PermissionState::Granted, Platform::MacOs) => "granted",
                (PermissionState::Granted, Platform::Windows) => "notRequired",
                (PermissionState::NotGranted, _) => "notGranted",
            },
            requested_this_session,
        }
    }
}

fn abbreviated_folder(folder: &Path, home: Option<&Path>) -> (String, String) {
    let inside_home = home.and_then(|home| folder.strip_prefix(home).ok());
    let shown: PathBuf = inside_home
        .map_or_else(|| folder.to_path_buf(), |rest| Path::new("~").join(rest))
        .components()
        .collect();
    let name = shown
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut parent = shown.to_string_lossy().into_owned();
    parent.truncate(parent.len().saturating_sub(name.len()));
    (parent, name)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub settings: serde_json::Value,
    pub resolved_locale: &'static str,
    pub system_language_name: String,
    pub save_folder_parent: String,
    pub save_folder_name: String,
    pub permission: PermissionView,
    pub launch_error: Option<CommandError>,
}

impl SettingsView {
    pub fn new(
        settings: &Settings,
        home: Option<&Path>,
        platform: Platform,
        locale: Locale,
        system_locale: Option<&str>,
        permission: PermissionView,
        launch_error: Option<AutostartError>,
    ) -> Result<Self, CommandError> {
        let encoded = encode(settings)?;
        let mut json: serde_json::Value = serde_json::from_slice(&encoded)
            .map_err(|error| CommandError::internal("settings_view_failed", &error))?;
        let system = resolve(&LanguagePref::System, system_locale);
        let folder = &settings.general.save.folder;
        let (save_folder_parent, save_folder_name) = match platform {
            Platform::MacOs => abbreviated_folder(folder, home),
            Platform::Windows => {
                if let Some(full) = json.pointer_mut("/general/save/folder") {
                    *full = windows_folder::shown(folder).into();
                }
                windows_folder::abbreviated(folder, home)
            }
        };
        Ok(Self {
            settings: json,
            resolved_locale: locale.tag(),
            system_language_name: native_name(system).to_owned(),
            save_folder_parent,
            save_folder_name,
            permission,
            launch_error: launch_error.map(CommandError::from),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FormatView {
    Png,
    Jpg,
    Webp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LanguageView {
    System,
    En,
    Tr,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "op",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum SettingsPatchView {
    SetCopyToClipboard(bool),
    SetShowQuickCard(bool),
    SetPlaySound(bool),
    SetShutterEffect(bool),
    SetFormat(FormatView),
    SetFilenamePattern(String),
    SetLanguage(LanguageView),
    SetLaunchAtLogin(bool),
    SetShortcut(ShortcutPatchView),
    SetToolKey(ToolKeyPatchView),
    ResetShortcuts,
    RestoreShortcuts(Box<ShortcutsView>),
    SetDefaultColor(String),
    SetStrokeWidth(u64),
    SetFontSize(u8),
    SetArrowStyle(Named<ArrowStyle>),
    SetMosaicMode(Named<MosaicMode>),
    SetMosaicIntensity(u8),
    SetRememberLastTool(bool),
    SetCloseAfterSave(bool),
    SetSaveRetina2x(bool),
    SetAutoCheck(bool),
    SetAutoDownload(bool),
    SetClipboardEnabled(bool),
    #[serde(deserialize_with = "Option::deserialize")]
    SetRetentionDays(Option<u32>),
    SetShelfPosition(Named<ShelfPosition>),
    SetShelfHeight(u32),
    SetShelfWidth(u32),
    SetClipboardType(ClipboardTypePatchView),
    SetOcrImages(bool),
    SetCopySound(bool),
    SetMaskSensitive(bool),
    SetSkipPasswordManagers(bool),
    AddExcludedApp(AppRefView),
    RemoveExcludedApp(RemoveAppPatchView),
}

pub trait FromName: Sized {
    fn named(name: &str) -> Option<Self>;
}

macro_rules! from_name {
    ($($ty:ty),+) => {
        $(impl FromName for $ty {
            fn named(name: &str) -> Option<Self> {
                Self::from_name(name)
            }
        })+
    };
}

from_name!(
    ShortcutId,
    ToolKey,
    ArrowStyle,
    MosaicMode,
    ShelfPosition,
    ClipboardTypeKey
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShelfSettingsTab(pub SettingsTab);

impl FromName for ShelfSettingsTab {
    fn named(name: &str) -> Option<Self> {
        match SettingsTab::from_name(name)? {
            tab @ (SettingsTab::Clipboard | SettingsTab::Shortcuts) => Some(Self(tab)),
            SettingsTab::General | SettingsTab::Editor | SettingsTab::About => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named<T>(pub T);

impl<'de, T: FromName> Deserialize<'de> for Named<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        T::named(&name)
            .map(Self)
            .ok_or_else(|| D::Error::custom("unknown name"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShortcutPatchView {
    id: Named<ShortcutId>,
    #[serde(deserialize_with = "Option::deserialize")]
    accelerator: Option<String>,
    accept_reserved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolKeyPatchView {
    tool: Named<ToolKey>,
    key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipboardTypePatchView {
    kind: Named<ClipboardTypeKey>,
    on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveAppPatchView {
    id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ShortcutPairView {
    #[serde(deserialize_with = "Option::deserialize")]
    mac: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    win: Option<String>,
}

impl From<ShortcutPairView> for ShortcutPair {
    fn from(pair: ShortcutPairView) -> Self {
        Self {
            mac: pair.mac,
            win: pair.win,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ToolKeysView {
    arrow: char,
    rect: char,
    ellipse: char,
    line: char,
    pen: char,
    text: char,
    mosaic: char,
    highlight: char,
    step: char,
    crop: char,
    select: char,
    image: char,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutsView {
    capture_area: ShortcutPairView,
    capture_full: ShortcutPairView,
    recapture_last: ShortcutPairView,
    capture_text: ShortcutPairView,
    clipboard_history: ShortcutPairView,
    open_recent: ShortcutPairView,
    paste_next_queued: ShortcutPairView,
    tools: ToolKeysView,
}

impl From<ShortcutsView> for Shortcuts {
    fn from(view: ShortcutsView) -> Self {
        let keys = view.tools;
        Self {
            capture_area: view.capture_area.into(),
            capture_full: view.capture_full.into(),
            recapture_last: view.recapture_last.into(),
            capture_text: view.capture_text.into(),
            clipboard_history: view.clipboard_history.into(),
            open_recent: view.open_recent.into(),
            paste_next_queued: view.paste_next_queued.into(),
            tools: ToolKeys {
                arrow: keys.arrow,
                rect: keys.rect,
                ellipse: keys.ellipse,
                line: keys.line,
                pen: keys.pen,
                text: keys.text,
                mosaic: keys.mosaic,
                highlight: keys.highlight,
                step: keys.step,
                crop: keys.crop,
                select: keys.select,
                image: keys.image,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortcutPressedEvent {
    pub id: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShowTabEvent {
    pub tab: &'static str,
}

impl SettingsPatchView {
    pub fn into_patch(self) -> Result<SettingsPatch, CommandError> {
        Ok(match self {
            Self::SetCopyToClipboard(on) => SettingsPatch::SetCopyToClipboard(on),
            Self::SetShowQuickCard(on) => SettingsPatch::SetShowQuickCard(on),
            Self::SetPlaySound(on) => SettingsPatch::SetPlaySound(on),
            Self::SetShutterEffect(on) => SettingsPatch::SetShutterEffect(on),
            Self::SetFormat(format) => SettingsPatch::SetFormat(match format {
                FormatView::Png => ImageFormat::Png,
                FormatView::Jpg => ImageFormat::Jpg,
                FormatView::Webp => ImageFormat::Webp,
            }),
            Self::SetFilenamePattern(pattern) => {
                if validate_pattern(&pattern).is_err() {
                    return Err(CommandError::new(ErrorCode::SettingsInvalid));
                }
                SettingsPatch::SetFilenamePattern(pattern)
            }
            Self::SetLanguage(language) => SettingsPatch::SetLanguage(match language {
                LanguageView::System => LanguagePref::System,
                LanguageView::En => LanguagePref::Tag("en".to_owned()),
                LanguageView::Tr => LanguagePref::Tag("tr".to_owned()),
            }),
            Self::SetLaunchAtLogin(on) => SettingsPatch::SetLaunchAtLogin(on),
            Self::SetShortcut(change) => SettingsPatch::SetShortcut {
                id: change.id.0,
                accelerator: change.accelerator,
                accept_reserved: change.accept_reserved,
            },
            Self::SetToolKey(change) => SettingsPatch::SetToolKey {
                tool: change.tool.0,
                key: change.key,
            },
            Self::ResetShortcuts => SettingsPatch::ResetShortcuts,
            Self::RestoreShortcuts(all) => {
                SettingsPatch::RestoreShortcuts(Box::new(Shortcuts::from(*all)))
            }
            Self::SetDefaultColor(color) => SettingsPatch::SetDefaultColor(color),
            Self::SetStrokeWidth(pt) => SettingsPatch::SetStrokeWidth(
                StrokePt::new(pt).ok_or_else(CommandError::invalid_input)?,
            ),
            Self::SetFontSize(size) => SettingsPatch::SetFontSize(size),
            Self::SetArrowStyle(style) => SettingsPatch::SetArrowStyle(style.0),
            Self::SetMosaicMode(mode) => SettingsPatch::SetMosaicMode(mode.0),
            Self::SetMosaicIntensity(level) => SettingsPatch::SetMosaicIntensity(level),
            Self::SetRememberLastTool(on) => SettingsPatch::SetRememberLastTool(on),
            Self::SetCloseAfterSave(on) => SettingsPatch::SetCloseAfterSave(on),
            Self::SetSaveRetina2x(on) => SettingsPatch::SetSaveRetina2x(on),
            Self::SetAutoCheck(on) => SettingsPatch::SetAutoCheck(on),
            Self::SetAutoDownload(on) => SettingsPatch::SetAutoDownload(on),
            Self::SetClipboardEnabled(on) => SettingsPatch::SetClipboardEnabled(on),
            Self::SetRetentionDays(days) => SettingsPatch::SetRetentionDays(days),
            Self::SetShelfPosition(position) => SettingsPatch::SetShelfPosition(position.0),
            Self::SetShelfHeight(height) => SettingsPatch::SetShelfHeight(height),
            Self::SetShelfWidth(width) => SettingsPatch::SetShelfWidth(width),
            Self::SetClipboardType(change) => SettingsPatch::SetClipboardType {
                kind: change.kind.0,
                on: change.on,
            },
            Self::SetOcrImages(on) => SettingsPatch::SetOcrImages(on),
            Self::SetCopySound(on) => SettingsPatch::SetCopySound(on),
            Self::SetMaskSensitive(on) => SettingsPatch::SetMaskSensitive(on),
            Self::SetSkipPasswordManagers(on) => SettingsPatch::SetSkipPasswordManagers(on),
            Self::AddExcludedApp(AppRefView { id, name }) => {
                SettingsPatch::AddExcludedApp { id, name }
            }
            Self::RemoveExcludedApp(app) => SettingsPatch::RemoveExcludedApp { id: app.id },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoView {
    pub version: String,
    pub platform: &'static str,
    pub locale: &'static str,
    pub window_label: String,
    pub license: Option<String>,
    pub links: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorView {
    pub editor_id: u32,
    pub shot_id: u64,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub title: String,
    pub tools: ToolDefaultsView,
    pub platform: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EditorExportView {
    Copied,
    #[serde(rename_all = "camelCase")]
    Saved {
        file_name: String,
        clean: bool,
        close: bool,
    },
}

impl From<EditorSaved> for EditorExportView {
    fn from(saved: EditorSaved) -> Self {
        Self::Saved {
            file_name: saved.file_name,
            clean: saved.clean,
            close: saved.close,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditorExportActionView {
    Copy,
    Save,
    SaveAs,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditorExportMetaView {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub revision: u64,
    pub action: EditorExportActionView,
    pub then_close: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorSaveRequestedEvent {
    pub then_close: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorSavedEvent {
    pub revision: u64,
    pub file_name: String,
    pub clean: bool,
    pub close: bool,
}

impl From<&EditorSaved> for EditorSavedEvent {
    fn from(saved: &EditorSaved) -> Self {
        Self {
            revision: saved.revision,
            file_name: saved.file_name.clone(),
            clean: saved.clean,
            close: saved.close,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrontendContext {
    Overlay,
    QuickCard,
    Settings,
    Onboarding,
    Editor,
    Pin,
    Shelf,
}

#[cfg(test)]
mod tests {
    use glintshot_core::capture::controller::ToastKey;
    use glintshot_core::capture::mock::monitor;
    use glintshot_core::geometry::PhysRect;
    use glintshot_core::settings::HexColor;
    use glintshot_core::shots::ShotId;
    use glintshot_core::store::Counts;
    use glintshot_core::ui_port::ToastId;
    use serde_json::json;

    use super::*;

    #[test]
    fn quick_card_view_serialises_to_the_ts_wire_shape() {
        let saved = QuickCardView {
            shot_id: ShotId(7),
            width: 1120,
            height: 680,
            status: CardStatus::Saved {
                file_name: "a.png".to_owned(),
            },
        };
        assert_eq!(
            serde_json::to_value(&saved).unwrap(),
            json!({"shotId": 7, "width": 1120, "height": 680, "status": {"kind": "saved", "fileName": "a.png"}})
        );
        let plain = QuickCardView {
            status: CardStatus::Plain,
            ..saved
        };
        assert_eq!(
            serde_json::to_value(&plain).unwrap()["status"],
            json!({"kind": "plain"})
        );
    }

    #[test]
    fn the_offered_panel_sizes_end_where_the_settings_do() {
        let wide = monitor(1, 0.0, 5120.0, 1440.0, 1.0);
        let state = HistoryState {
            counts: Counts {
                total: 0,
                pinned: 0,
                kept: 0,
                old_copy: false,
            },
            read_denied: false,
        };
        let overview = ClipboardOverview::new(&state, Some(&wide));
        assert_eq!(
            [overview.horizontal, overview.vertical].map(|range| (range.min, range.max)),
            [(220.0, 864.0), (300.0, 2000.0)]
        );
    }

    #[test]
    fn toast_view_carries_i18n_key_and_action() {
        let spec = ToastSpec {
            id: ToastId(9),
            key: ToastKey::SaveFailed,
            params: BTreeMap::from([("folder", "Glintshot".to_owned())]),
            action: Some(ToastAction::ChooseFolder { shot: ShotId(1) }),
        };
        assert_eq!(
            serde_json::to_value(ToastView::from(&spec)).unwrap(),
            json!({
                "id": 9,
                "key": "toast.saveFailed",
                "params": {"folder": "Glintshot"},
                "action": {"id": "chooseFolder", "labelKey": "toast.action.chooseFolder"}
            })
        );
        assert_eq!(
            serde_json::to_value(ToastHideEvent { id: 9 }).unwrap(),
            json!({"id": 9})
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_save_folder_is_abbreviated_only_inside_the_home_directory() {
        let home = Some(Path::new("/Users/me"));
        let cases = [
            (
                "/Users/me/Documents/Work/Shots",
                home,
                "~/Documents/Work/",
                "Shots",
            ),
            ("/Users/me/Shots/", home, "~/", "Shots"),
            ("/Users/me", home, "", "~"),
            ("/Users/meryem/Shots", home, "/Users/meryem/", "Shots"),
            ("/Volumes/Disk/Shots", home, "/Volumes/Disk/", "Shots"),
            ("/Users/me/Shots", None, "/Users/me/", "Shots"),
            ("/", home, "/", ""),
        ];
        for (folder, home, parent, name) in cases {
            assert_eq!(
                abbreviated_folder(Path::new(folder), home),
                (parent.to_owned(), name.to_owned()),
                "{folder}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_save_folder_name_outside_utf8_keeps_its_parent_complete() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let folder = Path::new(OsStr::from_bytes(b"/Users/me/Work/Caf\xe9"));
        assert_eq!(
            abbreviated_folder(folder, Some(Path::new("/Users/me"))),
            ("~/Work/".to_owned(), "Caf\u{fffd}".to_owned())
        );
    }

    #[test]
    fn tool_defaults_use_last_tool_only_when_remembered() {
        let mut settings = Settings::defaults(Platform::MacOs, Path::new("/p"));
        let last = ToolState {
            tool: Some(ToolId::Arrow),
            color: HexColor::parse("#112233").unwrap(),
            stroke: StrokePt::new(60).unwrap(),
        };
        settings.editor.remember_last_tool = true;
        let remembered =
            serde_json::to_value(ToolDefaultsView::new(&settings, Some(&last))).unwrap();
        assert_eq!(remembered["tool"], json!("arrow"));
        assert_eq!(remembered["color"], json!("#112233"));
        assert_eq!(remembered["stroke"], json!(60));
        assert_eq!(remembered["toolKeys"].as_object().unwrap().len(), 12);
        assert!(remembered["toolKeys"]["highlighter"].is_string());
        for (tool, key) in [("select", "V"), ("image", "I"), ("crop", "C")] {
            assert_eq!(remembered["toolKeys"][tool], json!(key));
        }

        settings.editor.remember_last_tool = false;
        let fresh = serde_json::to_value(ToolDefaultsView::new(&settings, Some(&last))).unwrap();
        assert_eq!(fresh["tool"], json!(null));
        assert_eq!(
            fresh["color"],
            json!(settings.editor.default_color.as_str())
        );
    }

    #[test]
    fn tool_defaults_take_the_arrow_style_and_the_mosaic_mode_from_the_settings() {
        let mut settings = Settings::defaults(Platform::MacOs, Path::new("/p"));
        let last = ToolState {
            tool: Some(ToolId::Arrow),
            color: HexColor::default(),
            stroke: StrokePt::new(60).unwrap(),
        };
        let mut read = |style: ArrowStyle, mode: MosaicMode| {
            settings.editor.arrow_style = style;
            settings.editor.mosaic_mode = mode;
            let view = ToolDefaultsView::new(&settings, Some(&last));
            let json = serde_json::to_value(view).unwrap();
            (json["arrowStyle"].clone(), json["mosaicMode"].clone())
        };
        assert_eq!(
            read(ArrowStyle::Curved, MosaicMode::Pixelate),
            (json!("curved"), json!("pixelate"))
        );
        assert_eq!(
            read(ArrowStyle::Double, MosaicMode::Solid),
            (json!("double"), json!("solid"))
        );
    }

    #[test]
    fn a_tool_state_keeps_select_and_drops_image_and_crop() {
        let parsed = |tool: &str| {
            let view = ToolStateView {
                tool: Some(tool.to_owned()),
                color: "#112233".to_owned(),
                stroke: 60,
            };
            view.parse().unwrap()
        };
        assert_eq!(parsed("select").tool, Some(ToolId::Select));
        for tool in ["image", "crop"] {
            let state = parsed(tool);
            assert_eq!(state.tool, None, "{tool}");
            assert_eq!(state.color.as_str(), "#112233");
        }
    }

    #[test]
    fn each_overlay_gets_the_windows_of_its_own_monitor_front_to_back() {
        let target = |id, monitor, x| WindowTarget {
            id,
            monitor: MonitorId(monitor),
            rect: PhysRect {
                x,
                y: 20,
                width: 300,
                height: 200,
            },
        };
        let windows = [target(9, 1, 5), target(3, 2, 0), target(7, 1, 40)];
        let view = |id, x| json!({"id": id, "x": x, "y": 20, "width": 300, "height": 200});
        for (monitor, expected) in [
            (1, json!([view(9, 5), view(7, 40)])),
            (2, json!([view(3, 0)])),
            (3, json!([])),
        ] {
            let sent = windows_on(MonitorId(monitor), &windows);
            assert_eq!(serde_json::to_value(sent).unwrap(), expected, "{monitor}");
        }
    }

    const SENTINEL: &str = "SENTINEL-7f3a";

    fn row(kind: ClipboardKind, sensitive: Option<SensitiveKind>, preview: &str) -> ItemRow {
        ItemRow {
            id: ItemId(5),
            kind,
            sensitive,
            tail: sensitive.map(|_| "1111".to_owned()),
            preview: Some(preview.to_owned()),
            title: None,
            app: Some("Notes".to_owned()),
            used_at: 9,
            pinned: false,
            truncated: false,
            reduced: false,
            width: None,
            height: None,
            chars: u32::try_from(preview.chars().count()).ok(),
            bytes: preview.len() as u64,
            file_count: None,
            plain: true,
            section: None,
        }
    }

    fn page_of(row: ItemRow) -> ItemPage {
        ItemPage {
            rows: vec![row],
            total: 1,
            next: None,
        }
    }

    #[test]
    fn a_masked_row_sends_its_tail_and_none_of_its_text() {
        let secret = ItemRow {
            title: Some(format!("title {SENTINEL}")),
            ..row(ClipboardKind::Link, Some(SensitiveKind::Card), SENTINEL)
        };
        let page = page_of(secret);

        let masked = serde_json::to_value(ShelfPage::from((&page, true))).unwrap();
        assert!(!masked.to_string().contains(SENTINEL), "{masked}");
        let item = &masked["items"][0];
        assert_eq!(item["masked"], json!(true));
        assert_eq!(item["tail"], json!("1111"));
        assert_eq!(item["preview"], json!(null));
        assert_eq!(item["title"], json!(null));
        assert_eq!(
            (&item["chars"], &item["bytes"]),
            (&json!(null), &json!(null))
        );

        let open = serde_json::to_value(ShelfPage::from((&page, false))).unwrap();
        let item = &open["items"][0];
        assert_eq!(item["masked"], json!(false));
        assert_eq!(item["tail"], json!(null));
        assert_eq!(item["preview"], json!(SENTINEL));
        assert_eq!(item["sensitive"], json!("card"));
        assert_eq!((&item["chars"], &item["bytes"]), (&json!(13), &json!(13)));
    }

    #[test]
    fn debug_output_of_a_shelf_page_holds_no_text() {
        let text = ItemRow {
            title: Some(SENTINEL.to_owned()),
            app: Some(SENTINEL.to_owned()),
            ..row(ClipboardKind::Text, None, SENTINEL)
        };
        let shown = format!("{:?}", ShelfPage::from((&page_of(text), true)));
        assert!(!shown.contains(SENTINEL), "{shown}");
    }

    #[test]
    fn a_file_row_shows_the_name_of_its_first_file_and_no_folder() {
        let cut: String = format!("/{SENTINEL}/{}/a.txt", "x".repeat(1_000))
            .chars()
            .take(1_000)
            .collect();
        let first_kept = format!("/{SENTINEL}/a.txt\n/{SENTINEL}/b");
        for (list, chars, preview) in [
            (format!("/{SENTINEL}/a b.txt"), None, json!("a b.txt")),
            (
                format!("/{SENTINEL}/one.txt\n/{SENTINEL}/two.txt"),
                None,
                json!("one.txt"),
            ),
            (first_kept, Some(5_000), json!("a.txt")),
            (cut, Some(1_020), json!(null)),
        ] {
            let mut files = row(ClipboardKind::File, None, &list);
            files.chars = chars.or(files.chars);
            let sent = serde_json::to_value(ShelfPage::from((&page_of(files), true))).unwrap();
            assert!(!sent.to_string().contains(SENTINEL), "{sent}");
            assert_eq!(sent["items"][0]["preview"], preview);
        }
    }

    #[test]
    fn capture_end_reason_names_match_ts() {
        let names: Vec<&str> = [
            CloseReason::Cancelled,
            CloseReason::DisplayChanged,
            CloseReason::Failed,
            CloseReason::PaintTimeout,
            CloseReason::ReadTimeout,
        ]
        .iter()
        .map(close_reason_name)
        .collect();
        assert_eq!(
            names,
            [
                "cancelled",
                "displayChanged",
                "failed",
                "paintTimeout",
                "read-timeout"
            ]
        );
        assert_eq!(
            serde_json::to_value(CaptureEndEvent {
                capture_id: 4,
                reason: "finished"
            })
            .unwrap(),
            json!({"captureId": 4, "reason": "finished"})
        );
    }

    fn found(row: ItemRow, text: Option<&str>, ocr: OcrState) -> ItemPreview {
        ItemPreview {
            row,
            created_at: 1,
            text: text.map(str::to_owned),
            text_cut: false,
            ocr,
            scale: None,
        }
    }

    const READS: PictureReading = PictureReading {
        is_on: true,
        can_read: true,
    };

    #[test]
    fn the_state_of_the_text_in_a_picture_follows_the_row_the_switch_and_the_reader() {
        use PictureState::{Done, Empty, Failed, Hidden, Off, Reading};
        let off = PictureReading {
            is_on: false,
            can_read: false,
        };
        let without_reader = PictureReading {
            can_read: false,
            ..READS
        };
        let words = || OcrState::Done(Some("lantern".to_owned()));
        for (ocr, reading, state, text) in [
            (words(), off, Done, Some("lantern")),
            (OcrState::Done(None), off, Empty, None),
            (OcrState::Failed, off, Failed, None),
            (OcrState::Skipped, off, Hidden, None),
            (OcrState::Pending, off, Off, None),
            (OcrState::Pending, without_reader, Failed, None),
            (OcrState::Pending, READS, Reading, None),
            (OcrState::None, READS, Reading, None),
        ] {
            let shot = found(row(ClipboardKind::Screenshot, None, ""), None, ocr.clone());
            let picture = ShelfPreview::new(shot, true, reading).picture;
            let expected = PicturePreview {
                state,
                text: text.map(str::to_owned),
            };
            assert_eq!(picture, Some(expected), "{ocr:?} {reading:?}");
        }
        let note = found(
            row(ClipboardKind::Text, None, ""),
            Some("a"),
            OcrState::None,
        );
        assert_eq!(ShelfPreview::new(note, true, READS).picture, None);
    }

    #[test]
    fn a_list_of_files_is_previewed_by_its_names_and_never_by_a_folder() {
        let names = |list: &str, text_cut: bool| {
            let files = ItemPreview {
                text_cut,
                ..found(
                    row(ClipboardKind::File, None, ""),
                    Some(list),
                    OcrState::None,
                )
            };
            let preview = ShelfPreview::new(files, true, READS);
            (preview.text, preview.text_cut)
        };
        let both = Some("a.txt\nb c.pdf".to_owned());
        let list = "/Users/me/Secret/a.txt\n/Users/me/b c.pdf";
        assert_eq!(names(list, false), (both.clone(), false));
        let cut = format!("{list}\n/Users/me/Secr");
        assert_eq!(names(&cut, true), (both, true));
        assert_eq!(names("/Users/me/Secr", true), (None, true));
    }
}
