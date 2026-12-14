use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use glintshot_core::history::{HistoryService, HistorySink, HistoryState};
use glintshot_core::ui_port::ScheduledEvent;
use tauri::{AppHandle, Manager, Runtime};

use crate::app_state::AppState;
use crate::dto::HistoryStateView;
use crate::events::{EventName, emit_to};
use crate::scheduler::run_blocking;
use crate::shelf_window::SHELF_LABEL;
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
    let has_settings = app.get_webview_window(SETTINGS_LABEL).is_some();
    let has_shelf = app
        .try_state::<Arc<WindowManager<R>>>()
        .is_some_and(|windows| windows.shelf_visible());
    let view = HistoryStateView::from(state);
    for (label, is_open) in [(SETTINGS_LABEL, has_settings), (SHELF_LABEL, has_shelf)] {
        if is_open && let Err(error) = emit_to(app, label, EventName::HistoryChanged, &view) {
            tracing::warn!(code = "history_state_lost", label, error = %error);
        }
    }
}

pub fn start(state: &AppState) {
    if let Err(error) = state.history.start() {
        tracing::warn!(code = "history_start_failed", error = %error);
    }
    schedule_cleanup(state);
    let history = Arc::clone(&state.history);
    run_blocking("history_cleanup", move || history.cleanup());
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

pub fn stop(history: &Arc<HistoryService>) {
    let history = Arc::clone(history);
    let (done, stopped) = mpsc::channel::<()>();
    let spawned = thread::Builder::new()
        .name(STOP_THREAD.to_owned())
        .spawn(move || {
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
