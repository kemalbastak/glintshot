use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use glintshot_core::history::{
    HistorySink, HistoryState, ItemId, PictureFailed, PictureIndexer, PictureLanguages,
    PictureReader, ShelfService,
};
use glintshot_core::redact::Redacted;
use glintshot_core::ui_port::ScheduledEvent;
use glintshot_platform::ocr::ChildReader;
use tauri::{AppHandle, Manager, Runtime};

use crate::app_state::AppState;
use crate::dto::{HistoryStateView, HistoryTextEvent};
use crate::events::{EventName, emit_to};
use crate::scheduler::run_blocking;
use crate::window_manager::{SETTINGS_LABEL, WindowManager};

const CLEANUP_EVERY_MS: u64 = 3_600_000;
const EVENT_GAP: Duration = Duration::from_millis(100);
const STOP_LIMIT: Duration = Duration::from_millis(500);
const STOP_THREAD: &str = "history-stop";

#[derive(Debug, Default)]
struct Pending {
    latest: Option<HistoryState>,
    is_sending: bool,
}

impl Pending {
    fn offer(&mut self, state: HistoryState) -> bool {
        self.latest = Some(state);
        !std::mem::replace(&mut self.is_sending, true)
    }

    fn take(&mut self) -> Option<HistoryState> {
        let latest = self.latest.take();
        self.is_sending = latest.is_some();
        latest
    }
}

pub struct HistoryEvents<R: Runtime> {
    app: AppHandle<R>,
    pending: Arc<Mutex<Pending>>,
}

impl<R: Runtime> HistoryEvents<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self {
            app,
            pending: Arc::default(),
        }
    }
}

impl<R: Runtime> HistorySink for HistoryEvents<R> {
    fn changed(&self, state: &HistoryState) {
        let is_idle = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .offer(*state);
        if is_idle {
            let (app, pending) = (self.app.clone(), Arc::clone(&self.pending));
            tauri::async_runtime::spawn(send_pending(app, pending));
        }
    }

    fn text_read(&self, id: ItemId) {
        let shelf = self
            .app
            .try_state::<Arc<WindowManager<R>>>()
            .and_then(|windows| windows.visible_shelf());
        if let Some(label) = shelf
            && let Err(error) = emit_to(
                &self.app,
                label,
                EventName::HistoryText,
                &HistoryTextEvent { id: id.0 },
            )
        {
            tracing::warn!(code = "history_text_lost", label, error = %error);
        }
    }
}

async fn send_pending<R: Runtime>(app: AppHandle<R>, pending: Arc<Mutex<Pending>>) {
    let next = || {
        pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    };
    while let Some(state) = next() {
        tell_windows(&app, &state);
        tokio::time::sleep(EVENT_GAP).await;
    }
}

fn tell_windows<R: Runtime>(app: &AppHandle<R>, state: &HistoryState) {
    let settings = app
        .get_webview_window(SETTINGS_LABEL)
        .map(|_| SETTINGS_LABEL);
    let shelf = app
        .try_state::<Arc<WindowManager<R>>>()
        .and_then(|windows| windows.visible_shelf());
    let view = HistoryStateView::from(state);
    for label in [settings, shelf].into_iter().flatten() {
        if let Err(error) = emit_to(app, label, EventName::HistoryChanged, &view) {
            tracing::warn!(code = "history_state_lost", label, error = %error);
        }
    }
}

#[derive(Debug, Default)]
pub struct PictureSlot(OnceLock<Weak<PictureIndexer>>);

impl PictureSlot {
    pub fn fill(&self, pictures: &Arc<PictureIndexer>) {
        if self.0.set(Arc::downgrade(pictures)).is_err() {
            tracing::warn!(code = "pictures_started_twice");
        }
    }

    pub fn wake(&self) {
        if let Some(pictures) = self.0.get().and_then(Weak::upgrade) {
            pictures.wake();
        }
    }
}

#[derive(Default)]
pub struct ShelfSlot(OnceLock<Weak<ShelfService>>);

impl ShelfSlot {
    pub fn fill(&self, shelf: &Arc<ShelfService>) {
        if self.0.set(Arc::downgrade(shelf)).is_err() {
            tracing::warn!(code = "shelf_started_twice");
        }
    }

    fn drop_gone(&self) {
        if let Some(shelf) = self.0.get().and_then(Weak::upgrade) {
            shelf.drop_gone();
        }
    }
}

pub struct WakingSink {
    pub sink: Arc<dyn HistorySink>,
    pub pictures: Arc<PictureSlot>,
    pub shelf: Arc<ShelfSlot>,
}

impl HistorySink for WakingSink {
    fn changed(&self, state: &HistoryState) {
        self.shelf.drop_gone();
        self.sink.changed(state);
        self.pictures.wake();
    }

    fn text_read(&self, id: ItemId) {
        self.sink.text_read(id);
    }
}

#[derive(Debug)]
struct NoReader(PictureFailed);

impl PictureReader for NoReader {
    fn read(
        &self,
        _png: &[u8],
        _languages: &PictureLanguages,
        _go_on: &dyn Fn() -> bool,
    ) -> Result<Option<Redacted<String>>, PictureFailed> {
        Err(self.0)
    }
}

pub fn picture_reader() -> Arc<dyn PictureReader> {
    match ChildReader::current() {
        Ok(reader) => Arc::new(reader),
        Err(reason) => Arc::new(NoReader(reason)),
    }
}

pub fn start(state: &AppState) {
    if let Err(error) = state.history.start() {
        tracing::warn!(code = "history_start_failed", error = %error);
    }
    schedule_cleanup(state);
    let history = Arc::clone(&state.history);
    run_blocking("history_cleanup", move || history.cleanup());
    state.picture_slot.fill(&state.pictures);
    state.pictures.wake();
}

pub fn cleanup_due(state: &AppState) {
    schedule_cleanup(state);
    state.history.cleanup();
}

fn schedule_cleanup(state: &AppState) {
    state
        .scheduler
        .schedule(CLEANUP_EVERY_MS, ScheduledEvent::HistoryCleanup);
}

pub fn stop(state: &AppState) {
    let (pictures, history) = (Arc::clone(&state.pictures), Arc::clone(&state.history));
    let (done, stopped) = mpsc::channel::<()>();
    let spawned = thread::Builder::new()
        .name(STOP_THREAD.to_owned())
        .spawn(move || {
            pictures.stop();
            history.stop();
            drop(done);
        });
    if let Err(error) = spawned {
        tracing::warn!(code = "history_stop_failed", error = %error);
        return;
    }
    if stopped.recv_timeout(STOP_LIMIT) == Err(RecvTimeoutError::Timeout) {
        tracing::warn!(code = "history_stop_slow");
    }
}
