use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tracing::dispatcher;

use crate::clock::Clock;
use crate::settings::SettingsStore;
use crate::store::{HistoryStore, PictureText};

use super::ItemId;
use super::pictures::{PictureFailed, PictureLanguages, PictureReader, keep_safe_lines};
use super::service::HistorySink;

const THREAD_NAME: &str = "glintshot-pictures";

pub struct PictureDeps {
    pub store: Arc<HistoryStore>,
    pub settings: Arc<SettingsStore>,
    pub reader: Arc<dyn PictureReader>,
    pub sink: Arc<dyn HistorySink>,
    pub clock: Arc<dyn Clock>,
    pub is_capturing: Arc<dyn Fn() -> bool + Send + Sync>,
    pub languages: Arc<dyn Fn() -> PictureLanguages + Send + Sync>,
}

#[derive(Debug, Clone, Copy)]
enum Pause {
    UntilWoken,
    Rest(u64),
}

#[derive(Debug, Clone, Copy)]
enum Trouble {
    Unreadable = 1,
    TooSlow = 2,
    NoEngine = 4,
    NotStarted = 8,
    NotStored = 16,
    NotListed = 32,
}

#[derive(Debug, Default)]
struct Turn {
    is_woken: bool,
    is_stopped: bool,
    first: Option<ItemId>,
    reading: Option<ItemId>,
    is_dropped: bool,
}

struct Worker {
    deps: PictureDeps,
    turn: Mutex<Turn>,
    changed: Condvar,
    can_read: AtomicBool,
    warned: AtomicU8,
}

pub struct PictureIndexer {
    worker: Arc<Worker>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for PictureIndexer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PictureIndexer")
            .field("can_read", &self.can_read())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PictureIndexer {
    pub fn start(deps: PictureDeps) -> Arc<Self> {
        let worker = Arc::new(Worker {
            deps,
            turn: Mutex::default(),
            changed: Condvar::new(),
            can_read: AtomicBool::new(true),
            warned: AtomicU8::new(0),
        });
        let subscriber = dispatcher::get_default(Clone::clone);
        let on_thread = Arc::clone(&worker);
        let spawned = thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || dispatcher::with_default(&subscriber, || on_thread.run()));
        let thread = match spawned {
            Ok(thread) => Some(thread),
            Err(error) => {
                tracing::error!(code = "picture_thread_failed", error = %error);
                worker.can_read.store(false, Ordering::SeqCst);
                None
            }
        };
        Arc::new(Self {
            worker,
            thread: Mutex::new(thread),
        })
    }

    pub fn wake(&self) {
        lock(&self.worker.turn).is_woken = true;
        self.worker.changed.notify_all();
    }

    pub fn read_first(&self, id: ItemId) {
        {
            let mut turn = lock(&self.worker.turn);
            turn.first = Some(id);
            turn.is_woken = true;
        }
        self.worker.changed.notify_all();
    }

    pub fn forget(&self, id: Option<ItemId>) {
        let mut turn = lock(&self.worker.turn);
        if turn.reading.is_some() && (id.is_none() || turn.reading == id) {
            turn.is_dropped = true;
        }
    }

    pub fn stop(&self) {
        lock(&self.worker.turn).is_stopped = true;
        self.worker.changed.notify_all();
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread
            && thread.join().is_err()
        {
            tracing::error!(code = "picture_thread_panicked");
        }
    }

    pub fn can_read(&self) -> bool {
        self.worker.can_read.load(Ordering::SeqCst)
    }
}

impl Drop for PictureIndexer {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Worker {
    fn run(&self) {
        let mut pause = Pause::UntilWoken;
        while let Some(first) = self.wait(pause) {
            let read = catch_unwind(AssertUnwindSafe(|| self.read_next(first)));
            pause = read.unwrap_or_else(|_| {
                tracing::error!(code = "picture_read_panicked");
                self.end_read();
                Pause::UntilWoken
            });
        }
    }

    fn wait(&self, pause: Pause) -> Option<Option<ItemId>> {
        let turn = lock(&self.turn);
        let mut turn = match pause {
            Pause::UntilWoken => self
                .changed
                .wait_while(turn, |turn| !(turn.is_woken || turn.is_stopped))
                .unwrap_or_else(PoisonError::into_inner),
            Pause::Rest(ms) => self.rest(turn, Duration::from_millis(ms)),
        };
        if turn.is_stopped {
            return None;
        }
        turn.is_woken = false;
        Some(turn.first.take())
    }

    fn rest<'a>(&self, mut turn: MutexGuard<'a, Turn>, rest: Duration) -> MutexGuard<'a, Turn> {
        let started = Instant::now();
        loop {
            let left = rest.saturating_sub(started.elapsed());
            if left.is_zero() || turn.is_stopped || turn.first.is_some() {
                return turn;
            }
            (turn, _) = self
                .changed
                .wait_timeout(turn, left)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn is_allowed(&self) -> bool {
        !(self.deps.is_capturing)() && self.deps.settings.get().clipboard.ocr_images
    }

    fn goes_on(&self) -> bool {
        let is_wanted = {
            let turn = lock(&self.turn);
            !(turn.is_stopped || turn.is_dropped)
        };
        is_wanted && self.is_allowed()
    }

    fn begin_read(&self, id: ItemId) {
        let mut turn = lock(&self.turn);
        turn.reading = Some(id);
        turn.is_dropped = false;
    }

    fn end_read(&self) -> bool {
        let mut turn = lock(&self.turn);
        turn.reading = None;
        std::mem::take(&mut turn.is_dropped)
    }

    fn ask_again(&self, asked: Option<ItemId>) {
        let mut turn = lock(&self.turn);
        turn.first = turn.first.or(asked);
    }

    fn read_next(&self, first: Option<ItemId>) -> Pause {
        if !(self.can_read.load(Ordering::SeqCst) && self.is_allowed()) {
            self.ask_again(first);
            return Pause::UntilWoken;
        }
        let resets = self.deps.store.resets();
        let (id, png) = match self.deps.store.next_unread(first) {
            Ok(Some(next)) => next,
            Ok(None) => return Pause::UntilWoken,
            Err(error) => {
                self.warn_once(Trouble::NotListed, || {
                    tracing::warn!(code = "picture_list_failed", error = %error);
                });
                return Pause::UntilWoken;
            }
        };
        self.begin_read(id);
        let started_ms = self.deps.clock.monotonic_ms();
        let languages = (self.deps.languages)();
        let read = self.deps.reader.read(&png, &languages, &|| self.goes_on());
        let ms = self.deps.clock.monotonic_ms().saturating_sub(started_ms);
        let rest = Pause::Rest(ms.saturating_add(1));
        if self.end_read() {
            tracing::debug!(code = "picture_dropped", id = id.0, ms);
            return rest;
        }
        let text = match read {
            Ok(Some(text)) => keep_safe_lines(text.expose()),
            Ok(None) => PictureText::Empty,
            Err(PictureFailed::Stopped) => {
                tracing::debug!(code = "picture_stopped", id = id.0, ms);
                self.ask_again(first);
                return Pause::UntilWoken;
            }
            Err(PictureFailed::NoEngine) => return self.engine_gone(Trouble::NoEngine),
            Err(PictureFailed::Start) => return self.engine_gone(Trouble::NotStarted),
            Err(PictureFailed::Failed) => {
                self.warn_once(Trouble::Unreadable, || {
                    tracing::warn!(code = "picture_unreadable", id = id.0, ms);
                });
                PictureText::Failed
            }
            Err(PictureFailed::TimedOut) => {
                self.warn_once(Trouble::TooSlow, || {
                    tracing::warn!(code = "picture_too_slow", id = id.0, ms);
                });
                PictureText::Failed
            }
        };
        if self.store((id, resets), &text, png.len(), ms) {
            rest
        } else {
            Pause::UntilWoken
        }
    }

    fn engine_gone(&self, trouble: Trouble) -> Pause {
        self.can_read.store(false, Ordering::SeqCst);
        self.warn_once(trouble, || {
            tracing::warn!(code = "picture_reader_unavailable", reason = ?trouble);
        });
        Pause::UntilWoken
    }

    fn store(
        &self,
        (id, resets): (ItemId, u64),
        text: &PictureText,
        picture_bytes: usize,
        ms: u64,
    ) -> bool {
        let (status, text_bytes) = match text {
            PictureText::Text(text) => ("done", text.len()),
            PictureText::Empty => ("empty", 0),
            PictureText::Hidden => ("skipped", 0),
            PictureText::Failed => ("failed", 0),
        };
        match self.deps.store.set_picture_text(id, resets, text) {
            Ok(true) => {
                tracing::info!(
                    code = "picture_read",
                    id = id.0,
                    ms,
                    status,
                    picture_bytes,
                    text_bytes
                );
                self.deps.sink.text_read(id);
                true
            }
            Ok(false) => {
                tracing::debug!(code = "picture_gone", id = id.0, ms);
                true
            }
            Err(error) => {
                self.warn_once(Trouble::NotStored, || {
                    tracing::warn!(code = "picture_text_not_stored", id = id.0, error = %error);
                });
                false
            }
        }
    }

    fn warn_once(&self, trouble: Trouble, warn: impl FnOnce()) {
        let seen = self.warned.fetch_or(trouble as u8, Ordering::SeqCst);
        if seen & trouble as u8 == 0 {
            warn();
        } else {
            tracing::debug!(code = "picture_trouble_again", reason = ?trouble);
        }
    }
}
