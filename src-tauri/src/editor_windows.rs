use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use glintshot_core::editor::{CloseChoice, CloseDecision, PromptGuard};
use glintshot_core::geometry::{LogicalRect, LogicalSize};
use glintshot_core::post_capture::{EditOutcome, EditorSaved, SavedSink};
use glintshot_core::shots::{EditorId, Shot};
use tauri::{AppHandle, CloseRequestApi, Manager, Runtime};

use crate::commands::app_state;
use crate::dto::{EditorSaveRequestedEvent, EditorSavedEvent};
use crate::error::{CommandError, ErrorCode};
use crate::events::{EventName, emit_to};
use crate::scheduler::run_blocking;
use crate::window_manager::sync_dock;
use crate::{dialogs, managed_state};

pub const EDITOR_PREFIX: &str = "editor-";
pub const EDITOR_MIN_SIZE: LogicalSize = LogicalSize {
    width: 760.0,
    height: 480.0,
};
const BARS_HEIGHT: f64 = 112.0;
const WORK_AREA_SHARE: f64 = 0.9;
const MAX_ID_DIGITS: usize = 10;

pub fn editor_label(id: EditorId) -> String {
    format!("{EDITOR_PREFIX}{}", id.0)
}

pub fn editor_id(label: &str) -> Option<EditorId> {
    label
        .strip_prefix(EDITOR_PREFIX)
        .filter(|id| {
            !id.is_empty() && id.len() <= MAX_ID_DIGITS && id.bytes().all(|b| b.is_ascii_digit())
        })
        .and_then(|id| id.parse().ok())
        .map(EditorId)
        .filter(|id| editor_label(*id) == label)
}

pub fn editor_window_size(
    image: LogicalSize,
    work_area: Option<LogicalRect>,
) -> (LogicalSize, LogicalSize) {
    let wanted = LogicalSize {
        width: image.width.max(EDITOR_MIN_SIZE.width),
        height: (image.height + BARS_HEIGHT).max(EDITOR_MIN_SIZE.height),
    };
    let Some(area) = work_area else {
        return (wanted, EDITOR_MIN_SIZE);
    };
    let fit = |size: LogicalSize| LogicalSize {
        width: size.width.min(area.width * WORK_AREA_SHARE),
        height: size.height.min(area.height * WORK_AREA_SHARE),
    };
    (fit(wanted), fit(EDITOR_MIN_SIZE))
}

#[derive(Debug)]
pub struct EditorPage {
    pub opened: Arc<AtomicBool>,
    pub reports: tokio::sync::Mutex<()>,
    pub created_ms: u64,
    exporting: AtomicBool,
}

#[derive(Debug)]
pub struct ExportSlot(Arc<EditorPage>);

impl Drop for ExportSlot {
    fn drop(&mut self) {
        self.0.exporting.store(false, Ordering::SeqCst);
    }
}

impl EditorPage {
    fn new(created_ms: u64) -> Self {
        Self {
            opened: Arc::new(AtomicBool::new(false)),
            reports: tokio::sync::Mutex::new(()),
            created_ms,
            exporting: AtomicBool::new(false),
        }
    }

    pub fn begin_export(self: &Arc<Self>) -> Option<ExportSlot> {
        if self.exporting.swap(true, Ordering::SeqCst) {
            None
        } else {
            Some(ExportSlot(Arc::clone(self)))
        }
    }

    pub async fn reports_settled(&self) {
        drop(self.reports.lock().await);
    }
}

#[derive(Debug, Default)]
pub struct EditorPages {
    pages: Mutex<HashMap<EditorId, Arc<EditorPage>>>,
}

impl EditorPages {
    pub fn page(&self, id: EditorId, now_ms: u64) -> Arc<EditorPage> {
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(
            pages
                .entry(id)
                .or_insert_with(|| Arc::new(EditorPage::new(now_ms))),
        )
    }

    pub fn remove(&self, id: EditorId) {
        self.pages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorOpened {
    Created(EditorId),
    FocusedSame(EditorId),
}

pub fn open_from<R: Runtime>(
    app: &AppHandle<R>,
    shot: Arc<Shot>,
) -> Result<EditorOpened, CommandError> {
    match app_state(app)?.post.edit(&shot)? {
        EditOutcome::Created(id) => Ok(EditorOpened::Created(id)),
        EditOutcome::FocusedSame(id) => Ok(EditorOpened::FocusedSame(id)),
        EditOutcome::LimitReached => Err(CommandError::new(ErrorCode::LimitReached)),
    }
}

pub fn retitle<R: Runtime>(app: &AppHandle<R>, id: EditorId) {
    let Some(entry) = managed_state(app).and_then(|state| state.editors.get(id)) else {
        return;
    };
    if let Some(window) = app.get_webview_window(&editor_label(id))
        && let Err(error) = window.set_title(&entry.title)
    {
        tracing::warn!(code = "editor_title_failed", editor = id.0, error = %error);
    }
}

pub fn prompt_close<R: Runtime>(app: &AppHandle<R>, id: EditorId, guard: PromptGuard) {
    let (Some(state), Some(dialogs)) = (managed_state(app), dialogs::managed(app)) else {
        return;
    };
    let Some(entry) = state.editors.get(id) else {
        return;
    };
    let label = editor_label(id);
    let choice = dialogs.unsaved(&label, &entry.title);
    drop(guard);
    let done = match choice {
        CloseChoice::Save => emit_to(
            app,
            &label,
            EventName::EditorSaveRequested,
            &EditorSaveRequestedEvent { then_close: true },
        ),
        CloseChoice::Discard => state.ui.close_editor(id),
        CloseChoice::Cancel => Ok(()),
    };
    if let Err(error) = done {
        tracing::warn!(code = "editor_close_choice_failed", editor = id.0, error = %error);
    }
}

pub fn close<R: Runtime>(app: &AppHandle<R>, id: EditorId) -> Result<(), CommandError> {
    let state = app_state(app)?;
    match state.editors.request_close(id) {
        CloseDecision::Close => state.ui.close_editor(id).map_err(CommandError::from),
        CloseDecision::Busy => Ok(()),
        CloseDecision::Prompt(guard) => {
            prompt_close(app, id, guard);
            Ok(())
        }
    }
}

pub fn keeps_open<R: Runtime>(app: &AppHandle<R>, id: EditorId) -> bool {
    let Some(state) = managed_state(app) else {
        return false;
    };
    match state.editors.request_close(id) {
        CloseDecision::Close => false,
        CloseDecision::Busy => true,
        CloseDecision::Prompt(guard) => {
            let app = app.clone();
            run_blocking("editor_close_prompt", move || {
                prompt_close(&app, id, guard);
            });
            true
        }
    }
}

pub fn on_close_requested<R: Runtime>(app: &AppHandle<R>, id: EditorId, api: &CloseRequestApi) {
    if keeps_open(app, id) {
        api.prevent_close();
    }
}

pub fn on_destroyed<R: Runtime>(app: &AppHandle<R>, id: EditorId) {
    if let Some(state) = managed_state(app) {
        state.post.editor_closed(id);
        state.editor_pages.remove(id);
    }
    sync_dock(app, &editor_label(id));
}

pub struct SavedEvents<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> SavedEvents<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

impl<R: Runtime> SavedSink for SavedEvents<R> {
    fn shot_saved(&self, saved: &EditorSaved) {
        retitle(&self.app, saved.editor);
        let sent = emit_to(
            &self.app,
            &editor_label(saved.editor),
            EventName::EditorSaved,
            &EditorSavedEvent::from(saved),
        );
        if let Err(error) = sent {
            tracing::warn!(code = "editor_saved_event_failed", editor = saved.editor.0, error = %error);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    #[test]
    fn editor_labels_round_trip_and_reject_other_spellings() {
        assert_eq!(editor_label(EditorId(3)), "editor-3");
        assert_eq!(editor_id("editor-3"), Some(EditorId(3)));
        assert_eq!(editor_id("editor-4294967295"), Some(EditorId(u32::MAX)));
        for label in [
            "editor-",
            "editor-x",
            "editor-01",
            "editor--1",
            "editor-1a",
            "editor-4294967296",
            "editor-1 ",
            "Editor-1",
            "editor",
            "overlay-1",
            "",
        ] {
            assert_eq!(editor_id(label), None, "{label}");
        }
    }

    fn size(width: f64, height: f64) -> LogicalSize {
        LogicalSize { width, height }
    }

    fn area(width: f64, height: f64) -> Option<LogicalRect> {
        Some(LogicalRect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        })
    }

    #[test]
    fn an_editor_window_fits_its_image_and_bars_inside_90_percent_of_the_work_area() {
        let screen = area(1728.0, 1000.0);
        assert_eq!(
            editor_window_size(size(1000.0, 600.0), screen),
            (size(1000.0, 712.0), EDITOR_MIN_SIZE)
        );
        assert_eq!(
            editor_window_size(size(200.0, 100.0), screen),
            (EDITOR_MIN_SIZE, EDITOR_MIN_SIZE)
        );
        let (window, min) = editor_window_size(size(4000.0, 3000.0), screen);
        assert!((window.width - 1555.2).abs() < 1e-9, "{window:?}");
        assert!((window.height - 900.0).abs() < 1e-9, "{window:?}");
        assert_eq!(min, EDITOR_MIN_SIZE);
        let (window, min) = editor_window_size(size(4000.0, 3000.0), area(800.0, 500.0));
        assert_eq!(window, size(720.0, 450.0));
        assert_eq!(min, size(720.0, 450.0));
        assert_eq!(
            editor_window_size(size(4000.0, 3000.0), None),
            (size(4000.0, 3112.0), EDITOR_MIN_SIZE)
        );
    }

    #[test]
    fn one_export_runs_per_editor_until_its_slot_is_dropped() {
        let pages = EditorPages::default();
        let page = pages.page(EditorId(1), 5);
        let other = pages.page(EditorId(2), 6);
        assert!(Arc::ptr_eq(&page, &pages.page(EditorId(1), 9)));
        assert_eq!(page.created_ms, 5);
        let first = page.begin_export();
        assert!(first.is_some());
        assert!(page.begin_export().is_none());
        assert!(other.begin_export().is_some());
        drop(first);
        assert!(page.begin_export().is_some());
        pages.remove(EditorId(1));
        assert!(!Arc::ptr_eq(&page, &pages.page(EditorId(1), 9)));
    }

    #[test]
    fn a_panicking_export_frees_its_slot() {
        let page = EditorPages::default().page(EditorId(1), 0);
        let slot = page.begin_export().unwrap();
        let job = std::thread::spawn(move || {
            let _held = slot;
            panic!("export failed");
        });
        assert!(job.join().is_err());
        assert!(page.begin_export().is_some());
    }

    #[test]
    fn exports_and_closes_wait_for_a_pending_dirty_report() {
        let page = EditorPages::default().page(EditorId(1), 0);
        let mut context = Context::from_waker(Waker::noop());
        let report = page.reports.try_lock().unwrap();
        let mut settled = pin!(page.reports_settled());
        assert_eq!(settled.as_mut().poll(&mut context), Poll::Pending);
        assert_eq!(settled.as_mut().poll(&mut context), Poll::Pending);
        drop(report);
        assert_eq!(settled.as_mut().poll(&mut context), Poll::Ready(()));
        let mut free = pin!(page.reports_settled());
        assert_eq!(free.as_mut().poll(&mut context), Poll::Ready(()));
    }
}
