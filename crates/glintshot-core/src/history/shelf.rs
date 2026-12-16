use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use crate::capture::layout_cell::LayoutCell;
use crate::clipboard::PasteInjector;
use crate::settings::{Platform, SettingsError, SettingsPatch, SettingsStore, ShelfPosition};
use crate::spans::record_shelf_open;
use crate::store::{HistoryStore, ItemPage, ItemQuery, Section, UserSection};
use crate::system::{AppIdentity, AppInfoProvider, PermissionProbe};
use crate::toasts::ToastPresenter;
use crate::ui_port::{Scheduler, ShelfFrame, ShelfOpen, UiError, UiPort};

use super::own_writes::TrackedClipboard;
use super::paste::PasteSession;
use super::queue::Queued;
use state::{
    Effect, Followed, Left, Machine, Session, Toggled, dock_size, fit, is_at_once, monitor_for,
    opened, size_patch, tell,
};

mod state;
#[cfg(test)]
mod tests;

pub struct ShelfDeps {
    pub store: Arc<HistoryStore>,
    pub settings: Arc<SettingsStore>,
    pub ui: Arc<dyn UiPort>,
    pub app_info: Arc<dyn AppInfoProvider>,
    pub scheduler: Arc<dyn Scheduler>,
    pub layout: LayoutCell,
    pub is_capturing: Arc<dyn Fn() -> bool + Send + Sync>,
    pub clipboard: Arc<TrackedClipboard>,
    pub paste: Arc<dyn PasteInjector>,
    pub permissions: Arc<dyn PermissionProbe>,
    pub toasts: Arc<ToastPresenter>,
    pub sleep: Arc<dyn Fn(u64) + Send + Sync>,
    pub platform: Platform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfClose {
    Escape,
    Toggle,
    Blur,
    Capture,
    Paste,
    Settings,
    Editor,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShelfError {
    #[error("the shelf is not open")]
    NotOpen,
    #[error(transparent)]
    Ui(#[from] UiError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

const FIRST_PAGE: u16 = 50;

pub struct ShelfService {
    pub(super) deps: ShelfDeps,
    pub(super) pasting: Mutex<PasteSession>,
    pub(super) queued: Mutex<Queued>,
    machine: Mutex<Machine>,
}

struct Turn<'a>(&'a ShelfService);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.machine().give_up();
        }
    }
}

impl ShelfService {
    pub fn new(deps: ShelfDeps) -> Arc<Self> {
        Arc::new(Self {
            deps,
            pasting: Mutex::default(),
            queued: Mutex::default(),
            machine: Mutex::default(),
        })
    }

    pub fn current(&self) -> Option<ShelfOpen> {
        self.machine().session().map(|session| session.open.clone())
    }

    pub fn is_open(&self) -> bool {
        self.machine().session().is_some()
    }

    pub fn toggle(&self) {
        let asked = Instant::now();
        let is_capturing = (self.deps.is_capturing)();
        match self.step(|machine| machine.toggle(is_capturing)) {
            Toggled::Opens(generation) => self.open(generation, asked),
            Toggled::Closes(generation) => log_close(generation, ShelfClose::Toggle),
            Toggled::Ignored => tracing::debug!(code = "shelf_open_ignored"),
        }
    }

    pub fn close(&self, why: ShelfClose) {
        let (told, done) = channel();
        match self.step(|machine| machine.close(why, Some(told))) {
            Left::Ignored => {}
            Left::Closes(generation) => {
                log_close(generation, why);
                if is_at_once(why) && done.recv().is_err() {
                    tracing::warn!(code = "shelf_hide_unconfirmed", generation);
                }
            }
            Left::AfterDrag(frame) => {
                if let Err(error) = self.store_size(&frame) {
                    tracing::warn!(code = "shelf_size_not_stored", error = %error);
                }
            }
        }
    }

    pub fn painted(&self, generation: u64) {
        self.step(|machine| machine.painted(generation));
    }

    pub fn hidden(&self, generation: u64) {
        self.step(|machine| machine.hidden(generation));
    }

    pub fn focused(&self) {
        self.machine().focused();
    }

    pub fn take_target(&self) -> Option<AppIdentity> {
        self.machine().take_target()
    }

    pub(super) fn generation(&self) -> Option<u64> {
        self.machine().generation()
    }

    pub(super) fn leave_to_paste(&self, generation: Option<u64>) -> Option<AppIdentity> {
        let target = {
            let mut machine = self.machine();
            if machine.generation() != generation {
                return None;
            }
            machine.take_target()
        };
        self.close(ShelfClose::Paste);
        target
    }

    pub fn resize(&self, size: f64, commit: bool) -> Result<ShelfFrame, ShelfError> {
        if !size.is_finite() {
            return Err(ShelfError::Settings(SettingsError::Invalid {
                field: "clipboard.shelf",
                reason: "not a finite size",
            }));
        }
        let (told, done) = channel();
        let resized = self
            .step(|machine| machine.resize(size, commit, told))
            .ok_or(ShelfError::NotOpen)?;
        let moved = framed(&done).map_err(ShelfError::Ui);
        let stored = moved.and_then(|()| {
            if resized.is_stored {
                self.store_size(&resized.frame)?;
            }
            Ok(resized.frame)
        });
        if resized.is_focus_away {
            self.close(ShelfClose::Blur);
        }
        stored
    }

    pub fn set_position(&self, position: ShelfPosition) -> Result<ShelfFrame, ShelfError> {
        if !self.is_open() {
            return Err(ShelfError::NotOpen);
        }
        let patch = SettingsPatch::SetShelfPosition(position);
        let clipboard = self.deps.settings.apply(patch)?.clipboard;
        let (told, done) = channel();
        let frame = self
            .step(|machine| machine.place(&clipboard, Some(told)))
            .ok_or(ShelfError::NotOpen)?;
        framed(&done)?;
        Ok(frame)
    }

    pub fn set_preview(&self, open: bool) -> Result<ShelfFrame, ShelfError> {
        let (told, done) = channel();
        let frame = self
            .step(|machine| machine.set_preview(open, Some(told)))
            .ok_or(ShelfError::NotOpen)?;
        framed(&done)?;
        Ok(frame)
    }

    pub fn follow_settings(&self) {
        self.follow();
    }

    pub fn follow_layout(&self) {
        self.follow();
    }

    fn follow(&self) {
        let clipboard = self.deps.settings.get().clipboard;
        let layout = self.deps.layout.get();
        if let Followed::MonitorGone(generation) =
            self.step(|machine| machine.follow(&clipboard, &layout))
        {
            tracing::debug!(code = "shelf_monitor_gone", generation);
        }
    }

    fn machine(&self) -> MutexGuard<'_, Machine> {
        self.machine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn step<T>(&self, change: impl FnOnce(&mut Machine) -> T) -> T {
        let (outcome, is_my_turn) = {
            let mut machine = self.machine();
            let outcome = change(&mut machine);
            (outcome, machine.take_turn())
        };
        if is_my_turn {
            self.run_effects();
        }
        outcome
    }

    fn run_effects(&self) {
        let _turn = Turn(self);
        loop {
            let next = self.machine().next_effect();
            let Some(effect) = next else {
                return;
            };
            self.run(effect);
        }
    }

    fn run(&self, effect: Effect) {
        let ui = &self.deps.ui;
        match effect {
            Effect::Arm { after_ms, event } => self.deps.scheduler.schedule(after_ms, event),
            Effect::Show { open, monitor } => {
                if let Err(error) = ui.show_shelf(&open, &monitor) {
                    self.fail("shelf_show_failed", open.generation, &error);
                }
            }
            Effect::Reveal {
                generation,
                rows,
                asked,
            } => match ui.reveal_shelf() {
                Ok(()) => record_shelf_open(generation, rows, asked.elapsed()),
                Err(error) => self.fail("shelf_reveal_failed", generation, &error),
            },
            Effect::Frame {
                generation,
                from,
                to,
                was_preview,
                monitor,
                told,
            } => {
                let framed = ui.frame_shelf(&to, &monitor);
                if let Err(error) = &framed {
                    tracing::warn!(code = "shelf_frame_failed", generation, error = %error);
                    self.step(|machine| machine.undo_frame(generation, from, to, was_preview));
                }
                tell(told, framed);
            }
            Effect::Reactivate(app) => {
                if let Err(error) = self.deps.app_info.reactivate(&app) {
                    tracing::warn!(code = "shelf_reactivate_failed", error = %error);
                }
            }
            Effect::Hide {
                generation,
                animate,
                told,
            } => {
                let hidden = ui.hide_shelf(generation, animate);
                if let Err(error) = &hidden {
                    tracing::warn!(code = "shelf_hide_failed", generation, error = %error);
                }
                tell(told, hidden);
            }
        }
    }

    fn fail(&self, code: &'static str, generation: u64, error: &UiError) {
        tracing::warn!(code, generation, error = %error);
        self.step(|machine| machine.fail(generation));
    }

    fn open(&self, generation: u64, asked: Instant) {
        let target = self.app_in_front();
        let layout = self.deps.layout.get();
        let cursor = self.deps.ui.cursor_monitor(&layout);
        let Some(monitor) = monitor_for(&layout, cursor) else {
            tracing::warn!(code = "shelf_without_monitor", generation);
            self.step(|machine| machine.abandon(generation));
            return;
        };
        let clipboard = self.deps.settings.get().clipboard;
        let (page, sections) = self.first_page(generation).unzip();
        let size = f64::from(dock_size(&clipboard));
        let frame = fit(clipboard.shelf_position, size, monitor);
        let session = Session {
            open: opened(
                generation,
                frame,
                &clipboard,
                page,
                sections.unwrap_or_default(),
            ),
            monitor: monitor.clone(),
            target,
            asked,
            is_dragged: false,
            is_preview: false,
            is_focus_away: false,
        };
        if (self.deps.is_capturing)() {
            tracing::debug!(code = "shelf_open_ignored", generation);
            self.step(|machine| machine.abandon(generation));
            return;
        }
        self.step(|machine| machine.show(session));
    }

    pub(super) fn app_in_front(&self) -> Option<AppIdentity> {
        let app_info = &self.deps.app_info;
        app_info
            .frontmost_app()
            .unwrap_or_else(|error| {
                tracing::warn!(code = "frontmost_app_failed", error = %error);
                None
            })
            .filter(|app| app.pid != app_info.own_pid())
    }

    fn first_page(&self, generation: u64) -> Option<(ItemPage, Vec<UserSection>)> {
        let newest = ItemQuery {
            section: Section::All,
            text: String::new(),
            after: None,
            limit: FIRST_PAGE,
        };
        self.deps
            .store
            .page_and_sections(&newest)
            .inspect_err(|error| {
                tracing::warn!(code = "shelf_page_failed", generation, error = %error);
            })
            .ok()
    }

    fn store_size(&self, frame: &ShelfFrame) -> Result<(), SettingsError> {
        let settings = &self.deps.settings;
        if let Some(patch) = size_patch(frame, &settings.get().clipboard) {
            settings.apply(patch)?;
        }
        Ok(())
    }
}

fn log_close(generation: u64, why: ShelfClose) {
    tracing::debug!(code = "shelf_closed", generation, reason = ?why);
}

fn framed(done: &Receiver<Result<(), UiError>>) -> Result<(), UiError> {
    done.recv().unwrap_or(Err(UiError::Tauri {
        operation: "frame_shelf",
    }))
}
