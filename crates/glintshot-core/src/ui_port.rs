use std::collections::BTreeMap;

use crate::capture::CaptureId;
use crate::capture::controller::{CaptureIntent, CloseReason, ToastKey};
use crate::capture::frame_cache::FrameMeta;
use crate::capture::window_list::WindowTarget;
use crate::editor::EditorEntry;
use crate::geometry::{
    LogicalRect, MonitorId, MonitorInfo, MonitorLayout, SizeRange, TopologyDiff,
};
use crate::pin::{PinEntry, PinId};
use crate::quick_card::QuickCardView;
use crate::settings::ShelfPosition;
use crate::shots::{EditorId, Shot, ShotId};
use crate::store::{ItemPage, UserSection};

#[cfg(any(test, feature = "mock"))]
pub mod mock;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UiError {
    #[error("window {label} is missing")]
    WindowMissing { label: String },
    #[error("{operation} failed")]
    Tauri { operation: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ToastId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastAction {
    ChooseFolder { shot: ShotId },
    OpenAccessibility,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastSpec {
    pub id: ToastId,
    pub key: ToastKey,
    pub params: BTreeMap<&'static str, String>,
    pub action: Option<ToastAction>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShelfFrame {
    pub position: ShelfPosition,
    pub size: f64,
    pub range: SizeRange,
    pub rect: LogicalRect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShelfOpen {
    pub generation: u64,
    pub frame: ShelfFrame,
    pub saving: bool,
    pub saving_any: bool,
    pub saving_images: bool,
    pub mask_sensitive: bool,
    pub page: Option<ItemPage>,
    pub sections: Vec<UserSection>,
}

pub trait UiPort: Send + Sync {
    fn quick_card_visible(&self) -> bool;
    fn hide_quick_card(&self) -> Result<(), UiError>;
    fn prepare_cursor_overlay(&self, monitor: &MonitorInfo) -> Result<(), UiError>;
    fn present_overlays(
        &self,
        capture: CaptureId,
        intent: CaptureIntent,
        frames: &[FrameMeta],
        windows: &[WindowTarget],
        layout: &MonitorLayout,
    ) -> Result<(), UiError>;
    fn reveal_overlay(&self, monitor: MonitorId, focus: bool) -> Result<(), UiError>;
    fn overlays_reading(&self, capture: CaptureId) -> Result<(), UiError>;
    fn close_overlays(&self, capture: CaptureId, reason: &CloseReason) -> Result<(), UiError>;
    fn rebuild_overlays(&self, layout: &MonitorLayout, diff: &TopologyDiff) -> Result<(), UiError>;
    fn cursor_monitor(&self, layout: &MonitorLayout) -> Option<MonitorId>;
    fn open_onboarding(&self) -> Result<(), UiError>;
    fn show_quick_card(&self, view: &QuickCardView, monitor: &MonitorInfo) -> Result<(), UiError>;
    fn hide_quick_card_view(&self) -> Result<(), UiError>;
    fn toast(&self, spec: &ToastSpec, monitor: Option<&MonitorInfo>) -> Result<(), UiError>;
    fn close_toast(&self, id: ToastId) -> Result<(), UiError>;
    fn refresh_tray(&self) -> Result<(), UiError>;
    fn open_editor(&self, entry: &EditorEntry, shot: &Shot) -> Result<(), UiError>;
    fn focus_editor(&self, id: EditorId) -> Result<(), UiError>;
    fn close_editor(&self, id: EditorId) -> Result<(), UiError>;
    fn open_pin(&self, entry: &PinEntry) -> Result<(), UiError>;
    fn close_pin(&self, id: PinId) -> Result<(), UiError>;
    fn show_shelf(&self, open: &ShelfOpen, monitor: &MonitorInfo) -> Result<(), UiError>;
    fn reveal_shelf(&self) -> Result<(), UiError>;
    fn frame_shelf(&self, frame: &ShelfFrame, monitor: &MonitorInfo) -> Result<(), UiError>;
    fn hide_shelf(&self, generation: u64, animate: bool) -> Result<(), UiError>;
}

pub fn close_toast_window(ui: &dyn UiPort, id: ToastId) {
    if let Err(error) = ui.close_toast(id) {
        tracing::warn!(code = "close_toast_failed", toast = id.0, error = %error);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduledEvent {
    PaintTimeout { capture: CaptureId },
    StageTimeout { capture: CaptureId },
    ReadTimeout { capture: CaptureId },
    CardTick { shot: ShotId, generation: u64 },
    ToastExpire { id: ToastId },
    DragCleanup { token: u64 },
    Updater { generation: u64 },
    HistoryCleanup,
    ShelfReveal { generation: u64 },
    ShelfHide { generation: u64 },
}

pub trait Scheduler: Send + Sync {
    fn schedule(&self, after_ms: u64, ev: ScheduledEvent);
}
