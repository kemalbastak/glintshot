use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::app_state::{AppStateStore, LastArea, SavedFile};
use crate::capture::controller::{FinishAction, ToastKey};
use crate::capture::direct::{DirectCapture, DirectError, DirectSink};
use crate::capture::export::{FinishMeta, FinishSource};
use crate::capture::layout_cell::LayoutCell;
use crate::clipboard::{
    ClipboardBackend, ClipboardError, ClipboardFormat, ClipboardWrite, PrivacyMarkers,
};
use crate::clock::{Clock, LocalDateTime, local_or_epoch};
use crate::drag_out::{CardTimer, DragOut};
use crate::editor::{EditorEntry, EditorExportMeta, EditorRegistry, OpenDecision};
use crate::filename::FilenameContext;
use crate::fs_port::FsPort;
use crate::geometry::{
    LogicalRect, MonitorId, MonitorInfo, PhysRect, PhysSize, clamp_rect, logical_side,
    to_logical_rect,
};
use crate::history::{ItemId, ShotHistory};
use crate::image_ops::{
    ImageOpsError, PngSpeed, crop, decode_png, encode_png, encode_tiff, resize, validate_rgba,
};
use crate::pin::{PinId, PinRegistry, place_pin};
use crate::quick_card::{AUTO_DISMISS_MS, DismissTimer, PauseReason};
use crate::recents::{RecentsError, RecentsStore};
use crate::save::{SaveError, SaveOutcome, SaveRequest, SaveTarget, planned_file_name, save_to};
use crate::settings::{Settings, SettingsStore};
use crate::shots::{EditorId, Shot, ShotHolder, ShotId, ShotInit, ShotSource, ShotStore, UNSCALED};
use crate::shutter::{ShutterPlan, shutter_plan};
use crate::spans::{SPAN_CLIPBOARD_WRITE, record_export};
use crate::system::{AppIdentity, AppInfoProvider, ShutterEffect, SoundPlayer};
use crate::toasts::{ACTION_TOAST_TTL_MS, ToastPresenter, ToastRegistry};
use crate::ui_port::{
    ScheduledEvent, Scheduler, ToastAction, ToastId, UiError, UiPort, close_toast_window,
};

pub use crate::quick_card::{CardStatus, QuickCardView};
pub use crate::settings::AfterCapture;

#[cfg(any(test, feature = "mock"))]
pub mod mock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostStep {
    CopyToClipboard,
    SaveToDisk,
    ShowQuickCard,
    RecordRecent,
    RefreshTray,
    RecordHistory,
    OpenPin,
}

pub fn plan(action: FinishAction, after: &AfterCapture) -> Vec<PostStep> {
    let optional = |on: bool, step: PostStep| on.then_some(step);
    let mut steps: Vec<PostStep> = match action {
        FinishAction::Done => [
            optional(after.copy_to_clipboard, PostStep::CopyToClipboard),
            optional(after.show_quick_card, PostStep::ShowQuickCard),
        ]
        .into_iter()
        .flatten()
        .collect(),
        FinishAction::Copy => vec![PostStep::CopyToClipboard],
        FinishAction::Save => [
            Some(PostStep::SaveToDisk),
            optional(after.show_quick_card, PostStep::ShowQuickCard),
        ]
        .into_iter()
        .flatten()
        .collect(),
        FinishAction::Pin => vec![PostStep::OpenPin],
        FinishAction::Ocr => return Vec::new(),
    };
    steps.extend([
        PostStep::RecordRecent,
        PostStep::RefreshTray,
        PostStep::RecordHistory,
    ]);
    steps
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    Save,
    Copy,
    Close,
    Edit,
    Pin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOutcome {
    Created(EditorId),
    FocusedSame(EditorId),
    LimitReached,
}

pub struct HistoryPicture {
    pub id: ItemId,
    pub png: Vec<u8>,
    pub created_unix_ms: u64,
    pub source_app: Option<AppIdentity>,
    pub scale: f64,
}

impl fmt::Debug for HistoryPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryPicture")
            .field("id", &self.id)
            .field("png_len", &self.png.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorSaved {
    pub editor: EditorId,
    pub revision: u64,
    pub file_name: String,
    pub clean: bool,
    pub close: bool,
}

pub trait SavedSink: Send + Sync {
    fn shot_saved(&self, saved: &EditorSaved);
}

#[derive(Debug, Default)]
pub struct PostCaptureReport {
    pub copied: bool,
    pub saved: Option<SaveOutcome>,
    pub card_shown: bool,
    pub errors: Vec<PostCaptureError>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PostCaptureError {
    #[error("clipboard write failed: {0}")]
    Clipboard(ClipboardError),
    #[error("save failed: {0}")]
    Save(SaveError),
    #[error("recents update failed: {0}")]
    Recents(RecentsError),
    #[error("ui call failed: {0}")]
    Ui(UiError),
    #[error("capture {id} is unknown")]
    UnknownShot { id: u64 },
    #[error("image processing failed: {0}")]
    Encode(ImageOpsError),
    #[error("no editor is free")]
    EditorLimit,
    #[error("no pin is free")]
    PinLimit,
    #[error("pin {id} is unknown")]
    UnknownPin { id: u32 },
}

#[derive(Clone)]
pub struct PostCaptureDeps {
    pub editors: Arc<EditorRegistry>,
    pub pins: Arc<PinRegistry>,
    pub drag: Arc<DragOut>,
    pub saved: Arc<dyn SavedSink>,
    pub clipboard: Arc<dyn ClipboardBackend>,
    pub sound: Arc<dyn SoundPlayer>,
    pub shutter: Arc<dyn ShutterEffect>,
    pub ui: Arc<dyn UiPort>,
    pub fs: Arc<dyn FsPort>,
    pub clock: Arc<dyn Clock>,
    pub scheduler: Arc<dyn Scheduler>,
    pub app_info: Arc<dyn AppInfoProvider>,
    pub toasts: Arc<ToastRegistry>,
    pub shots: Arc<ShotStore>,
    pub recents: Arc<RecentsStore>,
    pub state: Arc<AppStateStore>,
    pub settings: Arc<SettingsStore>,
    pub history: Arc<dyn ShotHistory>,
    pub layout: LayoutCell,
    pub default_folder: PathBuf,
}

pub struct PostCaptureService {
    deps: PostCaptureDeps,
    presenter: ToastPresenter,
    card: Mutex<Option<(ShotId, DismissTimer)>>,
    fallback_notified: Mutex<BTreeSet<PathBuf>>,
    last_shot_id: Mutex<u64>,
    item_edit: Mutex<()>,
}

struct PipelineHold<'a> {
    shots: &'a ShotStore,
    shot: ShotId,
}

impl Drop for PipelineHold<'_> {
    fn drop(&mut self) {
        self.shots.release(self.shot, ShotHolder::Pipeline);
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PostCaptureService {
    pub fn new(deps: PostCaptureDeps) -> Self {
        let presenter = ToastPresenter::new(
            Arc::clone(&deps.ui),
            Arc::clone(&deps.toasts),
            deps.layout.clone(),
        );
        Self {
            deps,
            presenter,
            card: Mutex::new(None),
            fallback_notified: Mutex::new(BTreeSet::new()),
            last_shot_id: Mutex::new(0),
            item_edit: Mutex::new(()),
        }
    }

    pub fn build_shot(
        &self,
        meta: &FinishMeta,
        rgba: Vec<u8>,
        source_app: Option<AppIdentity>,
    ) -> Result<Arc<Shot>, ImageOpsError> {
        let png = encode_png(&rgba, meta.width, meta.height, PngSpeed::Fast)?;
        let layout = self.deps.layout.get();
        let shot = Shot::new(ShotInit {
            id: self.next_shot_id(),
            width: meta.width,
            height: meta.height,
            monitor: Some(meta.monitor),
            created_unix_ms: self.deps.clock.unix_ms(),
            source_app,
            source: match meta.source {
                FinishSource::Area => ShotSource::Area,
                FinishSource::Window => ShotSource::Window,
            },
            scale: self.export_scale(meta.monitor),
            place: layout.get(meta.monitor).map(|m| on_desktop(m, meta.rect)),
            rgba,
            png,
        });
        Ok(self.store(shot, ShotHolder::Pipeline))
    }

    fn build_direct_shot(&self, direct: DirectCapture) -> Result<Arc<Shot>, ImageOpsError> {
        let monitor_scale = direct.monitor.scale.get();
        let place = on_desktop(&direct.monitor, direct.rect);
        let scale = export_density(monitor_scale, self.saves_full_resolution());
        let (pixels, size) = crop_frame(direct.rgba, direct.frame_size, direct.rect)?;
        let (rgba, size) = if scale < monitor_scale {
            let target = PhysSize {
                width: logical_side(size.width, direct.monitor.scale),
                height: logical_side(size.height, direct.monitor.scale),
            };
            (resize(pixels, size.width, size.height, target)?, target)
        } else {
            (pixels, size)
        };
        let png = encode_png(&rgba, size.width, size.height, PngSpeed::Fast)?;
        let shot = Shot::new(ShotInit {
            id: self.next_shot_id(),
            width: size.width,
            height: size.height,
            monitor: Some(direct.monitor.id),
            created_unix_ms: self.deps.clock.unix_ms(),
            source_app: direct.source_app,
            source: direct.source,
            scale,
            place: Some(place),
            rgba,
            png,
        });
        Ok(self.store(shot, ShotHolder::Pipeline))
    }

    fn saves_full_resolution(&self) -> bool {
        self.deps.settings.get().editor.save_retina_2x
    }

    fn export_scale(&self, monitor: MonitorId) -> f64 {
        self.deps.layout.get().get(monitor).map_or(UNSCALED, |m| {
            export_density(m.scale.get(), self.saves_full_resolution())
        })
    }

    pub fn shutter(&self, action: FinishAction, area: LogicalRect, monitor: &MonitorInfo) {
        let reduced = self.deps.shutter.reduces_motion();
        let plan = self.shutter_plan(action, reduced);
        if plan.flash {
            self.deps.shutter.flash(area, monitor);
        }
        self.play_planned(plan);
    }

    pub fn shutter_sound_only(&self, action: FinishAction) {
        self.play_planned(self.shutter_plan(action, true));
    }

    fn shutter_plan(&self, action: FinishAction, reduced: bool) -> ShutterPlan {
        let settings = self.deps.settings.get();
        shutter_plan(action, &settings.general.after_capture, reduced)
    }

    fn play_planned(&self, plan: ShutterPlan) {
        if plan.sound
            && let Err(error) = self.deps.sound.play_shutter()
        {
            tracing::warn!(code = "sound_failed", error = %error);
        }
    }

    pub fn run(
        &self,
        shot: &Arc<Shot>,
        action: FinishAction,
        export_ms: Option<u32>,
    ) -> PostCaptureReport {
        let _pipeline = self.pipeline_hold(shot);
        if let Some(ms) = export_ms {
            record_export(ms);
        }
        let settings = self.deps.settings.get();
        let mut report = PostCaptureReport::default();
        for step in plan(action, &settings.general.after_capture) {
            let outcome = match step {
                PostStep::CopyToClipboard => self.copy(shot).map(|()| report.copied = true),
                PostStep::SaveToDisk => self
                    .save(shot, &settings)
                    .map(|outcome| report.saved = Some(outcome)),
                PostStep::ShowQuickCard => {
                    let status = card_status(&report);
                    self.show_card(shot, status)
                        .map(|_| report.card_shown = true)
                }
                PostStep::RecordRecent => self
                    .deps
                    .recents
                    .add(shot, self.deps.shots.saved(shot.id))
                    .map(|_evicted| ())
                    .map_err(PostCaptureError::Recents),
                PostStep::RefreshTray => self.deps.ui.refresh_tray().map_err(PostCaptureError::Ui),
                PostStep::RecordHistory => {
                    self.deps.history.record_shot(shot);
                    Ok(())
                }
                PostStep::OpenPin => self.pin(shot).map(|_| ()),
            };
            if let Err(error) = outcome {
                self.surface(shot, &settings.general.save.folder, &error);
                report.errors.push(error);
            }
        }
        report
    }

    pub fn remember_area(&self, area: LastArea) {
        if let Err(error) = self.deps.state.update(|s| s.last_area = Some(area)) {
            tracing::warn!(code = "last_area_store_failed", error = %error);
        }
    }

    pub fn copy_shot(&self, shot: &Arc<Shot>) -> Result<(), PostCaptureError> {
        let _pipeline = self.pipeline_hold(shot);
        self.copy_surfaced(shot)
    }

    fn copy_surfaced(&self, shot: &Shot) -> Result<(), PostCaptureError> {
        let folder = self.deps.settings.get().general.save.folder;
        self.copy(shot)
            .inspect_err(|error| self.surface(shot, &folder, error))
    }

    pub fn save_shot(
        &self,
        shot: &Arc<Shot>,
        target: SaveTarget,
    ) -> Result<SaveOutcome, PostCaptureError> {
        let _pipeline = self.pipeline_hold(shot);
        self.save_surfaced(shot, &target)
    }

    fn save_surfaced(
        &self,
        shot: &Shot,
        target: &SaveTarget,
    ) -> Result<SaveOutcome, PostCaptureError> {
        let settings = self.deps.settings.get();
        let configured = &settings.general.save.folder;
        self.save_into(shot, &settings, configured, target)
            .inspect_err(|error| {
                let folder = match target {
                    SaveTarget::Configured => None,
                    SaveTarget::Original(original) => original.path.parent(),
                    SaveTarget::Chosen(path) => path.parent(),
                };
                self.surface(shot, folder.unwrap_or(configured), error);
            })
    }

    pub fn report_finish_failure(&self, error: &ImageOpsError) {
        let key = match error {
            ImageOpsError::TooLarge { .. } => ToastKey::TooLarge,
            ImageOpsError::BadBuffer { .. }
            | ImageOpsError::Encode { .. }
            | ImageOpsError::ZeroSize => ToastKey::CaptureFailed,
        };
        self.presenter.show(key, BTreeMap::new(), None, None);
    }

    fn pipeline_hold(&self, shot: &Shot) -> PipelineHold<'_> {
        PipelineHold {
            shots: &self.deps.shots,
            shot: shot.id,
        }
    }

    fn claim_pipeline(&self, shot: &Shot) -> Option<PipelineHold<'_>> {
        self.deps
            .shots
            .claim(shot.id, ShotHolder::Pipeline)
            .then(|| self.pipeline_hold(shot))
    }

    pub fn close_toast(&self, id: ToastId) {
        if self.deps.toasts.close(id).is_some() {
            self.toast_closed(id);
        }
    }

    pub fn toast_expired(&self, id: ToastId) {
        if self.deps.toasts.expire(id).is_some() {
            self.toast_closed(id);
        }
    }

    pub fn start_toast_timer(&self, id: ToastId) -> bool {
        let is_open = self.deps.toasts.start_timer(id);
        if is_open {
            self.deps
                .scheduler
                .schedule(ACTION_TOAST_TTL_MS, ScheduledEvent::ToastExpire { id });
        }
        is_open
    }

    fn toast_closed(&self, id: ToastId) {
        tracing::debug!(toast = id.0, "toast_closed");
        close_toast_window(self.deps.ui.as_ref(), id);
    }

    pub fn card_action(
        &self,
        shot: ShotId,
        action: CardAction,
    ) -> Result<Option<QuickCardView>, PostCaptureError> {
        let shot = self.stored(shot)?;
        let settings = self.deps.settings.get();
        let status = match action {
            CardAction::Close => {
                return self.dismiss_card(shot.id).map(|()| None);
            }
            CardAction::Edit => {
                return match self.edit(&shot)? {
                    EditOutcome::LimitReached => Err(PostCaptureError::EditorLimit),
                    EditOutcome::Created(_) | EditOutcome::FocusedSame(_) => {
                        self.dismiss_card(shot.id).map(|()| None)
                    }
                };
            }
            CardAction::Pin => {
                self.pin(&shot)?;
                return self.dismiss_card(shot.id).map(|()| None);
            }
            CardAction::Copy => self.copy(&shot).map(|()| CardStatus::Copied),
            CardAction::Save => self
                .save(&shot, &settings)
                .map(|outcome| CardStatus::Saved {
                    file_name: outcome.file_name,
                }),
        };
        if let Err(error) = &status {
            self.surface(&shot, &settings.general.save.folder, error);
        }
        self.reactivate_source(&shot);
        Ok(Some(QuickCardView {
            shot_id: shot.id,
            width: shot.width,
            height: shot.height,
            status: status?,
        }))
    }

    pub fn card_hover(&self, shot: ShotId, hovering: bool, now_ms: u64) -> Option<u64> {
        if hovering {
            self.pause_card(shot, now_ms, PauseReason::Hover);
            return None;
        }
        self.resume_card(shot, now_ms, PauseReason::Hover)
    }

    fn pause_card(&self, shot: ShotId, now_ms: u64, reason: PauseReason) {
        let mut card = locked(&self.card);
        if let Some((_, timer)) = card.as_mut().filter(|(id, _)| *id == shot) {
            timer.pause(now_ms, reason);
        }
    }

    fn resume_card(&self, shot: ShotId, now_ms: u64, reason: PauseReason) -> Option<u64> {
        let (remaining, generation) = {
            let mut card = locked(&self.card);
            let (_, timer) = card.as_mut().filter(|(id, _)| *id == shot)?;
            (timer.resume(now_ms, reason)?, timer.generation())
        };
        self.deps
            .scheduler
            .schedule(remaining, ScheduledEvent::CardTick { shot, generation });
        Some(now_ms.saturating_add(remaining))
    }

    pub fn card_tick(&self, shot: ShotId, generation: u64, now_ms: u64) -> bool {
        let due = self.take_card(|id, timer| {
            id == shot && timer.generation() == generation && timer.is_due(now_ms)
        });
        if due && let Err(error) = self.hide_card_and_release(shot) {
            self.surface_card_error(shot, &error);
        }
        due
    }

    pub fn save_after_folder_change(
        &self,
        shot: ShotId,
        folder: &Path,
    ) -> Result<SaveOutcome, PostCaptureError> {
        let shot = self.stored(shot)?;
        let settings = self.deps.settings.get();
        let outcome = self.save_into(&shot, &settings, folder, &SaveTarget::Configured)?;
        if let Some(saved) = self.editor_saved(&shot, &outcome) {
            self.deps.saved.shot_saved(&saved);
        }
        Ok(outcome)
    }

    pub fn edit(&self, shot: &Arc<Shot>) -> Result<EditOutcome, PostCaptureError> {
        let saved = self.deps.shots.saved(shot.id);
        let title = self.editor_title(shot, saved.as_ref());
        let shots = &self.deps.shots;
        match self.deps.editors.open(shot, title, saved) {
            OpenDecision::Open(id) => {
                let held = shots.hold(shot.id, ShotHolder::Editor)
                    && shots.hold(shot.id, ShotHolder::EditorLoading);
                let opened = match self.deps.editors.get(id).filter(|_| held) {
                    Some(entry) => self
                        .deps
                        .ui
                        .open_editor(&entry, shot)
                        .map_err(PostCaptureError::Ui),
                    None => Err(PostCaptureError::UnknownShot { id: shot.id.0 }),
                };
                opened
                    .map(|()| EditOutcome::Created(id))
                    .inspect_err(|_| self.editor_closed(id))
            }
            OpenDecision::FocusSame(id) => self
                .deps
                .ui
                .focus_editor(id)
                .map(|()| EditOutcome::FocusedSame(id))
                .map_err(PostCaptureError::Ui),
            OpenDecision::FocusOther(id) => {
                if let Err(error) = self.deps.ui.focus_editor(id) {
                    tracing::warn!(code = "focus_editor_failed", editor = id.0, error = %error);
                }
                Ok(self.editor_limit_reached(shot))
            }
            OpenDecision::Refuse => Ok(self.editor_limit_reached(shot)),
        }
    }

    fn editor_limit_reached(&self, shot: &Shot) -> EditOutcome {
        self.deps.shots.release(shot.id, ShotHolder::EditorLoading);
        self.presenter.show(
            ToastKey::TooManyEditors,
            BTreeMap::new(),
            None,
            shot.monitor,
        );
        EditOutcome::LimitReached
    }

    fn editor_title(&self, shot: &Shot, saved: Option<&SavedFile>) -> String {
        if let Some(name) = saved.and_then(|file| file.path.file_name()) {
            return name.to_string_lossy().into_owned();
        }
        let settings = self.deps.settings.get();
        let save = &settings.general.save;
        let ctx = FilenameContext {
            now: self.local_now(),
            counter: self.peek_save_counter(),
            app: shot.source_app.as_ref().map(|app| app.name.as_str()),
        };
        planned_file_name(&save.filename_pattern, &ctx, save.format)
    }

    pub fn editor_painted(&self, id: EditorId) -> bool {
        let Some(entry) = self.deps.editors.get(id) else {
            return false;
        };
        self.deps
            .shots
            .release(entry.shot, ShotHolder::EditorLoading);
        self.deps.shots.compact(entry.shot);
        true
    }

    pub fn editor_closed(&self, id: EditorId) {
        if let Some(entry) = self.deps.editors.remove(id) {
            self.deps
                .shots
                .release(entry.shot, ShotHolder::EditorLoading);
            self.deps.shots.release(entry.shot, ShotHolder::Editor);
        }
    }

    pub fn pin(&self, shot: &Shot) -> Result<PinId, PostCaptureError> {
        let monitor = self.card_monitor(None).map_err(PostCaptureError::Ui)?;
        let pins = &self.deps.pins;
        let place = place_pin(shot, &self.deps.layout.get(), &monitor, pins.space());
        let opened = pins.open(shot.id, shot.logical_size(), place);
        let Some(entry) = opened.and_then(|id| pins.get(id)) else {
            return Err(self.pin_refused(shot));
        };
        self.deps
            .ui
            .open_pin(&entry)
            .map(|()| entry.id)
            .map_err(PostCaptureError::Ui)
            .inspect_err(|_| self.pin_closed(entry.id))
    }

    fn pin_refused(&self, shot: &Shot) -> PostCaptureError {
        if self.deps.shots.get(shot.id).is_none() {
            return PostCaptureError::UnknownShot { id: shot.id.0 };
        }
        self.presenter
            .show(ToastKey::TooManyPins, BTreeMap::new(), None, shot.monitor);
        PostCaptureError::PinLimit
    }

    pub fn pin_closed(&self, id: PinId) {
        self.deps.pins.remove(id);
    }

    pub fn pinned_shot(&self, id: PinId) -> Result<Arc<Shot>, PostCaptureError> {
        self.deps
            .pins
            .get(id)
            .and_then(|pin| self.deps.shots.get(pin.shot))
            .ok_or(PostCaptureError::UnknownPin { id: id.0 })
    }

    pub fn copy_pin(&self, id: PinId) -> Result<(), PostCaptureError> {
        let shot = self.pinned_shot(id)?;
        let _pipeline = self.claim_pipeline(&shot);
        self.copy_surfaced(&shot)
    }

    pub fn save_pin(&self, id: PinId) -> Result<SaveOutcome, PostCaptureError> {
        let shot = self.pinned_shot(id)?;
        let _pipeline = self.claim_pipeline(&shot);
        self.save_surfaced(&shot, &SaveTarget::Configured)
    }

    pub fn report_pin_failure(&self, id: PinId) {
        let monitor = self.pinned_shot(id).ok().and_then(|shot| shot.monitor);
        self.presenter
            .show(ToastKey::ActionFailed, BTreeMap::new(), None, monitor);
    }

    pub fn load_recent(&self, id: ShotId) -> Result<Arc<Shot>, PostCaptureError> {
        if let Some(stored) = self.deps.shots.get(id) {
            return Ok(stored);
        }
        let png = self
            .deps
            .recents
            .read_png(id)
            .map_err(PostCaptureError::Recents)?;
        let (rgba, width, height) = decode_png(&png).map_err(PostCaptureError::Encode)?;
        let entry = self
            .deps
            .recents
            .list()
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or(PostCaptureError::UnknownShot { id: id.0 })?;
        let shot = Shot::new(ShotInit {
            id,
            width,
            height,
            monitor: self.card_monitor(None).ok().map(|monitor| monitor.id),
            created_unix_ms: entry.created_unix_ms,
            source_app: None,
            source: ShotSource::Recent,
            scale: entry.scale,
            place: None,
            rgba,
            png,
        });
        let shot = self.store(shot, ShotHolder::EditorLoading);
        if let Some(saved) = entry.saved {
            self.deps.shots.set_saved(id, saved);
        }
        Ok(shot)
    }

    pub fn edit_item(&self, item: HistoryPicture) -> Result<EditOutcome, PostCaptureError> {
        let _one_at_a_time = locked(&self.item_edit);
        if let Some(shot) = self.deps.shots.from_item(item.id) {
            return self.edit(&shot);
        }
        let (rgba, width, height) = decode_png(&item.png).map_err(PostCaptureError::Encode)?;
        let shot = Shot::new(ShotInit {
            id: self.next_shot_id(),
            width,
            height,
            monitor: self.card_monitor(None).ok().map(|monitor| monitor.id),
            created_unix_ms: item.created_unix_ms,
            source_app: item.source_app,
            source: ShotSource::History(item.id),
            scale: item.scale,
            place: None,
            rgba,
            png: item.png,
        });
        let shot = self.store(shot, ShotHolder::EditorLoading);
        self.edit(&shot)
    }

    pub fn export_shot(
        &self,
        entry: &EditorEntry,
        meta: &EditorExportMeta,
        rgba: Vec<u8>,
    ) -> Result<Arc<Shot>, PostCaptureError> {
        let png = encode_png(&rgba, meta.width, meta.height, PngSpeed::Fast)
            .map_err(PostCaptureError::Encode)?;
        let origin = self.deps.shots.get(entry.shot);
        let shot = Shot::new(ShotInit {
            id: self.next_shot_id(),
            width: meta.width,
            height: meta.height,
            monitor: origin.as_ref().and_then(|shot| shot.monitor),
            created_unix_ms: self.deps.clock.unix_ms(),
            source_app: origin.and_then(|shot| shot.source_app.clone()),
            source: ShotSource::EditorExport {
                editor: entry.id,
                revision: meta.revision,
                then_close: meta.then_close,
            },
            scale: entry.scale,
            place: None,
            rgba,
            png,
        });
        Ok(self.store(shot, ShotHolder::Pipeline))
    }

    pub fn save_export(
        &self,
        shot: &Arc<Shot>,
        target: SaveTarget,
    ) -> Result<EditorSaved, PostCaptureError> {
        let outcome = self.save_shot(shot, target)?;
        self.editor_saved(shot, &outcome)
            .ok_or(PostCaptureError::UnknownShot { id: shot.id.0 })
    }

    fn editor_saved(&self, shot: &Shot, outcome: &SaveOutcome) -> Option<EditorSaved> {
        let ShotSource::EditorExport {
            editor,
            revision,
            then_close,
        } = shot.source
        else {
            return None;
        };
        let file = outcome.saved_file().clone();
        let clean = self.deps.editors.mark_saved(editor, revision, file);
        let close = self.deps.settings.get().editor.close_after_save || then_close;
        Some(EditorSaved {
            editor,
            revision,
            file_name: outcome.file_name.clone(),
            clean,
            close,
        })
    }

    fn stored(&self, id: ShotId) -> Result<Arc<Shot>, PostCaptureError> {
        self.deps
            .shots
            .get(id)
            .ok_or(PostCaptureError::UnknownShot { id: id.0 })
    }

    fn take_card(&self, matches: impl FnOnce(ShotId, &DismissTimer) -> bool) -> bool {
        let mut card = locked(&self.card);
        let taken = card.as_ref().is_some_and(|(id, timer)| matches(*id, timer));
        if taken {
            *card = None;
        }
        taken
    }

    fn dismiss_card(&self, shot: ShotId) -> Result<(), PostCaptureError> {
        if !self.take_card(|id, _| id == shot) {
            return Ok(());
        }
        self.hide_card_and_release(shot)
            .inspect_err(|error| self.surface_card_error(shot, error))
    }

    fn hide_card_and_release(&self, shot: ShotId) -> Result<(), PostCaptureError> {
        let hidden = self
            .deps
            .ui
            .hide_quick_card_view()
            .map_err(PostCaptureError::Ui);
        self.release_card(shot);
        hidden
    }

    fn release_card(&self, shot: ShotId) {
        self.deps.shots.release(shot, ShotHolder::Card);
        self.deps.drag.card_dismissed(shot);
    }

    fn surface_card_error(&self, shot: ShotId, error: &PostCaptureError) {
        tracing::error!(code = "hide_card_view_failed", error = %error);
        let monitor = self.deps.shots.get(shot).and_then(|s| s.monitor);
        self.presenter
            .show(ToastKey::CaptureFailed, BTreeMap::new(), None, monitor);
    }

    fn reactivate_source(&self, shot: &Shot) {
        if let Some(app) = &shot.source_app
            && let Err(error) = self.deps.app_info.reactivate(app)
        {
            tracing::warn!(code = "reactivate_failed", error = %error);
        }
    }

    fn next_shot_id(&self) -> ShotId {
        let mut last = locked(&self.last_shot_id);
        let floor = last.saturating_add(1);
        let allocated = self.deps.state.update(|s| {
            let id = s.next_shot_id.max(floor);
            s.next_shot_id = id.saturating_add(1);
            id
        });
        let id = allocated.unwrap_or_else(|error| {
            tracing::warn!(code = "shot_id_persist_failed", error = %error);
            self.deps.state.snapshot().next_shot_id.max(floor)
        });
        *last = id;
        ShotId(id)
    }

    fn store(&self, shot: Shot, holder: ShotHolder) -> Arc<Shot> {
        let (shot, evicted) = self.deps.shots.insert(shot, holder);
        if let Some(evicted) = evicted
            && let Some(toast) = self.deps.toasts.clear_action_for_shot(evicted)
        {
            tracing::debug!(toast = toast.0, shot = evicted.0, "toast_action_cleared");
        }
        shot
    }

    fn copy(&self, shot: &Shot) -> Result<(), PostCaptureError> {
        let span = tracing::info_span!(SPAN_CLIPBOARD_WRITE, bytes = shot.png().len());
        let _entered = span.enter();
        let tiff = shot
            .pixels()
            .and_then(|rgba| encode_tiff(&rgba, shot.width, shot.height))
            .map_err(PostCaptureError::Encode)?;
        let write = ClipboardWrite {
            entries: vec![
                (ClipboardFormat::Png, shot.png()),
                (ClipboardFormat::Tiff, &tiff),
            ],
            markers: PrivacyMarkers::default(),
        };
        self.deps
            .clipboard
            .write(&write)
            .map(|_token| ())
            .map_err(PostCaptureError::Clipboard)
    }

    fn save(&self, shot: &Shot, settings: &Settings) -> Result<SaveOutcome, PostCaptureError> {
        let configured = &settings.general.save.folder;
        self.save_into(shot, settings, configured, &SaveTarget::Configured)
    }

    fn save_into(
        &self,
        shot: &Shot,
        settings: &Settings,
        configured: &Path,
        target: &SaveTarget,
    ) -> Result<SaveOutcome, PostCaptureError> {
        let save = &settings.general.save;
        let counter = self.peek_save_counter();
        let rgba = shot.pixels().map_err(PostCaptureError::Encode)?;
        let request = SaveRequest {
            rgba: &rgba,
            width: shot.width,
            height: shot.height,
            format: save.format,
            configured,
            default_folder: &self.deps.default_folder,
            pattern: &save.filename_pattern,
            ctx: FilenameContext {
                now: self.local_now(),
                counter,
                app: shot.source_app.as_ref().map(|app| app.name.as_str()),
            },
        };
        let outcome =
            save_to(self.deps.fs.as_ref(), &request, target).map_err(PostCaptureError::Save)?;
        self.commit_save_counter(counter);
        self.record_saved(shot, outcome.saved_file());
        if outcome.used_fallback && locked(&self.fallback_notified).insert(configured.to_owned()) {
            let params = BTreeMap::from([(FOLDER_PARAM, outcome.folder_display.clone())]);
            self.presenter
                .show(ToastKey::SaveFolderFallback, params, None, shot.monitor);
        }
        Ok(outcome)
    }

    fn record_saved(&self, shot: &Shot, file: &SavedFile) {
        if matches!(shot.source, ShotSource::EditorExport { .. }) {
            return;
        }
        self.deps.shots.set_saved(shot.id, file.clone());
        if let Err(error) = self.deps.recents.set_saved(shot.id, file.clone()) {
            tracing::warn!(code = "recents_failed", error = %error);
        }
    }

    fn surface(&self, shot: &Shot, folder: &Path, error: &PostCaptureError) {
        let monitor = shot.monitor;
        match error {
            PostCaptureError::Clipboard(_) => {
                self.presenter
                    .show(ToastKey::ClipboardFailed, BTreeMap::new(), None, monitor);
            }
            PostCaptureError::Save(_) => self.save_failed_toast(shot, folder),
            PostCaptureError::Recents(error) => {
                tracing::warn!(code = "recents_failed", error = %error);
            }
            PostCaptureError::EditorLimit => {
                tracing::warn!(code = "editor_limit_reached");
            }
            PostCaptureError::PinLimit => {
                tracing::warn!(code = "pin_limit_reached");
            }
            PostCaptureError::Ui(_)
            | PostCaptureError::UnknownPin { .. }
            | PostCaptureError::Encode(_)
            | PostCaptureError::UnknownShot { .. } => {
                self.presenter
                    .show(ToastKey::CaptureFailed, BTreeMap::new(), None, monitor);
            }
        }
    }

    fn save_failed_toast(&self, shot: &Shot, folder: &Path) {
        let action = ToastAction::ChooseFolder { shot: shot.id };
        let params = BTreeMap::from([(FOLDER_PARAM, folder_display(folder))]);
        if let Some(id) =
            self.presenter
                .show(ToastKey::SaveFailed, params, Some(action), shot.monitor)
        {
            self.start_toast_timer(id);
        }
    }

    fn local_now(&self) -> LocalDateTime {
        local_or_epoch(self.deps.clock.as_ref())
    }

    fn peek_save_counter(&self) -> u64 {
        self.deps.state.snapshot().save_counter.saturating_add(1)
    }

    fn commit_save_counter(&self, used: u64) {
        let stored = self
            .deps
            .state
            .update(|s| s.save_counter = s.save_counter.max(used));
        if let Err(error) = stored {
            tracing::warn!(code = "save_counter_persist_failed", error = %error);
        }
    }

    fn card_monitor(&self, preferred: Option<MonitorId>) -> Result<MonitorInfo, UiError> {
        let layout = self.deps.layout.get();
        preferred
            .and_then(|id| layout.get(id))
            .or_else(|| {
                self.deps
                    .ui
                    .cursor_monitor(&layout)
                    .and_then(|id| layout.get(id))
            })
            .or_else(|| layout.monitors().first())
            .cloned()
            .ok_or_else(|| UiError::WindowMissing {
                label: QUICK_CARD_LABEL.to_owned(),
            })
    }

    fn show_card(
        &self,
        shot: &Shot,
        status: CardStatus,
    ) -> Result<QuickCardView, PostCaptureError> {
        let monitor = self
            .card_monitor(shot.monitor)
            .map_err(PostCaptureError::Ui)?;
        self.present_card(shot, status, &monitor)
    }

    fn present_card(
        &self,
        shot: &Shot,
        status: CardStatus,
        monitor: &MonitorInfo,
    ) -> Result<QuickCardView, PostCaptureError> {
        let view = QuickCardView {
            shot_id: shot.id,
            width: shot.width,
            height: shot.height,
            status,
        };
        self.deps
            .ui
            .show_quick_card(&view, monitor)
            .map_err(PostCaptureError::Ui)?;
        self.deps.shots.hold(shot.id, ShotHolder::Card);
        let timer = DismissTimer::start(self.deps.clock.monotonic_ms());
        let replaced = locked(&self.card).replace((shot.id, timer));
        if let Some((previous, _)) = replaced.filter(|(previous, _)| *previous != shot.id) {
            self.release_card(previous);
        }
        self.deps.scheduler.schedule(
            AUTO_DISMISS_MS,
            ScheduledEvent::CardTick {
                shot: shot.id,
                generation: timer.generation(),
            },
        );
        Ok(view)
    }
}

const QUICK_CARD_LABEL: &str = "quick-card";
const FOLDER_PARAM: &str = "folder";

fn folder_display(folder: &Path) -> String {
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn card_status(report: &PostCaptureReport) -> CardStatus {
    match &report.saved {
        Some(outcome) => CardStatus::Saved {
            file_name: outcome.file_name.clone(),
        },
        None if report.copied => CardStatus::Copied,
        None => CardStatus::Plain,
    }
}

impl CardTimer for PostCaptureService {
    fn drag_started(&self, shot: ShotId) {
        self.pause_card(shot, self.deps.clock.monotonic_ms(), PauseReason::Drag);
    }

    fn drag_ended(&self, shot: ShotId) {
        self.resume_card(shot, self.deps.clock.monotonic_ms(), PauseReason::Drag);
    }
}

impl DirectSink for PostCaptureService {
    fn deliver(&self, direct: DirectCapture) -> Result<(), DirectError> {
        let area = on_desktop(&direct.monitor, direct.rect);
        self.shutter(FinishAction::Done, area, &direct.monitor);
        let started_ms = self.deps.clock.monotonic_ms();
        let shot = self
            .build_direct_shot(direct)
            .inspect_err(|error| self.report_finish_failure(error))
            .map_err(DirectError::Image)?;
        let elapsed_ms = self.deps.clock.monotonic_ms().saturating_sub(started_ms);
        let export_ms = u32::try_from(elapsed_ms).unwrap_or(u32::MAX);
        let report = self.run(&shot, FinishAction::Done, Some(export_ms));
        tracing::debug!(
            copied = report.copied,
            card = report.card_shown,
            errors = report.errors.len(),
            "direct_delivery_done"
        );
        Ok(())
    }
}

pub fn on_desktop(monitor: &MonitorInfo, rect: PhysRect) -> LogicalRect {
    let local = to_logical_rect(rect, monitor.scale);
    LogicalRect {
        x: monitor.logical.x + local.x,
        y: monitor.logical.y + local.y,
        ..local
    }
}

fn export_density(monitor_scale: f64, full_resolution: bool) -> f64 {
    if full_resolution {
        monitor_scale
    } else {
        monitor_scale.min(UNSCALED)
    }
}

fn crop_frame(
    rgba: Vec<u8>,
    frame: PhysSize,
    rect: PhysRect,
) -> Result<(Vec<u8>, PhysSize), ImageOpsError> {
    validate_rgba(&rgba, frame.width, frame.height)?;
    let area = clamp_rect(rect, frame);
    let size = PhysSize {
        width: area.width,
        height: area.height,
    };
    if size == frame {
        return Ok((rgba, frame));
    }
    Ok((crop(&rgba, frame.width, area)?, size))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::mock::PostCaptureMocks;
    use super::*;
    use crate::capture::CaptureId;
    use crate::capture::controller::ToastKey;
    use crate::capture::mock::{DriverMocks, layout_of, monitor};
    use crate::clipboard::ClipboardFormat;
    use crate::clock::{EPOCH, MockClock};
    use crate::drag_out::{DRAG_CLEANUP_MS, DragEnd, DragError, DragOutError};
    use crate::editor::{EditorEntry, EditorExportAction, EditorExportMeta};
    use crate::errors::PlatformError;
    use crate::fs_port::FsError;
    use crate::fs_port::mock::{FsOp, MockFs};
    use crate::geometry::{LogicalPoint, MonitorId};
    use crate::pin::PinEntry;
    use crate::settings::{Platform, SettingsPatch};
    use crate::shots::{EditorId, ShotHolder};
    use crate::system::AppRef;
    use crate::ui_port::mock::{UiCall, UiMethod};
    use crate::ui_port::{ScheduledEvent, ToastAction};

    const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

    struct Rig {
        driver: DriverMocks,
        post: PostCaptureMocks,
        service: Arc<PostCaptureService>,
    }

    fn rig() -> Rig {
        rig_with(vec![
            monitor(1, 0.0, 4.0, 3.0, 2.0),
            monitor(2, 4.0, 5.0, 3.0, 1.0),
        ])
    }

    fn rig_with(monitors: Vec<MonitorInfo>) -> Rig {
        let layout = layout_of(monitors);
        let driver = DriverMocks::new(layout.clone(), 77);
        let post = PostCaptureMocks::new(&driver, layout);
        let service = Arc::new(post.service());
        Rig {
            driver,
            post,
            service,
        }
    }

    fn finder() -> AppIdentity {
        AppIdentity {
            pid: 412,
            name: "Finder".to_owned(),
            app_id: Some("com.apple.finder".to_owned()),
        }
    }

    fn meta(monitor: u32, action: FinishAction) -> FinishMeta {
        FinishMeta {
            capture: CaptureId(1),
            monitor: MonitorId(monitor),
            width: 2,
            height: 1,
            action,
            rect: PhysRect {
                x: 0,
                y: 0,
                width: 2,
                height: 1,
            },
            source: FinishSource::Area,
        }
    }

    impl Rig {
        fn shot_on(&self, monitor: u32) -> Arc<Shot> {
            self.service
                .build_shot(
                    &meta(monitor, FinishAction::Done),
                    vec![10; 8],
                    Some(finder()),
                )
                .unwrap()
        }

        fn shot(&self) -> Arc<Shot> {
            self.shot_on(2)
        }

        fn toast_specs(&self) -> Vec<crate::ui_port::ToastSpec> {
            self.driver
                .ui
                .calls()
                .into_iter()
                .filter_map(|call| match call {
                    UiCall::Toast { spec, .. } => Some(spec),
                    _ => None,
                })
                .collect()
        }

        fn toast_keys(&self) -> Vec<ToastKey> {
            self.toast_specs().into_iter().map(|s| s.key).collect()
        }
    }

    #[test]
    fn build_shot_encodes_png_and_holds_pipeline() {
        let rig = rig();
        let shot = rig.shot();
        assert_eq!(shot.id, ShotId(1));
        assert_eq!((shot.width, shot.height), (2, 1));
        assert_eq!(shot.monitor, Some(MonitorId(2)));
        assert_eq!(shot.created_unix_ms, 1_800_000_000_000);
        assert_eq!(shot.source_app, Some(finder()));
        assert_eq!(shot.source, ShotSource::Area);
        assert_eq!(shot.pixels().unwrap(), &[10; 8][..]);
        assert_eq!(shot.png()[..8], PNG_SIGNATURE);
        assert_eq!(rig.post.state.snapshot().next_shot_id, 2);
        assert_eq!(rig.shot().id, ShotId(2));
        assert!(rig.driver.shots.release(ShotId(1), ShotHolder::Pipeline));
    }

    #[test]
    fn a_finished_window_keeps_its_source_on_the_shot() {
        let rig = rig();
        let picked = FinishMeta {
            source: FinishSource::Window,
            ..meta(1, FinishAction::Done)
        };
        let shot = rig.service.build_shot(&picked, vec![10; 8], None).unwrap();
        assert_eq!(shot.source, ShotSource::Window);
    }

    fn settings_from(raw: &str) -> Arc<SettingsStore> {
        let fs = Arc::new(MockFs::new());
        let path = PathBuf::from("/data/settings.json");
        fs.add_file(&path, raw.as_bytes());
        let clock = Arc::new(MockClock::new(0, 0, EPOCH));
        let (store, _) =
            SettingsStore::load(path, fs, clock, Platform::MacOs, Path::new("/p")).unwrap();
        Arc::new(store)
    }

    #[test]
    fn build_shot_scale_is_the_pixel_density_of_the_export() {
        let rig = rig();
        for (full_resolution, monitor, expected) in [
            (true, 1, 2.0),
            (true, 2, 1.0),
            (false, 1, 1.0),
            (true, 9, 1.0),
        ] {
            let raw = format!(r#"{{"version":1,"editor":{{"saveRetina2x":{full_resolution}}}}}"#);
            let service = PostCaptureService::new(PostCaptureDeps {
                settings: settings_from(&raw),
                ..rig.post.deps()
            });
            let shot = service
                .build_shot(&meta(monitor, FinishAction::Done), vec![10; 8], None)
                .unwrap();
            assert!(
                (shot.scale - expected).abs() < f64::EPSILON,
                "{full_resolution} {monitor} {}",
                shot.scale
            );
        }
    }

    fn numbered_frame(width: u32, height: u32) -> Vec<u8> {
        (0..width * height)
            .flat_map(|i| [i as u8, 0, 0, 255])
            .collect()
    }

    fn direct(info: MonitorInfo, rect: PhysRect, source: ShotSource) -> DirectCapture {
        DirectCapture {
            capture: CaptureId(1),
            rect,
            source,
            source_app: Some(finder()),
            frame_size: info.physical,
            rgba: numbered_frame(info.physical.width, info.physical.height),
            monitor: info,
        }
    }

    fn phys(x: i32, y: i32, width: u32, height: u32) -> PhysRect {
        PhysRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn direct_delivery_crops_the_frame_and_keeps_the_source() {
        let rig = rig();
        let retina = monitor(1, 0.0, 4.0, 3.0, 2.0);
        let capture = direct(retina, phys(2, 1, 3, 2), ShotSource::Recapture);
        assert_eq!(rig.service.deliver(capture), Ok(()));
        let shot = rig.driver.shots.get(ShotId(1)).unwrap();
        assert_eq!((shot.width, shot.height), (3, 2));
        let reds: Vec<u8> = shot.pixels().unwrap().chunks(4).map(|p| p[0]).collect();
        assert_eq!(reds, [10, 11, 12, 18, 19, 20]);
        assert_eq!(shot.source, ShotSource::Recapture);
        assert_eq!(shot.source_app, Some(finder()));
        assert_eq!(shot.monitor, Some(MonitorId(1)));
        assert!((shot.scale - 2.0).abs() < f64::EPSILON, "{}", shot.scale);
        assert_eq!(rig.post.clipboard.writes().len(), 1);
        assert_eq!(rig.post.recents.list().len(), 1);
        assert!(!rig.driver.shots.release(shot.id, ShotHolder::Pipeline));
        assert!(rig.driver.shots.release(shot.id, ShotHolder::Card));
    }

    #[test]
    fn direct_delivery_halves_a_retina_frame_when_full_resolution_is_off() {
        for (full_resolution, scale, expected, density) in [
            (true, 2.0, (8, 6), 2.0),
            (false, 2.0, (4, 3), 1.0),
            (false, 1.5, (4, 3), 1.0),
            (false, 1.75, (4, 3), 1.0),
            (false, 1.0, (4, 3), 1.0),
            (true, 1.0, (4, 3), 1.0),
            (false, 0.5, (2, 2), 0.5),
        ] {
            let rig = rig();
            let raw = format!(r#"{{"version":1,"editor":{{"saveRetina2x":{full_resolution}}}}}"#);
            let service = PostCaptureService::new(PostCaptureDeps {
                settings: settings_from(&raw),
                ..rig.post.deps()
            });
            let info = monitor(1, 0.0, 4.0, 3.0, scale);
            let whole = phys(0, 0, info.physical.width, info.physical.height);
            assert_eq!(
                service.deliver(direct(info, whole, ShotSource::Full)),
                Ok(())
            );
            let shot = rig.driver.shots.get(ShotId(1)).unwrap();
            let case = format!("{full_resolution} {scale}");
            assert_eq!((shot.width, shot.height), expected, "{case}");
            assert!((shot.scale - density).abs() < f64::EPSILON, "{case}");
        }
    }

    #[test]
    fn failed_direct_delivery_shows_a_toast_and_stores_nothing() {
        let retina = monitor(1, 0.0, 4.0, 3.0, 2.0);
        let outside = direct(retina.clone(), phys(8, 0, 4, 4), ShotSource::Full);
        let mut short = direct(retina, phys(0, 0, 8, 6), ShotSource::Full);
        short.rgba.pop();
        for (capture, error) in [
            (outside, ImageOpsError::ZeroSize),
            (
                short,
                ImageOpsError::BadBuffer {
                    expected: 192,
                    actual: 191,
                },
            ),
        ] {
            let rig = rig();
            assert_eq!(rig.service.deliver(capture), Err(DirectError::Image(error)));
            assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
            assert_eq!(rig.driver.shots.len(), 0);
            assert_eq!(rig.post.clipboard.writes().len(), 0);
            assert!(rig.post.recents.list().is_empty());
        }
    }

    #[test]
    fn build_shot_rejects_a_bad_buffer_without_storing() {
        let rig = rig();
        let built = rig
            .service
            .build_shot(&meta(1, FinishAction::Done), vec![10; 7], None);
        assert_eq!(
            built.err(),
            Some(ImageOpsError::BadBuffer {
                expected: 8,
                actual: 7
            })
        );
        assert_eq!(rig.driver.shots.len(), 0);
    }

    #[test]
    fn build_shot_eviction_clears_the_evicted_toast_action() {
        let rig = rig();
        let first = rig.shot();
        let second = rig.shot();
        let mut toast_ids = Vec::new();
        for shot in [&first, &second] {
            rig.driver.shots.hold(shot.id, ShotHolder::Toast);
            let (spec, _) = rig.driver.toasts.open(
                ToastKey::SaveFailed,
                BTreeMap::new(),
                Some(ToastAction::ChooseFolder { shot: shot.id }),
            );
            toast_ids.push(spec.id);
            rig.driver.shots.release(shot.id, ShotHolder::Pipeline);
        }
        rig.shot();
        assert_eq!(rig.driver.toasts.action(toast_ids[0]), None);
        assert_eq!(
            rig.driver.toasts.action(toast_ids[1]),
            Some(ToastAction::ChooseFolder { shot: second.id })
        );
    }

    #[test]
    fn done_copies_shows_card_records_recent_and_releases_pipeline() {
        let rig = rig();
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Done, None);
        assert!(report.copied);
        assert!(report.card_shown);
        assert!(report.saved.is_none());
        assert_eq!(report.errors, []);

        let writes = rig.post.clipboard.writes();
        assert_eq!(writes.len(), 1);
        let formats: Vec<ClipboardFormat> =
            writes[0].entries.iter().map(|(f, _)| f.clone()).collect();
        assert_eq!(formats, [ClipboardFormat::Png, ClipboardFormat::Tiff]);
        assert_eq!(writes[0].entries[0].1, shot.png());
        assert_eq!(rig.post.sound.plays(), 0);

        assert_eq!(
            rig.driver.ui.calls(),
            [
                UiCall::ShowQuickCard {
                    view: QuickCardView {
                        shot_id: shot.id,
                        width: 2,
                        height: 1,
                        status: CardStatus::Copied
                    },
                    monitor: MonitorId(2)
                },
                UiCall::RefreshTray
            ]
        );
        assert_eq!(
            rig.driver.scheduler.scheduled(),
            [(
                6_000,
                ScheduledEvent::CardTick {
                    shot: shot.id,
                    generation: 0
                }
            )]
        );
        assert_eq!(
            rig.post
                .recents
                .list()
                .iter()
                .map(|e| e.id)
                .collect::<Vec<_>>(),
            [shot.id]
        );
        assert!(!rig.driver.shots.release(shot.id, ShotHolder::Pipeline));
        assert!(rig.driver.shots.release(shot.id, ShotHolder::Card));
    }

    #[test]
    fn done_without_card_frees_the_shot_at_the_end() {
        let rig = rig();
        rig.post.set_after(after(false, false, true));
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Done, None);
        assert!(!report.copied);
        assert!(!report.card_shown);
        assert_eq!(rig.post.clipboard.writes().len(), 0);
        assert_eq!(rig.post.sound.plays(), 0);
        assert_eq!(rig.driver.ui.methods(), [UiMethod::RefreshTray]);
        assert_eq!(rig.driver.shots.len(), 0);
        assert_eq!(rig.toast_keys(), []);
    }

    #[test]
    fn newer_card_replaces_and_releases_the_older_card() {
        let rig = rig();
        let older = rig.shot();
        rig.service.run(&older, FinishAction::Done, None);
        let newer = rig.shot();
        rig.service.run(&newer, FinishAction::Done, None);
        assert!(rig.driver.shots.get(older.id).is_none());
        assert!(rig.driver.shots.get(newer.id).is_some());
    }

    fn card_statuses(rig: &Rig) -> Vec<CardStatus> {
        rig.driver
            .ui
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                UiCall::ShowQuickCard { view, .. } => Some(view.status),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn ui_error_toasts_capture_failed() {
        let rig = rig();
        rig.driver.ui.set_fail(UiMethod::ShowQuickCard, true);
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Done, None);
        assert!(!report.card_shown);
        assert_eq!(
            report.errors,
            [PostCaptureError::Ui(UiError::Tauri {
                operation: "show_quick_card"
            })]
        );
        assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
        assert_eq!(
            rig.driver.ui.calls().last(),
            Some(&UiCall::RefreshTray),
            "remaining steps still run"
        );
        assert_eq!(rig.post.recents.list().len(), 1);
        assert_eq!(rig.driver.shots.len(), 0);
        assert_eq!(rig.driver.scheduler.scheduled(), []);

        rig.driver.ui.set_fail(UiMethod::ShowQuickCard, false);
        rig.driver.ui.set_fail(UiMethod::RefreshTray, true);
        rig.driver.ui.set_fail(UiMethod::Toast, true);
        let shot = rig.shot();
        let (report, trace) = crate::spans::trace_capture::capture_trace(|| {
            rig.service.run(&shot, FinishAction::Done, None)
        });
        assert_eq!(
            report.errors,
            [PostCaptureError::Ui(UiError::Tauri {
                operation: "refresh_tray"
            })]
        );
        let failed_toast = rig.toast_specs().pop().unwrap();
        assert_eq!(failed_toast.key, ToastKey::CaptureFailed);
        assert_eq!(rig.driver.toasts.close(failed_toast.id), None);
        assert!(trace.contains("toast_failed"), "{trace}");
    }

    #[test]
    fn recents_error_warns_no_toast() {
        let rig = rig();
        rig.post
            .fs
            .set_writable(std::path::Path::new(mock::RECENTS_DIR), false);
        let shot = rig.shot();
        let (report, trace) = crate::spans::trace_capture::capture_trace(|| {
            rig.service.run(&shot, FinishAction::Done, None)
        });
        assert!(matches!(
            report.errors.as_slice(),
            [PostCaptureError::Recents(_)]
        ));
        assert_eq!(rig.toast_keys(), []);
        assert!(report.copied && report.card_shown);
        assert_eq!(rig.driver.ui.methods().last(), Some(&UiMethod::RefreshTray));
        let warning = trace
            .lines()
            .find(|line| line.contains("recents_failed"))
            .unwrap_or_else(|| panic!("no recents warning in {trace}"));
        assert!(warning.contains("WARN"), "{warning}");
    }

    fn with_hooks(rig: &Rig) -> Arc<Mutex<Vec<String>>> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let hook = || -> crate::system::mock::CallHook {
            let log = Arc::clone(&log);
            let shots = Arc::clone(&rig.driver.shots);
            Arc::new(move |call| locked(&log).push(format!("{call} shots={}", shots.len())))
        };
        rig.driver.shutter.set_hook(hook());
        rig.post.sound.set_hook(hook());
        rig.post.clipboard.set_hook(hook());
        log
    }

    fn whole(info: MonitorInfo) -> DirectCapture {
        let rect = phys(0, 0, info.physical.width, info.physical.height);
        direct(info, rect, ShotSource::Full)
    }

    #[test]
    fn a_direct_capture_flashes_and_sounds_before_the_shot_is_built_and_copied() {
        for (effect, sound, expected) in [
            (true, true, &["flash shots=0", "play_shutter shots=0"][..]),
            (false, true, &["play_shutter shots=0"]),
            (true, false, &["flash shots=0"]),
        ] {
            let rig = rig();
            rig.post.set_after(AfterCapture {
                shutter_effect: effect,
                ..after(true, true, sound)
            });
            let log = with_hooks(&rig);
            let capture = whole(monitor(1, 0.0, 4.0, 3.0, 2.0));
            assert_eq!(rig.service.deliver(capture), Ok(()));
            let calls = locked(&log).clone();
            assert_eq!(calls[..expected.len()], *expected, "{effect} {sound}");
            assert_eq!(
                calls[expected.len()..],
                ["clipboard_write shots=1"],
                "{effect} {sound}"
            );
        }
    }

    #[test]
    fn the_flash_covers_the_place_of_the_shot_on_a_monitor_left_of_the_first() {
        let left = monitor(2, -6.0, 6.0, 4.0, 2.0);
        let rig = rig_with(vec![monitor(1, 0.0, 4.0, 3.0, 2.0), left.clone()]);
        let rect = phys(2, 4, 6, 2);
        let covered = LogicalRect {
            x: -5.0,
            y: 2.0,
            width: 3.0,
            height: 1.0,
        };
        let capture = direct(left, rect, ShotSource::Recapture);
        assert_eq!(rig.service.deliver(capture), Ok(()));
        let shot = rig.driver.shots.get(ShotId(1)).unwrap();
        assert_eq!(shot.place, Some(covered));
        assert_eq!(rig.driver.shutter.flashes(), [(covered, MonitorId(2))]);
    }

    #[test]
    fn reduced_motion_and_an_unknown_monitor_leave_only_the_sound() {
        let rig = rig();
        rig.post.set_after(after(true, true, true));
        rig.service.shutter_sound_only(FinishAction::Done);
        assert_eq!(rig.post.sound.plays(), 1);
        rig.driver.shutter.set_reduced(true);
        let capture = whole(monitor(1, 0.0, 4.0, 3.0, 2.0));
        assert_eq!(rig.service.deliver(capture), Ok(()));
        assert_eq!(rig.post.sound.plays(), 2);
        assert_eq!(rig.driver.shutter.flashes(), []);
    }

    #[test]
    fn a_failing_sound_is_one_warning_and_the_shot_is_still_copied_and_shown() {
        let rig = rig();
        rig.post.set_after(after(true, true, true));
        rig.post.sound.set_fail(true);
        let capture = whole(monitor(1, 0.0, 4.0, 3.0, 2.0));
        let (delivered, trace) =
            crate::spans::trace_capture::capture_trace(|| rig.service.deliver(capture));
        assert_eq!(delivered, Ok(()));
        assert_eq!(rig.post.clipboard.writes().len(), 1);
        assert_eq!(card_statuses(&rig), [CardStatus::Copied]);
        assert_eq!(rig.toast_keys(), []);
        assert_eq!(trace.matches("sound_failed").count(), 1, "{trace}");
        assert!(trace.contains("errors=0"), "{trace}");
    }

    #[test]
    fn clipboard_error_toasts_and_card_is_plain() {
        let rig = rig();
        rig.post
            .clipboard
            .set_fail(Some(ClipboardError::Unavailable));
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Done, None);
        assert!(!report.copied);
        assert_eq!(
            report.errors,
            [PostCaptureError::Clipboard(ClipboardError::Unavailable)]
        );
        assert_eq!(rig.toast_keys(), [ToastKey::ClipboardFailed]);
        assert_eq!(card_statuses(&rig), [CardStatus::Plain]);
    }

    #[test]
    fn toast_eviction_closes_the_evicted_toast_window() {
        let rig = rig();
        let (oldest, _) = rig
            .driver
            .toasts
            .open(ToastKey::CaptureFailed, BTreeMap::new(), None);
        for _ in 0..2 {
            rig.driver
                .toasts
                .open(ToastKey::CaptureFailed, BTreeMap::new(), None);
        }
        rig.post
            .clipboard
            .set_fail(Some(ClipboardError::Unavailable));
        let shot = rig.shot();
        rig.service.run(&shot, FinishAction::Done, None);
        let calls = rig.driver.ui.calls();
        let toast_at = calls
            .iter()
            .position(|c| c.method() == UiMethod::Toast)
            .unwrap();
        assert_eq!(
            calls
                .iter()
                .position(|c| *c == UiCall::CloseToast { id: oldest.id }),
            Some(toast_at + 1)
        );
        assert_eq!(rig.driver.ui.count(UiMethod::CloseToast), 1);
    }

    #[test]
    fn toast_expiry_closes_the_toast_window_once() {
        let rig = rig();
        let (spec, _) = rig
            .driver
            .toasts
            .open(ToastKey::SaveFailed, BTreeMap::new(), None);
        rig.service.toast_expired(spec.id);
        rig.service.toast_expired(spec.id);
        assert_eq!(rig.driver.ui.calls(), [UiCall::CloseToast { id: spec.id }]);
    }

    #[test]
    fn a_toast_does_not_expire_while_its_folder_dialog_is_open() {
        let rig = rig();
        let shot = rig.shot().id;
        let action = Some(ToastAction::ChooseFolder { shot });
        let toasts = &rig.driver.toasts;
        let (spec, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), action);
        let lease = toasts.lease_shot(spec.id).unwrap();
        rig.service.toast_expired(spec.id);
        drop(lease);
        assert_eq!(toasts.action(spec.id), action);
        assert_eq!(rig.driver.ui.calls(), []);
    }

    #[test]
    fn a_restarted_toast_timer_replaces_the_running_one() {
        let rig = rig();
        let toasts = &rig.driver.toasts;
        let (spec, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), None);
        assert!(rig.service.start_toast_timer(spec.id));
        assert!(rig.service.start_toast_timer(spec.id));
        let expiry = (15_000, ScheduledEvent::ToastExpire { id: spec.id });
        assert_eq!(rig.driver.scheduler.scheduled(), [expiry, expiry]);
        rig.service.toast_expired(spec.id);
        assert_eq!(rig.driver.ui.calls(), []);
        rig.service.toast_expired(spec.id);
        assert_eq!(rig.driver.ui.calls(), [UiCall::CloseToast { id: spec.id }]);
    }

    #[test]
    fn a_closed_toast_gets_no_timer() {
        let rig = rig();
        let toasts = &rig.driver.toasts;
        let (spec, _) = toasts.open(ToastKey::SaveFailed, BTreeMap::new(), None);
        rig.service.close_toast(spec.id);
        assert!(!rig.service.start_toast_timer(spec.id));
        assert_eq!(rig.driver.scheduler.scheduled(), []);
    }

    #[test]
    fn save_failed_toast_holds_shot() {
        let rig = rig();
        let default = std::path::Path::new(mock::DEFAULT_FOLDER);
        rig.post.fs.add_dir(default);
        rig.post.fs.set_writable(default, false);
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Save, None);
        assert_eq!(
            report.errors,
            [PostCaptureError::Save(SaveError::FolderUnavailable)]
        );
        let spec = rig.toast_specs().pop().unwrap();
        assert_eq!(spec.key, ToastKey::SaveFailed);
        assert_eq!(
            spec.params,
            BTreeMap::from([("folder", "Glintshot".to_owned())])
        );
        assert_eq!(
            spec.action,
            Some(ToastAction::ChooseFolder { shot: shot.id })
        );
        assert_eq!(
            rig.driver.ui.calls().iter().find_map(|call| match call {
                UiCall::Toast { monitor, .. } => Some(*monitor),
                _ => None,
            }),
            Some(Some(MonitorId(2)))
        );
        assert_eq!(rig.driver.toasts.action(spec.id), spec.action);
        assert!(
            rig.driver
                .scheduler
                .scheduled()
                .contains(&(15_000, ScheduledEvent::ToastExpire { id: spec.id }))
        );
        assert_eq!(card_statuses(&rig), [CardStatus::Plain]);

        assert!(!rig.driver.shots.release(shot.id, ShotHolder::Card));
        assert!(rig.driver.shots.get(shot.id).is_some());
        rig.service.toast_expired(spec.id);
        assert!(rig.driver.shots.get(shot.id).is_none());
        assert_eq!(rig.driver.toasts.action(spec.id), None);
        rig.service.toast_expired(spec.id);
    }

    #[test]
    fn save_writes_the_file_and_card_shows_its_name() {
        let rig = rig();
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Save, None);
        assert_eq!(report.errors, []);
        let saved = report.saved.unwrap();
        assert!(!saved.used_fallback);
        assert_eq!(saved.folder_display, "Glintshot");
        assert_eq!(
            rig.post.fs.file(saved.path()).map(|b| b[..8].to_vec()),
            Some(PNG_SIGNATURE.to_vec())
        );
        assert_eq!(
            card_statuses(&rig),
            [CardStatus::Saved {
                file_name: saved.file_name.clone()
            }]
        );
        assert_eq!(rig.post.clipboard.writes().len(), 0);
        assert_eq!(rig.toast_keys(), []);
        assert_eq!(rig.post.state.snapshot().save_counter, 1);
    }

    impl Rig {
        fn block_default_folder(&self, blocked: bool) {
            let default = Path::new(mock::DEFAULT_FOLDER);
            self.post.fs.add_dir(default);
            self.post.fs.set_writable(default, !blocked);
        }

        fn save_counter(&self) -> u64 {
            self.post.state.snapshot().save_counter
        }

        fn recent_saved(&self) -> Option<SavedFile> {
            self.post.recents.list()[0].saved.clone()
        }

        fn editor_export(&self) -> Arc<Shot> {
            let template = self.shot();
            let shot = Shot::new(ShotInit {
                id: ShotId(50),
                width: 2,
                height: 1,
                monitor: None,
                created_unix_ms: 1,
                source_app: None,
                source: ShotSource::EditorExport {
                    editor: EditorId(1),
                    revision: 3,
                    then_close: false,
                },
                scale: UNSCALED,
                place: None,
                rgba: vec![10; 8],
                png: template.png().to_vec(),
            });
            self.driver.shots.insert(shot, ShotHolder::Pipeline).0
        }
    }

    #[test]
    fn failed_save_keeps_counter() {
        let rig = rig();
        rig.post
            .settings
            .apply(SettingsPatch::SetFilenamePattern("n{n}".to_owned()))
            .unwrap();
        rig.block_default_folder(true);
        let shot = rig.shown_card();
        for _ in 0..2 {
            assert!(rig.service.card_action(shot.id, CardAction::Save).is_err());
        }
        assert_eq!(rig.save_counter(), 0);

        rig.block_default_folder(false);
        rig.service.card_action(shot.id, CardAction::Save).unwrap();
        assert_eq!(rig.save_counter(), 1);
        let names: Vec<_> = rig
            .post
            .fs
            .files_in(Path::new(mock::DEFAULT_FOLDER))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["n1.png"]);
    }

    #[test]
    fn card_save_updates_recent_saved() {
        let rig = rig();
        let shot = rig.shown_card();
        assert_eq!(rig.recent_saved(), None);
        rig.service.card_action(shot.id, CardAction::Save).unwrap();
        let saved = rig.recent_saved().unwrap();
        assert_eq!(rig.post.fs.stamp(&saved.path), Ok(saved.stamp));
        assert_eq!(rig.driver.shots.saved(shot.id), Some(saved));
    }

    #[test]
    fn overlay_and_folder_change_saves_update_recent_saved() {
        let rig = rig();
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Save, None);
        let first = report.saved.unwrap().saved_file().clone();
        assert_eq!(rig.recent_saved(), Some(first));

        let chosen = Path::new("/Users/me/Chosen");
        rig.post.fs.add_dir(chosen);
        let moved = rig
            .service
            .save_after_folder_change(shot.id, chosen)
            .unwrap();
        assert_eq!(rig.recent_saved().as_ref(), Some(moved.saved_file()));
    }

    #[test]
    fn copy_shot_and_save_shot_release_the_pipeline_on_every_path() {
        let rig = rig();
        let copied = rig.shot();
        assert_eq!(rig.service.copy_shot(&copied), Ok(()));
        assert!(rig.driver.shots.get(copied.id).is_none());
        assert_eq!(rig.post.clipboard.writes().len(), 1);

        let saved = rig.shot();
        rig.service
            .save_shot(&saved, SaveTarget::Configured)
            .unwrap();
        assert!(rig.driver.shots.get(saved.id).is_none());
        assert_eq!(rig.toast_keys(), []);

        rig.post
            .clipboard
            .set_fail(Some(ClipboardError::Unavailable));
        let refused = rig.shot();
        assert!(matches!(
            rig.service.copy_shot(&refused),
            Err(PostCaptureError::Clipboard(_))
        ));
        assert!(rig.driver.shots.get(refused.id).is_none());
        assert_eq!(rig.toast_keys(), [ToastKey::ClipboardFailed]);

        rig.block_default_folder(true);
        let failed = rig.shot();
        assert!(
            rig.service
                .save_shot(&failed, SaveTarget::Configured)
                .is_err()
        );
        let spec = rig.toast_specs().pop().unwrap();
        assert_eq!(spec.key, ToastKey::SaveFailed);
        assert!(rig.driver.shots.get(failed.id).is_some());
        rig.service.close_toast(spec.id);
        assert!(rig.driver.shots.get(failed.id).is_none());
    }

    #[test]
    fn save_shot_writes_to_the_given_target() {
        let rig = rig();
        let shot = rig.shown_card();
        let chosen = PathBuf::from("/Users/me/Elsewhere/mine.png");
        rig.post.fs.add_dir(chosen.parent().unwrap());
        let outcome = rig
            .service
            .save_shot(&shot, SaveTarget::Chosen(chosen.clone()))
            .unwrap();
        assert_eq!(outcome.path(), chosen);
        assert_eq!(rig.recent_saved().as_ref(), Some(outcome.saved_file()));

        let original = outcome.saved_file().clone();
        let again = rig
            .service
            .save_shot(&shot, SaveTarget::Original(original))
            .unwrap();
        assert_eq!(again.path(), chosen);

        let invalid = SaveTarget::Chosen(PathBuf::from("/Users/me/Elsewhere/mine.gif"));
        assert_eq!(
            rig.service.save_shot(&shot, invalid).map(|o| o.file_name),
            Err(PostCaptureError::Save(SaveError::TargetInvalid))
        );
        let spec = rig.toast_specs().pop().unwrap();
        assert_eq!(spec.params["folder"], "Elsewhere");
    }

    #[test]
    fn an_editor_export_save_does_not_become_the_saved_file_of_a_shot() {
        let rig = rig();
        let shot = rig.editor_export();
        rig.driver.shots.hold(shot.id, ShotHolder::Toast);
        rig.service.run(&shot, FinishAction::Copy, None);
        rig.service
            .save_shot(&shot, SaveTarget::Configured)
            .unwrap();
        assert_eq!(rig.driver.shots.saved(shot.id), None);
        assert_eq!(rig.recent_saved(), None);
        assert_eq!(rig.save_counter(), 1);
    }

    #[test]
    fn a_failed_recents_update_does_not_fail_the_save() {
        let rig = rig();
        let shot = rig.shown_card();
        rig.post.fs.fail(
            FsOp::WriteAtomic,
            Path::new("/data/state.json"),
            FsError::NoSpace,
        );
        let (saved, trace) = crate::spans::trace_capture::capture_trace(|| {
            rig.service.card_action(shot.id, CardAction::Save)
        });
        assert!(saved.is_ok());
        assert!(rig.driver.shots.saved(shot.id).is_some());
        assert!(trace.contains("recents_failed") && trace.contains("save_counter_persist_failed"));
        assert_eq!(rig.toast_keys(), []);
    }

    #[test]
    fn report_finish_failure_shows_a_toast() {
        let rig = rig();
        rig.service.report_finish_failure(&ImageOpsError::ZeroSize);
        rig.service
            .report_finish_failure(&ImageOpsError::TooLarge { pixels: 1 });
        assert_eq!(
            rig.toast_keys(),
            [ToastKey::CaptureFailed, ToastKey::TooLarge]
        );
    }

    #[test]
    fn fallback_toast_once_per_session_per_path() {
        let rig = rig();
        rig.post
            .settings
            .set_save_folder(PathBuf::from("/Users/me/Gone"))
            .unwrap();
        for _ in 0..2 {
            let shot = rig.shot();
            let report = rig.service.run(&shot, FinishAction::Save, None);
            assert!(report.saved.unwrap().used_fallback);
        }
        let specs = rig.toast_specs();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].key, ToastKey::SaveFolderFallback);
        assert_eq!(
            specs[0].params,
            BTreeMap::from([("folder", "Glintshot".to_owned())])
        );

        rig.post
            .settings
            .set_save_folder(PathBuf::from("/Users/me/AlsoGone"))
            .unwrap();
        let shot = rig.shot();
        rig.service.run(&shot, FinishAction::Save, None);
        assert_eq!(
            rig.toast_keys(),
            [ToastKey::SaveFolderFallback, ToastKey::SaveFolderFallback]
        );
    }

    impl Rig {
        fn shown_card(&self) -> Arc<Shot> {
            let shot = self.shot();
            assert!(self.service.run(&shot, FinishAction::Done, None).card_shown);
            shot
        }
    }

    #[test]
    fn card_click_reactivates_source_app() {
        let rig = rig();
        let shot = rig.shown_card();
        let copied = rig.service.card_action(shot.id, CardAction::Copy).unwrap();
        assert_eq!(copied.map(|v| v.status), Some(CardStatus::Copied));
        assert_eq!(rig.post.clipboard.writes().len(), 2);
        assert_eq!(rig.driver.app_info.reactivated(), [412]);

        let saved = rig
            .service
            .card_action(shot.id, CardAction::Save)
            .unwrap()
            .unwrap();
        assert_eq!(
            saved,
            QuickCardView {
                shot_id: shot.id,
                width: 2,
                height: 1,
                status: CardStatus::Saved {
                    file_name: "Glintshot 2026-12-11 12.00.00.png".to_owned()
                }
            }
        );
        assert_eq!(rig.driver.app_info.reactivated(), [412, 412]);

        let anonymous = rig
            .service
            .build_shot(&meta(1, FinishAction::Done), vec![3; 8], None)
            .unwrap();
        rig.service.run(&anonymous, FinishAction::Done, None);
        rig.service
            .card_action(anonymous.id, CardAction::Copy)
            .unwrap();
        assert_eq!(rig.driver.app_info.reactivated(), [412, 412]);
    }

    struct RefusingAppInfo;

    impl AppInfoProvider for RefusingAppInfo {
        fn frontmost_app(&self) -> Result<Option<AppIdentity>, PlatformError> {
            Ok(None)
        }

        fn reactivate(&self, _app: &AppIdentity) -> Result<(), PlatformError> {
            Err(PlatformError::Unavailable {
                operation: "reactivate",
            })
        }

        fn own_pid(&self) -> i32 {
            77
        }

        fn running_apps(&self) -> Result<Vec<AppRef>, PlatformError> {
            Ok(Vec::new())
        }

        fn identify(&self, _path: &Path) -> Result<Option<AppRef>, PlatformError> {
            Ok(None)
        }
    }

    #[test]
    fn reactivate_failure_warns_without_toast() {
        let rig = rig();
        let service = PostCaptureService::new(PostCaptureDeps {
            app_info: Arc::new(RefusingAppInfo),
            ..rig.post.deps()
        });
        let shot = rig.shot();
        assert!(service.run(&shot, FinishAction::Done, None).card_shown);
        let (copied, trace) = crate::spans::trace_capture::capture_trace(|| {
            service.card_action(shot.id, CardAction::Copy)
        });
        assert_eq!(copied.unwrap().map(|v| v.status), Some(CardStatus::Copied));
        assert_eq!(rig.toast_keys(), []);
        let warning = trace
            .lines()
            .find(|line| line.contains("reactivate_failed"))
            .unwrap_or_else(|| panic!("no reactivate warning in {trace}"));
        assert!(warning.contains("WARN"), "{warning}");
    }

    #[test]
    fn card_close_hides_and_frees_without_reactivating() {
        let rig = rig();
        let shot = rig.shown_card();
        assert_eq!(
            rig.service.card_action(shot.id, CardAction::Close),
            Ok(None)
        );
        assert_eq!(
            rig.driver.ui.methods().last(),
            Some(&UiMethod::HideQuickCardView)
        );
        assert_eq!(rig.driver.shots.len(), 0);
        assert!(rig.driver.app_info.reactivated().is_empty());
        assert_eq!(
            rig.service.card_action(shot.id, CardAction::Copy),
            Err(PostCaptureError::UnknownShot { id: shot.id.0 })
        );
    }

    #[test]
    fn card_save_failure_toasts_choose_folder_and_still_reactivates() {
        let rig = rig();
        let shot = rig.shown_card();
        let default = std::path::Path::new(mock::DEFAULT_FOLDER);
        rig.post.fs.add_dir(default);
        rig.post.fs.set_writable(default, false);
        assert_eq!(
            rig.service.card_action(shot.id, CardAction::Save),
            Err(PostCaptureError::Save(SaveError::FolderUnavailable))
        );
        let spec = rig.toast_specs().pop().unwrap();
        assert_eq!(
            spec.action,
            Some(ToastAction::ChooseFolder { shot: shot.id })
        );
        assert_eq!(rig.driver.app_info.reactivated(), [412]);
        assert!(!rig.driver.shots.release(shot.id, ShotHolder::Card));
    }

    #[test]
    fn card_tick_dismisses_only_when_due_and_current() {
        let rig = rig();
        let shot = rig.shown_card();
        assert!(!rig.service.card_tick(shot.id, 0, 15_999));
        assert!(!rig.service.card_tick(shot.id, 1, 16_000));
        assert!(!rig.service.card_tick(ShotId(99), 0, 16_000));
        assert_eq!(rig.driver.shots.len(), 1);
        assert!(rig.service.card_tick(shot.id, 0, 16_000));
        assert_eq!(
            rig.driver.ui.methods().last(),
            Some(&UiMethod::HideQuickCardView)
        );
        assert_eq!(rig.driver.shots.len(), 0);
        assert!(!rig.service.card_tick(shot.id, 0, 16_000));
    }

    #[test]
    fn card_tick_hide_failure_toasts_and_still_frees() {
        let rig = rig();
        let shot = rig.shown_card();
        rig.driver.ui.set_fail(UiMethod::HideQuickCardView, true);
        assert!(rig.service.card_tick(shot.id, 0, 16_000));
        assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
        assert_eq!(rig.driver.shots.len(), 0);
    }

    #[test]
    fn card_hover_pauses_and_leave_reschedules_the_remaining_time() {
        let rig = rig();
        let shot = rig.shown_card();
        assert_eq!(rig.service.card_hover(shot.id, true, 15_000), None);
        assert!(!rig.service.card_tick(shot.id, 0, 17_000));
        assert_eq!(rig.service.card_hover(ShotId(99), false, 19_000), None);
        assert_eq!(rig.service.card_hover(shot.id, false, 19_000), Some(20_000));
        assert_eq!(
            rig.driver.scheduler.scheduled().last(),
            Some(&(
                1_000,
                ScheduledEvent::CardTick {
                    shot: shot.id,
                    generation: 2
                }
            ))
        );
        assert!(!rig.service.card_tick(shot.id, 2, 19_999));
        assert!(rig.service.card_tick(shot.id, 2, 20_000));
    }

    impl Rig {
        fn drag(&self, shot: ShotId) {
            let at = LogicalPoint { x: 9.0, y: 9.0 };
            let card = Arc::clone(&self.service) as Arc<dyn CardTimer>;
            assert_eq!(self.post.drag.start(shot, at, card), Ok(()));
        }

        fn ticks(&self, shot: ShotId) -> Vec<(u64, u64)> {
            self.driver
                .scheduler
                .scheduled()
                .into_iter()
                .filter_map(|(after, ev)| match ev {
                    ScheduledEvent::CardTick {
                        shot: id,
                        generation,
                    } if id == shot => Some((after, generation)),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn drag_end_schedules_a_new_card_tick() {
        for end in [DragEnd::Dropped, DragEnd::Cancelled] {
            let rig = rig();
            let shot = rig.shown_card();
            rig.driver.clock.advance(2_000);
            rig.drag(shot.id);
            rig.driver.clock.advance(60_000);
            assert!(!rig.service.card_tick(shot.id, 0, 72_000));
            assert_eq!(rig.ticks(shot.id), [(6_000, 0)]);

            rig.post.drag_source.end(0, end);
            assert_eq!(rig.ticks(shot.id), [(6_000, 0), (4_000, 2)]);
            assert!(!rig.service.card_tick(shot.id, 2, 75_999));
            assert!(rig.service.card_tick(shot.id, 2, 76_000));
            assert!(rig.driver.shots.is_empty());
        }
    }

    #[test]
    fn a_drag_of_a_hovered_card_waits_for_the_pointer_and_for_the_drag() {
        let rig = rig();
        let shot = rig.shown_card();
        rig.service.card_hover(shot.id, true, 11_000);
        rig.drag(shot.id);
        assert_eq!(rig.service.card_hover(shot.id, false, 12_000), None);
        assert_eq!(rig.ticks(shot.id).len(), 1);
        rig.post.drag_source.end(0, DragEnd::Dropped);
        assert_eq!(rig.ticks(shot.id), [(6_000, 0), (5_000, 2)]);

        rig.drag(shot.id);
        rig.service.card_hover(shot.id, true, 12_000);
        rig.post.drag_source.end(1, DragEnd::Dropped);
        assert_eq!(rig.ticks(shot.id).len(), 2);
        assert!(!rig.service.card_tick(shot.id, 3, 1_000_000));
        assert!(rig.service.card_hover(shot.id, false, 13_000).is_some());
    }

    #[test]
    fn a_failed_drag_leaves_the_card_running() {
        let rig = rig();
        let shot = rig.shown_card();
        rig.post.drag_source.set_fail(Some(DragError::NotPressed));
        let card = Arc::clone(&rig.service) as Arc<dyn CardTimer>;
        let at = LogicalPoint { x: 9.0, y: 9.0 };
        assert_eq!(
            rig.post.drag.start(shot.id, at, card),
            Err(DragOutError::Drag(DragError::NotPressed))
        );
        assert_eq!(rig.ticks(shot.id), [(6_000, 0), (6_000, 2)]);
        assert!(rig.service.card_tick(shot.id, 2, 16_000));
    }

    #[test]
    fn a_card_that_is_gone_is_not_started_again_by_its_drag() {
        let close = |rig: &Rig, shot: ShotId| {
            rig.service.card_action(shot, CardAction::Close).unwrap();
        };
        let replace = |rig: &Rig, _: ShotId| {
            rig.shown_card();
        };
        for leave in [close as fn(&Rig, ShotId), replace] {
            let rig = rig();
            let shot = rig.shown_card();
            rig.drag(shot.id);
            leave(&rig, shot.id);
            assert!(!rig.driver.shots.is_held_by(shot.id, ShotHolder::Card));
            assert!(rig.driver.shots.get(shot.id).is_some());

            assert!(rig.service.run(&shot, FinishAction::Done, None).card_shown);
            let ticks = rig.ticks(shot.id);
            rig.post.drag_source.end(0, DragEnd::Dropped);
            assert_eq!(rig.ticks(shot.id), ticks);
            assert_eq!(
                rig.driver.scheduler.scheduled().last().map(|(ms, _)| *ms),
                Some(DRAG_CLEANUP_MS)
            );
        }
    }

    #[test]
    fn a_drag_of_a_dismissed_card_frees_its_shot_at_the_end() {
        let rig = rig();
        let shot = rig.shown_card();
        rig.drag(shot.id);
        rig.service.card_action(shot.id, CardAction::Close).unwrap();
        assert!(rig.driver.shots.get(shot.id).is_some());
        rig.post.drag_source.end(0, DragEnd::Dropped);
        assert!(rig.driver.shots.is_empty());
    }

    #[test]
    fn load_recent_rejects_a_corrupt_file() {
        let rig = rig();
        let shot = rig.shown_card();
        rig.service.card_action(shot.id, CardAction::Close).unwrap();
        let file = std::path::Path::new(mock::RECENTS_DIR).join("1.png");
        rig.post.fs.add_file(&file, b"not a png");
        assert!(matches!(
            rig.service.load_recent(shot.id),
            Err(PostCaptureError::Encode(_))
        ));
        assert_eq!(rig.driver.shots.len(), 0);
    }

    #[test]
    fn save_after_folder_change_writes_into_the_chosen_folder() {
        let rig = rig();
        let shot = rig.shown_card();
        let chosen = std::path::Path::new("/Users/me/Chosen");
        rig.post.fs.add_dir(chosen);
        let outcome = rig
            .service
            .save_after_folder_change(shot.id, chosen)
            .unwrap();
        assert!(!outcome.used_fallback);
        assert_eq!(outcome.folder_to_persist(), Some(chosen));
        assert_eq!(rig.post.fs.files_in(chosen).len(), 1);
        assert_eq!(
            rig.post.settings.get().general.save.folder,
            PathBuf::from(mock::DEFAULT_FOLDER)
        );
        assert!(matches!(
            rig.service.save_after_folder_change(ShotId(99), chosen),
            Err(PostCaptureError::UnknownShot { id: 99 })
        ));
    }

    impl Rig {
        fn edited(&self) -> EditorId {
            let shot = self.shot();
            let opened = self.service.edit(&shot).unwrap();
            self.driver.shots.release(shot.id, ShotHolder::Pipeline);
            match opened {
                EditOutcome::Created(id) => id,
                other => panic!("expected a new editor, got {other:?}"),
            }
        }

        fn editing(&self) -> (Arc<Shot>, EditorEntry) {
            let shot = self.shown_card();
            self.service.card_action(shot.id, CardAction::Edit).unwrap();
            let entry = self.post.editors.get(EditorId(1)).unwrap();
            (shot, entry)
        }

        fn held(&self, shot: ShotId) -> [bool; 3] {
            [
                ShotHolder::Editor,
                ShotHolder::EditorLoading,
                ShotHolder::Card,
            ]
            .map(|holder| self.driver.shots.is_held_by(shot, holder))
        }

        fn editor_calls(&self) -> Vec<UiCall> {
            self.driver
                .ui
                .calls()
                .into_iter()
                .filter(|call| {
                    matches!(
                        call.method(),
                        UiMethod::OpenEditor | UiMethod::FocusEditor | UiMethod::CloseEditor
                    )
                })
                .collect()
        }

        fn card_is_open(&self, shot: ShotId) -> bool {
            self.service.card_hover(shot, true, 0);
            self.service.card_hover(shot, false, 0).is_some()
        }

        fn pattern(&self, pattern: &str) {
            self.post
                .settings
                .apply(SettingsPatch::SetFilenamePattern(pattern.to_owned()))
                .unwrap();
        }
    }

    fn export_meta(revision: u64, then_close: bool) -> EditorExportMeta {
        EditorExportMeta {
            width: 2,
            height: 1,
            scale: 1.0,
            revision,
            action: EditorExportAction::Save,
            then_close,
        }
    }

    #[test]
    fn editor_hold_before_card_release() {
        let rig = rig();
        let shot = rig.shown_card();
        let shots = Arc::clone(&rig.driver.shots);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let id = shot.id;
        rig.driver.ui.set_hook(
            UiMethod::HideQuickCardView,
            Arc::new(move || {
                let holds = [
                    ShotHolder::Editor,
                    ShotHolder::EditorLoading,
                    ShotHolder::Card,
                ]
                .map(|holder| shots.is_held_by(id, holder));
                sink.lock().unwrap().push(holds);
            }),
        );
        assert_eq!(rig.service.card_action(shot.id, CardAction::Edit), Ok(None));
        assert_eq!(*seen.lock().unwrap(), [[true, true, true]]);
        assert_eq!(rig.held(shot.id), [true, true, false]);
        assert_eq!(
            rig.editor_calls(),
            [UiCall::OpenEditor {
                id: EditorId(1),
                shot: shot.id
            }]
        );
        let methods = rig.driver.ui.methods();
        let position = |method| methods.iter().position(|m| *m == method).unwrap();
        assert!(position(UiMethod::OpenEditor) < position(UiMethod::HideQuickCardView));
        assert!(!rig.card_is_open(shot.id));
        let entry = rig.post.editors.get(EditorId(1)).unwrap();
        assert_eq!(entry.shot, shot.id);
        assert!(!entry.dirty);
    }

    #[test]
    fn edit_does_not_reactivate_source() {
        let rig = rig();
        let shot = rig.shown_card();
        assert!(shot.source_app.is_some());
        rig.service.card_action(shot.id, CardAction::Edit).unwrap();
        assert!(rig.driver.app_info.reactivated().is_empty());
    }

    #[test]
    fn failed_editor_window_keeps_card() {
        let rig = rig();
        let shot = rig.shown_card();
        rig.driver.ui.set_fail(UiMethod::OpenEditor, true);
        assert_eq!(
            rig.service.card_action(shot.id, CardAction::Edit),
            Err(PostCaptureError::Ui(UiError::Tauri {
                operation: "open_editor"
            }))
        );
        assert_eq!(rig.post.editors.get(EditorId(1)), None);
        assert_eq!(rig.held(shot.id), [false, false, true]);
        assert_eq!(rig.driver.ui.count(UiMethod::HideQuickCardView), 0);
        assert!(rig.card_is_open(shot.id));
        assert!(rig.toast_keys().is_empty());

        rig.driver.ui.set_fail(UiMethod::OpenEditor, false);
        assert_eq!(rig.service.card_action(shot.id, CardAction::Edit), Ok(None));
        assert_eq!(rig.held(shot.id), [true, true, false]);
    }

    #[test]
    fn two_edits_of_two_captures_open_two_editors() {
        let rig = rig();
        for expected in [EditorId(1), EditorId(2)] {
            let shot = rig.shown_card();
            rig.service.card_action(shot.id, CardAction::Edit).unwrap();
            assert_eq!(rig.post.editors.get(expected).unwrap().shot, shot.id);
        }
        assert_eq!(rig.driver.ui.count(UiMethod::OpenEditor), 2);
        assert_eq!(rig.driver.shots.len(), 2);
    }

    #[test]
    fn an_edit_of_a_shot_that_has_an_editor_focuses_it_and_dismisses_the_card() {
        let rig = rig();
        let (shot, entry) = rig.editing();
        assert_eq!(
            rig.service.edit(&shot),
            Ok(EditOutcome::FocusedSame(entry.id))
        );
        assert_eq!(
            rig.editor_calls().last(),
            Some(&UiCall::FocusEditor { id: entry.id })
        );
        assert_eq!(rig.driver.ui.count(UiMethod::OpenEditor), 1);
        assert_eq!(rig.held(shot.id), [true, true, false]);
    }

    #[test]
    fn the_card_of_a_shot_that_has_an_editor_focuses_it_and_is_dismissed() {
        let rig = rig();
        let shot = rig.shown_card();
        let id = match rig.service.edit(&shot) {
            Ok(EditOutcome::Created(id)) => id,
            other => panic!("expected a new editor, got {other:?}"),
        };
        assert_eq!(rig.held(shot.id), [true, true, true]);
        assert_eq!(rig.service.card_action(shot.id, CardAction::Edit), Ok(None));
        assert_eq!(rig.editor_calls().last(), Some(&UiCall::FocusEditor { id }));
        assert_eq!(rig.driver.ui.count(UiMethod::OpenEditor), 1);
        assert_eq!(rig.held(shot.id), [true, true, false]);
        assert!(!rig.card_is_open(shot.id));
    }

    #[test]
    fn fifth_editor_focuses_the_oldest_clean_editor_and_keeps_the_card() {
        let rig = rig();
        let ids: Vec<EditorId> = (0..4).map(|_| rig.edited()).collect();
        assert!(rig.post.editors.set_dirty(ids[0], 1, true));
        let shot = rig.shown_card();
        assert_eq!(
            rig.service.card_action(shot.id, CardAction::Edit),
            Err(PostCaptureError::EditorLimit)
        );
        assert_eq!(
            rig.editor_calls().last(),
            Some(&UiCall::FocusEditor { id: ids[1] })
        );
        assert_eq!(rig.driver.ui.count(UiMethod::OpenEditor), 4);
        assert_eq!(rig.toast_keys(), [ToastKey::TooManyEditors]);
        assert_eq!(rig.held(shot.id), [false, false, true]);
        assert_eq!(rig.driver.ui.count(UiMethod::HideQuickCardView), 0);
        assert!(rig.card_is_open(shot.id));
    }

    #[test]
    fn fifth_editor_is_refused_when_every_editor_is_dirty() {
        let rig = rig();
        for _ in 0..4 {
            let id = rig.edited();
            assert!(rig.post.editors.set_dirty(id, 1, true));
        }
        let shot = rig.shown_card();
        assert_eq!(
            rig.service.card_action(shot.id, CardAction::Edit),
            Err(PostCaptureError::EditorLimit)
        );
        assert_eq!(rig.driver.ui.count(UiMethod::FocusEditor), 0);
        assert_eq!(rig.driver.ui.count(UiMethod::OpenEditor), 4);
        assert_eq!(rig.toast_keys(), [ToastKey::TooManyEditors]);
        assert_eq!(rig.held(shot.id), [false, false, true]);
        assert!(rig.card_is_open(shot.id));
        assert_eq!(rig.post.editors.get(EditorId(5)), None);
    }

    #[test]
    fn close_frees_shot() {
        let rig = rig();
        let (shot, entry) = rig.editing();
        assert_eq!(rig.driver.shots.len(), 1);
        rig.service.editor_closed(entry.id);
        assert_eq!(rig.driver.shots.len(), 0);
        assert!(rig.driver.shots.get(shot.id).is_none());
        assert_eq!(rig.post.editors.get(entry.id), None);
        rig.service.editor_closed(entry.id);
    }

    #[test]
    fn a_painted_editor_drops_the_loading_hold_and_the_raw_pixels() {
        let rig = rig();
        let (shot, entry) = rig.editing();
        let printed = |rig: &Rig| format!("{:?}", rig.driver.shots.get(shot.id).unwrap());
        assert!(printed(&rig).contains("rgba_len: 8"), "{}", printed(&rig));
        assert!(rig.service.editor_painted(entry.id));
        assert_eq!(rig.held(shot.id), [true, false, false]);
        assert!(printed(&rig).contains("rgba_len: 0"), "{}", printed(&rig));
        let stored = rig.driver.shots.get(shot.id).unwrap();
        assert_eq!(stored.pixels().unwrap(), &[10; 8][..]);
        assert!(!rig.service.editor_painted(EditorId(9)));
    }

    #[test]
    fn an_unsaved_editor_is_titled_with_the_next_file_name_without_using_the_counter() {
        let rig = rig();
        rig.pattern("n{n}");
        let (_, entry) = rig.editing();
        assert_eq!(entry.title, "n1.png");
        assert_eq!(entry.saved, None);
        assert_eq!(rig.save_counter(), 0);
    }

    #[test]
    fn editor_save_leaves_recent_saved_unchanged() {
        let rig = rig();
        rig.pattern("n{n}");
        let (source, entry) = rig.editing();
        assert!(rig.post.editors.set_dirty(entry.id, 4, true));
        let export = rig
            .service
            .export_shot(&entry, &export_meta(4, false), vec![20; 8])
            .unwrap();
        assert_eq!(
            export.source,
            ShotSource::EditorExport {
                editor: entry.id,
                revision: 4,
                then_close: false
            }
        );
        assert_ne!(export.id, source.id);
        assert_eq!((export.width, export.height), (2, 1));
        assert_eq!(export.source_app, source.source_app);
        assert_eq!(export.monitor, source.monitor);
        assert!(rig.driver.shots.is_held_by(export.id, ShotHolder::Pipeline));

        let saved = rig
            .service
            .save_export(&export, SaveTarget::Configured)
            .unwrap();
        assert_eq!(
            saved,
            EditorSaved {
                editor: entry.id,
                revision: 4,
                file_name: "n1.png".to_owned(),
                clean: true,
                close: true,
            }
        );
        assert_eq!(rig.save_counter(), 1);
        assert_eq!(rig.recent_saved(), None);
        assert_eq!(rig.driver.shots.saved(source.id), None);
        assert!(rig.driver.shots.get(export.id).is_none());
        assert!(rig.post.saved.calls().is_empty());
        let entry = rig.post.editors.get(entry.id).unwrap();
        assert!(!entry.dirty);
        assert_eq!(entry.title, "n1.png");
        let file = entry.saved.unwrap();
        assert_eq!(rig.post.fs.stamp(&file.path), Ok(file.stamp));
        assert_eq!(rig.driver.ui.count(UiMethod::CloseEditor), 0);
    }

    #[test]
    fn a_second_save_replaces_the_file_of_the_first() {
        let rig = rig();
        rig.pattern("n{n}");
        let (_, entry) = rig.editing();
        let save = |revision: u64, fill: u8| {
            let entry = rig.post.editors.get(entry.id).unwrap();
            assert!(rig.post.editors.set_dirty(entry.id, revision, true));
            let target = entry
                .saved
                .clone()
                .map_or(SaveTarget::Configured, SaveTarget::Original);
            let export = rig
                .service
                .export_shot(&entry, &export_meta(revision, false), vec![fill; 8])
                .unwrap();
            rig.service.save_export(&export, target).unwrap()
        };
        assert_eq!(save(1, 20).file_name, "n1.png");
        assert_eq!(save(2, 30).file_name, "n1.png");
        let folder = Path::new(mock::DEFAULT_FOLDER);
        assert_eq!(rig.post.fs.files_in(folder).len(), 1);
    }

    #[test]
    fn a_save_of_an_older_revision_leaves_the_editor_dirty() {
        let rig = rig();
        let (_, entry) = rig.editing();
        assert!(rig.post.editors.set_dirty(entry.id, 5, true));
        let export = rig
            .service
            .export_shot(&entry, &export_meta(4, true), vec![20; 8])
            .unwrap();
        let saved = rig
            .service
            .save_export(&export, SaveTarget::Configured)
            .unwrap();
        assert!(!saved.clean);
        assert!(saved.close);
        assert!(rig.post.editors.get(entry.id).unwrap().dirty);
    }

    #[test]
    fn close_after_save_off_closes_only_when_the_save_asks_for_it() {
        let rig = rig();
        let (_, entry) = rig.editing();
        let service = PostCaptureService::new(PostCaptureDeps {
            settings: settings_from(r#"{"version":1,"editor":{"closeAfterSave":false}}"#),
            ..rig.post.deps()
        });
        for (revision, then_close) in [(1, false), (2, true)] {
            let export = service
                .export_shot(&entry, &export_meta(revision, then_close), vec![20; 8])
                .unwrap();
            let saved = service
                .save_export(&export, SaveTarget::Configured)
                .unwrap();
            assert_eq!(saved.close, then_close);
        }
    }

    #[test]
    fn save_failure_keeps_editor_open() {
        let rig = rig();
        rig.pattern("n{n}");
        let (_, entry) = rig.editing();
        assert!(rig.post.editors.set_dirty(entry.id, 1, true));
        rig.block_default_folder(true);
        let export = rig
            .service
            .export_shot(&entry, &export_meta(1, false), vec![20; 8])
            .unwrap();
        assert_eq!(
            rig.service.save_export(&export, SaveTarget::Configured),
            Err(PostCaptureError::Save(SaveError::FolderUnavailable))
        );
        let spec = rig.toast_specs().pop().unwrap();
        assert_eq!(spec.key, ToastKey::SaveFailed);
        assert_eq!(
            spec.action,
            Some(ToastAction::ChooseFolder { shot: export.id })
        );
        assert!(rig.driver.shots.is_held_by(export.id, ShotHolder::Toast));
        assert!(!rig.driver.shots.is_held_by(export.id, ShotHolder::Pipeline));
        let stored = rig.post.editors.get(entry.id).unwrap();
        assert!(stored.dirty);
        assert_eq!(stored.saved, None);
        assert_eq!(rig.save_counter(), 0);
        assert_eq!(rig.driver.ui.count(UiMethod::CloseEditor), 0);
        assert!(rig.post.saved.calls().is_empty());

        let chosen = Path::new("/Users/me/Chosen");
        rig.post.fs.add_dir(chosen);
        rig.service
            .save_after_folder_change(export.id, chosen)
            .unwrap();
        assert_eq!(
            rig.post.saved.calls(),
            [EditorSaved {
                editor: entry.id,
                revision: 1,
                file_name: "n1.png".to_owned(),
                clean: true,
                close: true,
            }]
        );
        assert_eq!(rig.save_counter(), 1);
        assert!(!rig.post.editors.get(entry.id).unwrap().dirty);
        assert_eq!(rig.recent_saved(), None);
    }

    #[test]
    fn copying_an_export_writes_one_image_and_keeps_the_dirty_state() {
        let rig = rig();
        let (_, entry) = rig.editing();
        assert!(rig.post.editors.set_dirty(entry.id, 1, true));
        let before = rig.post.clipboard.writes().len();
        let export = rig
            .service
            .export_shot(&entry, &export_meta(1, false), vec![20; 8])
            .unwrap();
        rig.service.copy_shot(&export).unwrap();
        assert_eq!(rig.post.clipboard.writes().len(), before + 1);
        assert!(rig.driver.shots.get(export.id).is_none());
        assert!(rig.post.editors.get(entry.id).unwrap().dirty);
    }

    #[test]
    fn an_export_evicts_no_shot_and_a_bad_buffer_stores_nothing() {
        let rig = rig();
        let (_, entry) = rig.editing();
        let other = rig.shown_card();
        let stored = rig.driver.shots.len();
        assert_eq!(
            rig.service
                .export_shot(&entry, &export_meta(1, false), vec![20; 7])
                .map(|shot| shot.id),
            Err(PostCaptureError::Encode(ImageOpsError::BadBuffer {
                expected: 8,
                actual: 7
            }))
        );
        assert_eq!(rig.driver.shots.len(), stored);
        rig.service
            .export_shot(&entry, &export_meta(1, false), vec![20; 8])
            .unwrap();
        assert_eq!(rig.driver.shots.len(), stored + 1);
        assert!(rig.driver.shots.get(other.id).is_some());
    }

    #[test]
    fn load_recent_gives_the_editor_a_shot_with_its_saved_file() {
        let rig = rig();
        let shot = rig.shot_on(1);
        rig.service.run(&shot, FinishAction::Save, None);
        rig.service.card_action(shot.id, CardAction::Close).unwrap();
        assert_eq!(rig.driver.shots.len(), 0);
        let cards = rig.driver.ui.count(UiMethod::ShowQuickCard);

        let loaded = rig.service.load_recent(shot.id).unwrap();
        assert_eq!(loaded.source, ShotSource::Recent);
        assert_eq!(loaded.pixels().unwrap(), &[10; 8][..]);
        assert_eq!(loaded.scale.to_bits(), 2.0_f64.to_bits());
        assert_eq!(loaded.created_unix_ms, shot.created_unix_ms);
        assert_eq!(rig.held(shot.id), [false, true, false]);
        assert_eq!(rig.driver.shots.saved(shot.id), rig.recent_saved());
        assert_eq!(rig.driver.ui.count(UiMethod::ShowQuickCard), cards);

        assert_eq!(
            rig.service.edit(&loaded),
            Ok(EditOutcome::Created(EditorId(1)))
        );
        let entry = rig.post.editors.get(EditorId(1)).unwrap();
        let saved = rig.recent_saved().unwrap();
        assert_eq!(
            entry.title,
            saved.path.file_name().unwrap().to_string_lossy()
        );
        assert_eq!(entry.saved, Some(saved));

        let again = rig.service.load_recent(shot.id).unwrap();
        assert!(Arc::ptr_eq(&again, &rig.driver.shots.get(shot.id).unwrap()));
        assert_eq!(
            rig.service.edit(&again),
            Ok(EditOutcome::FocusedSame(EditorId(1)))
        );
        assert_eq!(
            rig.service.load_recent(ShotId(77)).map(|shot| shot.id),
            Err(PostCaptureError::Recents(RecentsError::Unknown { id: 77 }))
        );
    }

    #[test]
    fn a_recent_that_gets_no_editor_is_dropped_again() {
        let rig = rig();
        let shot = rig.shot_on(1);
        rig.service.run(&shot, FinishAction::Copy, None);
        assert_eq!(rig.driver.shots.len(), 0);
        for _ in 0..4 {
            let id = rig.edited();
            assert!(rig.post.editors.set_dirty(id, 1, true));
        }
        let loaded = rig.service.load_recent(shot.id).unwrap();
        assert_eq!(rig.service.edit(&loaded), Ok(EditOutcome::LimitReached));
        assert!(rig.driver.shots.get(shot.id).is_none());
        assert_eq!(rig.toast_keys(), [ToastKey::TooManyEditors]);
    }

    const ITEM: ItemId = ItemId(21);

    fn history_picture(png: Vec<u8>, app: Option<&str>, scale: f64) -> HistoryPicture {
        HistoryPicture {
            id: ITEM,
            png,
            created_unix_ms: 1_234,
            source_app: app.map(|name| AppIdentity {
                pid: 0,
                name: name.to_owned(),
                app_id: None,
            }),
            scale,
        }
    }

    fn small_png() -> Vec<u8> {
        encode_png(&[10; 24], 3, 2, PngSpeed::Fast).unwrap()
    }

    #[test]
    fn a_history_picture_opens_with_its_size_scale_time_and_the_name_of_its_app() {
        for (app, scale, title) in [(Some("Notes"), 2.0, "x-Notes.png"), (None, 1.0, "x-.png")] {
            let rig = rig();
            rig.pattern("x-{app}");
            let picture = history_picture(small_png(), app, scale);
            assert_eq!(
                rig.service.edit_item(picture),
                Ok(EditOutcome::Created(EditorId(1)))
            );
            let shot = rig.driver.shots.from_item(ITEM).unwrap();
            assert_eq!(shot.source, ShotSource::History(ITEM));
            assert_eq!(shot.created_unix_ms, 1_234);
            assert_eq!(shot.pixels().unwrap(), &[10; 24][..]);
            assert_eq!(rig.held(shot.id), [true, true, false]);
            let entry = rig.post.editors.get(EditorId(1)).unwrap();
            assert_eq!((entry.size.width, entry.size.height), (3, 2));
            assert_eq!(entry.scale.to_bits(), scale.to_bits());
            assert_eq!(entry.title, title);
        }
    }

    #[test]
    fn a_history_picture_has_one_editor_until_that_is_closed() {
        let rig = rig();
        let edit = || {
            rig.service
                .edit_item(history_picture(small_png(), None, 1.0))
        };
        assert_eq!(edit(), Ok(EditOutcome::Created(EditorId(1))));
        rig.service.editor_painted(EditorId(1));
        assert_eq!(edit(), Ok(EditOutcome::FocusedSame(EditorId(1))));
        assert_eq!(rig.driver.shots.len(), 1);
        rig.service.editor_closed(EditorId(1));
        assert!(rig.driver.shots.is_empty());
        assert_eq!(edit(), Ok(EditOutcome::Created(EditorId(2))));
    }

    #[test]
    fn two_calls_at_once_open_one_editor_for_a_history_picture() {
        const SIDE: u32 = 1_000;
        let rig = rig();
        let rgba = vec![10; (SIDE * SIDE * 4) as usize];
        let png = encode_png(&rgba, SIDE, SIDE, PngSpeed::Fast).unwrap();
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|threads| {
            for _ in 0..2 {
                threads.spawn(|| {
                    let picture = history_picture(png.clone(), None, 1.0);
                    start.wait();
                    rig.service.edit_item(picture).unwrap();
                });
            }
        });
        assert_eq!(rig.driver.ui.count(UiMethod::OpenEditor), 1);
        assert_eq!(rig.driver.ui.count(UiMethod::FocusEditor), 1);
        assert_eq!(rig.driver.shots.len(), 1);
    }

    #[test]
    fn a_history_picture_that_gets_no_editor_is_not_kept() {
        let rig = rig();
        let broken = history_picture(PNG_SIGNATURE.to_vec(), None, 1.0);
        assert!(matches!(
            rig.service.edit_item(broken),
            Err(PostCaptureError::Encode(_))
        ));
        assert!(rig.driver.shots.is_empty());
        assert!(rig.editor_calls().is_empty());

        for _ in 0..4 {
            let id = rig.edited();
            assert!(rig.post.editors.set_dirty(id, 1, true));
        }
        let fifth = history_picture(small_png(), None, 1.0);
        assert_eq!(rig.service.edit_item(fifth), Ok(EditOutcome::LimitReached));
        assert!(rig.driver.shots.from_item(ITEM).is_none());
        assert_eq!(rig.toast_keys(), [ToastKey::TooManyEditors]);
    }

    #[test]
    fn a_printed_history_picture_names_no_app_and_shows_no_bytes() {
        let picture = history_picture(vec![7, 7, 7], Some("SENTINEL"), 1.0);
        assert_eq!(
            format!("{picture:?}"),
            "HistoryPicture { id: ItemId(21), png_len: 3, .. }"
        );
    }

    #[test]
    fn an_edit_of_a_shot_that_left_the_store_opens_nothing() {
        let rig = rig();
        let shot = rig.shot();
        rig.driver.shots.release(shot.id, ShotHolder::Pipeline);
        assert_eq!(
            rig.service.edit(&shot),
            Err(PostCaptureError::UnknownShot { id: shot.id.0 })
        );
        assert_eq!(rig.post.editors.get(EditorId(1)), None);
        assert_eq!(rig.driver.ui.count(UiMethod::OpenEditor), 0);
    }

    #[test]
    fn a_finished_capture_knows_its_place_on_the_desktop() {
        let rig = rig();
        let place = |monitor: u32| {
            let finished = FinishMeta {
                rect: phys(3, 1, 2, 1),
                ..meta(monitor, FinishAction::Done)
            };
            rig.service
                .build_shot(&finished, vec![10; 8], None)
                .unwrap()
                .place
        };
        assert_eq!(place(1), Some(logical(1.5, 0.5, 1.0, 0.5)));
        assert_eq!(place(2), Some(logical(7.0, 1.0, 2.0, 1.0)));
        assert_eq!(place(9), None);
    }

    #[test]
    fn a_direct_capture_knows_its_place_on_the_desktop() {
        let rig = rig();
        let mut left = monitor(1, -4.0, 4.0, 3.0, 2.0);
        left.logical.y = -3.0;
        let capture = direct(left, phys(2, 1, 3, 2), ShotSource::Window);
        assert_eq!(rig.service.deliver(capture), Ok(()));
        assert_eq!(
            rig.driver.shots.get(ShotId(1)).unwrap().place,
            Some(logical(-3.0, -2.5, 1.5, 1.0))
        );
    }

    fn logical(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
        LogicalRect {
            x,
            y,
            width,
            height,
        }
    }

    impl Rig {
        fn pin_calls(&self) -> Vec<UiCall> {
            self.driver
                .ui
                .calls()
                .into_iter()
                .filter(|call| matches!(call.method(), UiMethod::OpenPin | UiMethod::ClosePin))
                .collect()
        }

        fn pin_holds(&self, shot: ShotId) -> [bool; 3] {
            [ShotHolder::Pin, ShotHolder::Card, ShotHolder::Pipeline]
                .map(|holder| self.driver.shots.is_held_by(shot, holder))
        }

        fn fill_pins(&self) -> ShotId {
            let shot = self.shot();
            for _ in 0..12 {
                self.service.pin(&shot).unwrap();
            }
            self.driver.shots.release(shot.id, ShotHolder::Pipeline);
            shot.id
        }

        fn pinned(&self) -> (Arc<Shot>, PinId) {
            let shot = self.shot();
            let report = self.service.run(&shot, FinishAction::Pin, None);
            assert_eq!(report.errors, []);
            (shot, PinId(1))
        }

        fn saved_files(&self) -> Vec<PathBuf> {
            self.post.fs.files_in(Path::new(mock::DEFAULT_FOLDER))
        }
    }

    #[test]
    fn pinning_from_the_overlay_only_opens_the_pin_and_records_the_capture() {
        let rig = rig();
        rig.post.set_after(after(true, true, true));
        let shot = rig
            .service
            .build_shot(
                &FinishMeta {
                    rect: phys(3, 1, 2, 1),
                    ..meta(1, FinishAction::Pin)
                },
                vec![10; 8],
                Some(finder()),
            )
            .unwrap();
        let report = rig.service.run(&shot, FinishAction::Pin, None);
        assert_eq!(report.errors, []);
        assert!(!report.copied && report.saved.is_none() && !report.card_shown);
        assert_eq!(
            rig.pin_calls(),
            [UiCall::OpenPin {
                entry: PinEntry {
                    id: PinId(1),
                    shot: shot.id,
                    base: shot.logical_size(),
                    frame: logical(1.5, 0.5, 1.0, 0.5),
                    monitor: monitor(1, 0.0, 4.0, 3.0, 2.0),
                    scale: 1.0,
                }
            }]
        );
        assert_eq!(
            rig.driver.ui.methods(),
            [UiMethod::OpenPin, UiMethod::RefreshTray]
        );
        assert_eq!(rig.post.clipboard.writes().len(), 0);
        assert_eq!(rig.post.sound.plays(), 0);
        assert!(rig.saved_files().is_empty());
        let recents: Vec<ShotId> = rig.post.recents.list().iter().map(|r| r.id).collect();
        assert_eq!(recents, [shot.id]);
        assert_eq!(rig.pin_holds(shot.id), [true, false, false]);
    }

    #[test]
    fn a_failed_pin_window_from_the_overlay_shows_a_toast_and_keeps_the_recent() {
        let rig = rig();
        rig.driver.ui.set_fail(UiMethod::OpenPin, true);
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Pin, None);
        assert_eq!(
            report.errors,
            [PostCaptureError::Ui(UiError::Tauri {
                operation: "open_pin"
            })]
        );
        assert_eq!(rig.toast_keys(), [ToastKey::CaptureFailed]);
        assert_eq!(rig.post.recents.list().len(), 1);
        assert!(rig.post.pins.is_empty());
        assert!(rig.driver.shots.is_empty());
    }

    #[test]
    fn the_thirteenth_pin_from_the_overlay_shows_the_limit_and_keeps_the_recent() {
        let rig = rig();
        rig.fill_pins();
        let shot = rig.shot();
        let report = rig.service.run(&shot, FinishAction::Pin, None);
        assert_eq!(report.errors, [PostCaptureError::PinLimit]);
        assert_eq!(rig.toast_keys(), [ToastKey::TooManyPins]);
        assert_eq!(rig.driver.ui.count(UiMethod::OpenPin), 12);
        assert_eq!(rig.post.recents.list().len(), 1);
        assert!(rig.driver.shots.get(shot.id).is_none());
    }

    #[test]
    fn pin_hold_before_card_release() {
        let rig = rig();
        let shot = rig.shown_card();
        let copies = rig.post.clipboard.writes().len();
        let shots = Arc::clone(&rig.driver.shots);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let id = shot.id;
        rig.driver.ui.set_hook(
            UiMethod::HideQuickCardView,
            Arc::new(move || {
                let holds =
                    [ShotHolder::Pin, ShotHolder::Card].map(|holder| shots.is_held_by(id, holder));
                sink.lock().unwrap().push(holds);
            }),
        );
        assert_eq!(rig.service.card_action(shot.id, CardAction::Pin), Ok(None));
        assert_eq!(*seen.lock().unwrap(), [[true, true]]);
        assert_eq!(rig.pin_holds(shot.id), [true, false, false]);
        let methods = rig.driver.ui.methods();
        let position = |method| methods.iter().position(|m| *m == method).unwrap();
        assert!(position(UiMethod::OpenPin) < position(UiMethod::HideQuickCardView));
        assert!(!rig.card_is_open(shot.id));
        assert_eq!(rig.post.clipboard.writes().len(), copies);
        assert!(rig.saved_files().is_empty());
        assert!(rig.driver.app_info.reactivated().is_empty());
        assert_eq!(rig.post.pins.get(PinId(1)).map(|pin| pin.shot), Some(id));
    }

    #[test]
    fn failed_pin_window_keeps_card() {
        let rig = rig();
        let shot = rig.shown_card();
        rig.driver.ui.set_fail(UiMethod::OpenPin, true);
        assert_eq!(
            rig.service.card_action(shot.id, CardAction::Pin),
            Err(PostCaptureError::Ui(UiError::Tauri {
                operation: "open_pin"
            }))
        );
        assert!(rig.post.pins.is_empty());
        assert_eq!(rig.pin_holds(shot.id), [false, true, false]);
        assert_eq!(rig.driver.ui.count(UiMethod::HideQuickCardView), 0);
        assert!(rig.card_is_open(shot.id));
        assert!(rig.toast_keys().is_empty());
    }

    #[test]
    fn the_thirteenth_pin_from_the_card_shows_the_limit_and_keeps_the_card() {
        let rig = rig();
        let pinned = rig.fill_pins();
        let shot = rig.shown_card();
        assert_eq!(
            rig.service.card_action(shot.id, CardAction::Pin),
            Err(PostCaptureError::PinLimit)
        );
        assert_eq!(rig.toast_keys(), [ToastKey::TooManyPins]);
        assert_eq!(rig.driver.ui.count(UiMethod::OpenPin), 12);
        assert_eq!(rig.pin_holds(shot.id), [false, true, false]);
        assert!(rig.card_is_open(shot.id));

        rig.service.pin_closed(PinId(4));
        assert_eq!(rig.pin_holds(pinned), [true, false, false]);
        assert_eq!(rig.service.card_action(shot.id, CardAction::Pin), Ok(None));
    }

    #[test]
    fn a_pin_of_a_shot_that_left_the_store_opens_nothing() {
        let rig = rig();
        let shot = rig.shot();
        rig.driver.shots.release(shot.id, ShotHolder::Pipeline);
        assert_eq!(
            rig.service.pin(&shot),
            Err(PostCaptureError::UnknownShot { id: shot.id.0 })
        );
        assert_eq!(rig.pin_calls(), []);
        assert_eq!(rig.toast_keys(), []);
    }

    #[test]
    fn a_pin_without_a_place_is_centred_on_the_work_area_under_the_cursor() {
        let mut second = monitor(2, 4.0, 5.0, 3.0, 1.0);
        second.work_area = Some(logical(4.0, 1.0, 5.0, 2.0));
        let rig = rig_with(vec![monitor(1, 0.0, 4.0, 3.0, 2.0), second]);
        let recorded = rig.shot();
        rig.service.run(&recorded, FinishAction::Copy, None);
        rig.driver.ui.set_cursor_monitor(Some(MonitorId(2)));
        let shot = rig.service.load_recent(recorded.id).unwrap();
        let id = rig.service.pin(&shot).unwrap();
        assert_eq!(
            rig.post.pins.get(id).map(|pin| pin.frame),
            Some(logical(5.5, 1.5, 2.0, 1.0))
        );
    }

    #[test]
    fn a_pin_of_a_capture_from_a_display_that_is_gone_is_centred_on_one_that_is_there() {
        let first = monitor(1, 0.0, 400.0, 300.0, 1.0);
        let rig = rig_with(vec![first.clone(), monitor(2, 400.0, 500.0, 300.0, 1.0)]);
        let meta = FinishMeta {
            width: 100,
            height: 50,
            rect: phys(10, 20, 100, 50),
            ..meta(2, FinishAction::Pin)
        };
        let shot = rig
            .service
            .build_shot(&meta, vec![10; 100 * 50 * 4], None)
            .unwrap();
        let pinned_at = || {
            let id = rig.service.pin(&shot).unwrap();
            rig.post.pins.get(id).map(|pin| pin.frame)
        };
        assert_eq!(pinned_at(), Some(logical(410.0, 20.0, 100.0, 50.0)));
        rig.service.deps.layout.set(layout_of(vec![first]));
        assert_eq!(pinned_at(), Some(logical(150.0, 125.0, 100.0, 50.0)));
    }

    #[test]
    fn closing_a_pin_frees_its_capture() {
        let rig = rig();
        let (shot, id) = rig.pinned();
        assert_eq!(rig.service.pinned_shot(id).map(|s| s.id), Ok(shot.id));
        rig.service.pin_closed(id);
        assert!(rig.driver.shots.is_empty());
        let gone = PostCaptureError::UnknownPin { id: id.0 };
        assert_eq!(rig.service.pinned_shot(id).map(|s| s.id), Err(gone.clone()));
        assert_eq!(rig.service.copy_pin(id), Err(gone.clone()));
        assert_eq!(rig.service.save_pin(id).map(|_| ()), Err(gone));
        assert!(rig.post.clipboard.writes().is_empty());
        assert!(rig.saved_files().is_empty());
    }

    #[test]
    fn a_pin_copies_its_own_image_once() {
        let rig = rig();
        let (shot, id) = rig.pinned();
        assert_eq!(rig.service.copy_pin(id), Ok(()));
        let writes = rig.post.clipboard.writes();
        assert_eq!(writes.len(), 1);
        assert_eq!(
            writes[0].entries[0],
            (ClipboardFormat::Png, shot.png().to_vec())
        );
        assert_eq!(rig.pin_holds(shot.id), [true, false, false]);
        assert!(rig.driver.app_info.reactivated().is_empty());
    }

    #[test]
    fn a_pin_saves_its_image_to_the_save_folder_and_leaves_the_setting() {
        let rig = rig();
        let (shot, id) = rig.pinned();
        let settings = rig.post.settings.get();
        let saved = rig.service.save_pin(id).unwrap();
        assert_eq!(rig.post.settings.get(), settings);
        assert_eq!(rig.saved_files(), [saved.path().to_owned()]);
        assert_eq!(
            rig.driver.shots.saved(shot.id).as_ref(),
            Some(saved.saved_file())
        );
        assert_eq!(rig.pin_holds(shot.id), [true, false, false]);
        assert!(rig.post.clipboard.writes().is_empty());
    }

    #[test]
    fn a_failed_save_of_a_pin_can_be_finished_after_the_pin_is_closed() {
        let rig = rig();
        let (shot, id) = rig.pinned();
        rig.block_default_folder(true);
        assert_eq!(
            rig.service.save_pin(id).map(|_| ()),
            Err(PostCaptureError::Save(SaveError::FolderUnavailable))
        );
        assert_eq!(rig.toast_keys(), [ToastKey::SaveFailed]);
        rig.service.pin_closed(id);
        let chosen = Path::new("/Users/me/Elsewhere");
        rig.post.fs.add_dir(chosen);
        assert!(
            rig.service
                .save_after_folder_change(shot.id, chosen)
                .is_ok()
        );
        assert_eq!(rig.post.fs.files_in(chosen).len(), 1);
    }

    #[test]
    fn an_action_of_a_pin_holds_the_pipeline_only_when_it_is_free() {
        for running in [false, true] {
            let rig = rig();
            let (shot, id) = rig.pinned();
            if running {
                rig.driver.shots.hold(shot.id, ShotHolder::Pipeline);
            }
            rig.post
                .clipboard
                .set_fail(Some(ClipboardError::Unavailable));
            let shots = Arc::clone(&rig.driver.shots);
            let during = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&during);
            let shot_id = shot.id;
            rig.driver.ui.set_hook(
                UiMethod::Toast,
                Arc::new(move || {
                    let held = shots.is_held_by(shot_id, ShotHolder::Pipeline);
                    sink.lock().unwrap().push(held);
                }),
            );
            assert_eq!(
                rig.service.copy_pin(id),
                Err(PostCaptureError::Clipboard(ClipboardError::Unavailable))
            );
            assert_eq!(*during.lock().unwrap(), [true]);
            assert_eq!(rig.pin_holds(shot.id), [true, false, running]);
            assert_eq!(rig.toast_keys(), [ToastKey::ClipboardFailed]);
        }
    }

    #[test]
    fn a_pin_action_without_its_own_error_text_shows_the_general_toast() {
        let rig = rig();
        let (_, id) = rig.pinned();
        rig.service.report_pin_failure(id);
        let toasts: Vec<_> = rig
            .driver
            .ui
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                UiCall::Toast { spec, monitor } => Some((spec.key, monitor)),
                _ => None,
            })
            .collect();
        assert_eq!(toasts, [(ToastKey::ActionFailed, Some(MonitorId(2)))]);
    }

    fn after(copy: bool, card: bool, sound: bool) -> AfterCapture {
        AfterCapture {
            copy_to_clipboard: copy,
            show_quick_card: card,
            play_sound: sound,
            shutter_effect: true,
        }
    }

    #[test]
    fn a_pin_is_neither_copied_nor_saved_nor_shown_on_the_card_whatever_the_settings_say() {
        for bits in 0..8 {
            let settings = after(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            assert_eq!(
                plan(FinishAction::Pin, &settings),
                [
                    PostStep::OpenPin,
                    PostStep::RecordRecent,
                    PostStep::RefreshTray,
                    PostStep::RecordHistory
                ],
                "{settings:?}"
            );
        }
    }

    #[test]
    fn text_capture_has_no_post_capture_step_whatever_the_settings_say() {
        for bits in 0..8 {
            let settings = after(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            assert_eq!(plan(FinishAction::Ocr, &settings), [], "{settings:?}");
        }
    }

    #[test]
    fn plan_orders_steps_per_action() {
        use PostStep::*;
        assert_eq!(
            plan(FinishAction::Done, &after(true, true, true)),
            [
                CopyToClipboard,
                ShowQuickCard,
                RecordRecent,
                RefreshTray,
                RecordHistory
            ]
        );
        assert_eq!(
            plan(FinishAction::Done, &after(false, false, false)),
            [RecordRecent, RefreshTray, RecordHistory]
        );
        assert_eq!(
            plan(FinishAction::Copy, &after(false, true, true)),
            [CopyToClipboard, RecordRecent, RefreshTray, RecordHistory]
        );
        assert_eq!(
            plan(FinishAction::Save, &after(true, true, true)),
            [
                SaveToDisk,
                ShowQuickCard,
                RecordRecent,
                RefreshTray,
                RecordHistory
            ]
        );
        assert_eq!(
            plan(FinishAction::Save, &after(true, false, true)),
            [SaveToDisk, RecordRecent, RefreshTray, RecordHistory]
        );
    }
}
