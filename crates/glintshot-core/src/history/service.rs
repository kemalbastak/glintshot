use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::capture::controller::ToastKey;
use crate::clipboard::{
    ChangeToken, ClipSubscription, ClipTick, ClipboardError, ClipboardEvents, ClipboardKind,
};
use crate::clock::Clock;
use crate::errors::PlatformError;
use crate::settings::SettingsStore;
use crate::shots::Shot;
use crate::spans::record_clip;
use crate::store::{Counts, HistoryError, HistoryStore, ImageSkip, NewItem, Recorded, StoreNotice};
use crate::system::{AppIdentity, SoundPlayer};
use crate::toasts::ToastPresenter;

use super::ItemId;
use super::classify::Classified;
use super::content::{Body, ClipImage};
use super::filter::Sources;
use super::own_writes::TrackedClipboard;
use super::recorder::{Capture, Copied, capture};
use super::watch::{Settle, SettleStep, SourceTrail};

const THREAD_NAME: &str = "history-recorder";
const SCRUB_QUIET_MS: u64 = 500;
const SCRUB_CAP_MS: u64 = 5_000;
const SCRUB_RETRY_MS: u64 = 1_000;
const SCRUB_TRIES: u8 = 5;

pub struct HistoryDeps {
    pub clipboard: Arc<TrackedClipboard>,
    pub events: Arc<dyn ClipboardEvents>,
    pub store: Arc<HistoryStore>,
    pub settings: Arc<SettingsStore>,
    pub toasts: Arc<ToastPresenter>,
    pub sink: Arc<dyn HistorySink>,
    pub sound: Arc<dyn SoundPlayer>,
    pub clock: Arc<dyn Clock>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryState {
    pub counts: Counts,
    pub read_denied: bool,
}

pub trait ShotHistory: Send + Sync {
    fn record_shot(&self, shot: &Shot);
}

pub trait HistorySink: Send + Sync {
    fn changed(&self, state: &HistoryState);
    fn text_read(&self, id: ItemId);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    Signal,
    Timeout,
}

#[derive(Debug, Clone, Copy)]
struct Scrub {
    first_ms: u64,
    due_ms: u64,
    tries: u8,
}

#[derive(Debug, Default)]
struct Progress {
    settle: Option<Settle>,
    scrub: Option<Scrub>,
    low_disk_told: bool,
    images_full_told: bool,
}

pub struct HistoryService {
    deps: HistoryDeps,
    me: Weak<Self>,
    trail: Mutex<Option<SourceTrail>>,
    subscription: Mutex<Option<ClipSubscription>>,
    progress: Mutex<Progress>,
    wake: Mutex<bool>,
    woken: Condvar,
    settings_changed: AtomicBool,
    read_denied: AtomicBool,
    started: AtomicBool,
    stopped: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for HistoryService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryService")
            .field("read_denied", &self.read_denied())
            .field("stopped", &self.stopped.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn soonest(waits: [Option<u64>; 2]) -> Option<u64> {
    waits.into_iter().flatten().min()
}

fn byte_count(body: &Body) -> usize {
    match body {
        Body::Text(text) => text.text.len(),
        Body::Image(image) => image.rgba.len(),
        Body::Files(files) => files.iter().map(|file| file.as_os_str().len()).sum(),
    }
}

impl HistoryService {
    pub fn new(deps: HistoryDeps) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            deps,
            me: me.clone(),
            trail: Mutex::new(None),
            subscription: Mutex::new(None),
            progress: Mutex::default(),
            wake: Mutex::new(false),
            woken: Condvar::new(),
            settings_changed: AtomicBool::new(true),
            read_denied: AtomicBool::new(false),
            started: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            thread: Mutex::new(None),
        })
    }

    pub fn start(self: &Arc<Self>) -> Result<(), PlatformError> {
        if self.stopped.load(Ordering::SeqCst) || self.started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let service = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || service.run());
        match spawned {
            Ok(handle) => {
                *lock(&self.thread) = Some(handle);
                Ok(())
            }
            Err(error) => {
                self.started.store(false, Ordering::SeqCst);
                Err(PlatformError::Os {
                    operation: "history_recorder_spawn",
                    code: i64::from(error.raw_os_error().unwrap_or(0)),
                })
            }
        }
    }

    pub fn settings_changed(&self) {
        self.settings_changed.store(true, Ordering::SeqCst);
        self.signal();
    }

    pub fn cleanup(&self) {
        let retention_days = self.deps.settings.get().clipboard.retention_days;
        match self.deps.store.clean(retention_days) {
            Ok(removed) => {
                tracing::info!(code = "history_cleaned", removed);
                if removed > 0 {
                    self.publish();
                }
                self.removed();
            }
            Err(HistoryError::Newer) => {}
            Err(error) => tracing::warn!(code = "history_cleanup_failed", error = %error),
        }
        self.tell_store_notices();
    }

    pub fn state(&self) -> Result<HistoryState, HistoryError> {
        Ok(HistoryState {
            counts: self.deps.store.counts()?,
            read_denied: self.read_denied(),
        })
    }

    pub fn clear(&self, keep_pinned: bool) -> Result<HistoryState, HistoryError> {
        let cleared = self.deps.store.clear(keep_pinned);
        self.tell_store_notices();
        let state = self.state();
        if let Ok(state) = &state {
            self.deps.sink.changed(state);
        }
        cleared
            .and(state)
            .inspect(|_| tracing::info!(code = "history_cleared", keep_pinned))
    }

    pub fn removed(&self) {
        let now_ms = self.deps.clock.monotonic_ms();
        let quiet_at = now_ms.saturating_add(SCRUB_QUIET_MS);
        {
            let mut progress = lock(&self.progress);
            progress.scrub = Some(match progress.scrub {
                Some(burst) if burst.tries == 0 => Scrub {
                    due_ms: quiet_at.min(burst.first_ms.saturating_add(SCRUB_CAP_MS)),
                    ..burst
                },
                _ => Scrub {
                    first_ms: now_ms,
                    due_ms: quiet_at,
                    tries: 0,
                },
            });
        }
        self.signal();
    }

    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.signal();
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread
            && thread.join().is_err()
        {
            tracing::error!(code = "history_thread_panicked");
        }
        let subscription = lock(&self.subscription).take();
        drop(subscription);
        lock(&self.progress).scrub = None;
        match self.deps.store.scrub() {
            Ok(true) => tracing::debug!(code = "history_scrubbed"),
            Ok(false) => tracing::warn!(code = "history_scrub_busy"),
            Err(HistoryError::Newer) => {}
            Err(error) => tracing::warn!(code = "history_scrub_failed", error = %error),
        }
    }

    pub fn record_shot(&self, shot: &Shot) {
        let settings = self.deps.settings.get().clipboard;
        if !(settings.enabled && settings.types.image) {
            return;
        }
        let stored = catch_unwind(AssertUnwindSafe(|| self.store_shot(shot)));
        if stored.is_err() {
            tracing::error!(code = "history_shot_panicked");
        }
    }

    pub fn read_denied(&self) -> bool {
        self.read_denied.load(Ordering::SeqCst)
    }

    pub fn step(&self, wake: Wake) -> Option<u64> {
        if self.stopped.load(Ordering::SeqCst) {
            return None;
        }
        if wake == Wake::Signal
            && self.settings_changed.swap(false, Ordering::SeqCst)
            && let Err(error) = self.follow_settings()
        {
            tracing::error!(code = "history_subscribe_failed", error = %error);
            self.settings_changed.store(true, Ordering::SeqCst);
        }
        soonest([self.record_due(), self.scrub_due()])
    }

    fn run(&self) {
        let mut wait = self.step(Wake::Signal);
        while let Some(wake) = self.sleep(wait) {
            wait = self.step(wake);
        }
    }

    fn sleep(&self, wait_ms: Option<u64>) -> Option<Wake> {
        let asleep = |signalled: &mut bool| !*signalled;
        let flag = lock(&self.wake);
        let (mut flag, timed_out) = match wait_ms {
            Some(ms) => {
                let (flag, wait) = self
                    .woken
                    .wait_timeout_while(flag, Duration::from_millis(ms), asleep)
                    .unwrap_or_else(PoisonError::into_inner);
                (flag, wait.timed_out())
            }
            None => {
                let flag = self
                    .woken
                    .wait_while(flag, asleep)
                    .unwrap_or_else(PoisonError::into_inner);
                (flag, false)
            }
        };
        if self.stopped.load(Ordering::SeqCst) {
            return None;
        }
        if timed_out {
            return Some(Wake::Timeout);
        }
        *flag = false;
        Some(Wake::Signal)
    }

    fn signal(&self) {
        *lock(&self.wake) = true;
        self.woken.notify_one();
    }

    fn follow_settings(&self) -> Result<(), PlatformError> {
        let enabled = self.deps.settings.get().clipboard.enabled;
        let subscribed = lock(&self.subscription).is_some();
        match (enabled, subscribed) {
            (true, false) => self.subscribe(),
            (false, true) => {
                self.unsubscribe();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn subscribe(&self) -> Result<(), PlatformError> {
        let me = self.me.clone();
        let tick: ClipTick = Arc::new(move || {
            if let Some(service) = me.upgrade() {
                service.tick();
            }
        });
        let subscription = self.deps.events.subscribe(tick)?;
        let mut baseline = SourceTrail::new(subscription.max_gap_ms);
        {
            let mut trail = lock(&self.trail);
            match self.deps.events.sample() {
                Ok(sample) => {
                    baseline.observe(&sample, self.deps.clock.monotonic_ms());
                }
                Err(error) => tracing::debug!(code = "history_baseline_failed", error = %error),
            }
            *trail = Some(baseline);
        }
        lock(&self.progress).settle = None;
        *lock(&self.subscription) = Some(subscription);
        Ok(())
    }

    fn unsubscribe(&self) {
        *lock(&self.trail) = None;
        let subscription = lock(&self.subscription).take();
        drop(subscription);
        lock(&self.progress).settle = None;
    }

    fn tick(&self) {
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let changed = {
            let mut trail = lock(&self.trail);
            let Some(trail) = trail.as_mut() else {
                return;
            };
            match self.deps.events.sample() {
                Ok(sample) => trail.observe(&sample, self.deps.clock.monotonic_ms()),
                Err(error) => {
                    tracing::debug!(code = "history_tick_failed", error = %error);
                    false
                }
            }
        };
        if changed {
            self.signal();
        }
    }

    fn record_due(&self) -> Option<u64> {
        loop {
            let seen = lock(&self.trail)
                .as_ref()
                .and_then(|trail| Some((trail.baseline()?, trail.token()?)));
            let (baseline, token) = seen?;
            let now_ms = self.deps.clock.monotonic_ms();
            let step = lock(&self.progress)
                .settle
                .get_or_insert_with(|| Settle::new(baseline))
                .observe(token, now_ms);
            match step {
                SettleStep::Idle => return None,
                SettleStep::Wait { ms } => return Some(ms),
                SettleStep::Settled(token) => {
                    let pass = catch_unwind(AssertUnwindSafe(|| self.pass(token)));
                    if pass.is_err() {
                        tracing::error!(code = "history_pass_panicked");
                    }
                }
            }
        }
    }

    fn pass(&self, token: ChangeToken) {
        let settled_ms = self.deps.clock.monotonic_ms();
        let Some((sources, source)) = self.settled_sources(token) else {
            return;
        };
        let settings = self.deps.settings.get().clipboard;
        let copied = Copied {
            token,
            sources: &sources,
            source: source.as_ref(),
        };
        match capture(&self.deps.clipboard, &copied, &settings) {
            Ok(Capture::Filtered(skip)) => {
                tracing::debug!(code = "history_copy_skipped", reason = ?skip);
            }
            Ok(Capture::Changed) => {
                self.read_succeeded();
                self.resample();
            }
            Ok(Capture::Unstorable(reason)) => {
                self.read_succeeded();
                tracing::debug!(code = "history_copy_skipped", reason);
            }
            Ok(Capture::Item(item)) => {
                self.read_succeeded();
                if self.store(*item, settled_ms) && settings.copy_sound {
                    self.play_copy_sound();
                }
            }
            Err(error) => self.read_failed(&error),
        }
    }

    fn settled_sources(&self, token: ChangeToken) -> Option<(Sources, Option<AppIdentity>)> {
        let mut trail = lock(&self.trail);
        let trail = trail.as_mut()?;
        let events = &self.deps.events;
        let sample = events
            .sample()
            .or_else(|_| events.sample())
            .inspect_err(|error| tracing::debug!(code = "history_sample_failed", error = %error))
            .ok()?;
        let sources = trail
            .settled(&sample)
            .filter(|_| sample.token == token)
            .map(|sources| (sources, trail.source().cloned()));
        if sources.is_none() {
            trail.observe(&sample, self.deps.clock.monotonic_ms());
        }
        sources
    }

    fn resample(&self) {
        let mut trail = lock(&self.trail);
        let Some(trail) = trail.as_mut() else {
            return;
        };
        match self.deps.events.sample() {
            Ok(sample) => {
                trail.observe(&sample, self.deps.clock.monotonic_ms());
            }
            Err(error) => tracing::debug!(code = "history_sample_failed", error = %error),
        }
    }

    fn read_succeeded(&self) {
        if self.read_denied.swap(false, Ordering::SeqCst) {
            self.publish();
        }
    }

    fn read_failed(&self, error: &ClipboardError) {
        tracing::debug!(code = "history_read_failed", error = %error);
        if *error == ClipboardError::Denied && !self.read_denied.swap(true, Ordering::SeqCst) {
            self.publish();
        }
    }

    fn store_shot(&self, shot: &Shot) {
        let started_ms = self.deps.clock.monotonic_ms();
        let rgba = match shot.pixels() {
            Ok(rgba) => rgba.into_owned(),
            Err(error) => {
                tracing::warn!(code = "history_shot_unreadable", error = %error);
                return;
            }
        };
        let image = ClipImage {
            rgba,
            width: shot.width,
            height: shot.height,
            png: Some(shot.png().to_vec()),
        };
        let item = NewItem {
            item: Classified {
                kind: ClipboardKind::Screenshot,
                body: Body::Image(image),
                html: None,
                rtf: None,
                title: None,
            },
            source: shot.source_app.clone(),
            sensitive: None,
            scale: Some(shot.scale),
        };
        self.store(item, started_ms);
    }

    fn play_copy_sound(&self) {
        if let Err(error) = self.deps.sound.play_copy() {
            tracing::warn!(code = "sound_failed", error = %error);
        }
    }

    fn store(&self, item: NewItem, started_ms: u64) -> bool {
        let kind = item.item.kind.as_str();
        let bytes = byte_count(&item.item.body);
        let image = matches!(item.item.body, Body::Image(_));
        let recorded = self.deps.store.record(item);
        record_clip(self.deps.clock.monotonic_ms().saturating_sub(started_ms));
        let stored = matches!(recorded, Ok(Recorded::Inserted(_) | Recorded::Bumped(_)));
        match recorded {
            Ok(Recorded::Inserted(id) | Recorded::Bumped(id)) => {
                tracing::info!(code = "history_recorded", id = id.0, kind, bytes);
                if image {
                    let mut progress = lock(&self.progress);
                    progress.low_disk_told = false;
                    progress.images_full_told = false;
                }
                self.publish();
            }
            Ok(Recorded::ImageSkipped(skip)) => {
                tracing::debug!(code = "history_image_skipped", reason = ?skip, bytes);
                self.tell_image_skipped(skip);
            }
            Err(HistoryError::Full) => tracing::error!(code = "history_full", kind, bytes),
            Err(error) => {
                tracing::debug!(code = "history_record_failed", kind, bytes, error = %error);
            }
        }
        self.tell_store_notices();
        stored
    }

    fn tell_image_skipped(&self, skip: ImageSkip) {
        let (key, first) = {
            let mut progress = lock(&self.progress);
            let (key, told) = match skip {
                ImageSkip::LowDisk => (ToastKey::HistoryLowDisk, &mut progress.low_disk_told),
                ImageSkip::PinnedFull => {
                    (ToastKey::HistoryImagesFull, &mut progress.images_full_told)
                }
            };
            (key, !std::mem::replace(told, true))
        };
        if first {
            self.toast(key);
        }
    }

    fn tell_store_notices(&self) {
        while let Some(notice) = self.deps.store.take_notice() {
            self.toast(match notice {
                StoreNotice::Reset => ToastKey::HistoryReset,
                StoreNotice::Newer => ToastKey::HistoryNewer,
            });
        }
    }

    fn toast(&self, key: ToastKey) {
        let toasts = &self.deps.toasts;
        toasts.show(key, BTreeMap::new(), None, toasts.cursor_monitor());
    }

    pub fn publish(&self) {
        let counts = self.deps.store.counts().unwrap_or_else(|error| {
            tracing::debug!(code = "history_counts_failed", error = %error);
            Counts {
                total: 0,
                pinned: 0,
                kept: 0,
                old_copy: false,
            }
        });
        self.deps.sink.changed(&HistoryState {
            counts,
            read_denied: self.read_denied(),
        });
    }

    fn scrub_due(&self) -> Option<u64> {
        let now_ms = self.deps.clock.monotonic_ms();
        let due = {
            let mut progress = lock(&self.progress);
            let burst = progress.scrub?;
            if now_ms < burst.due_ms {
                return Some(burst.due_ms - now_ms);
            }
            progress.scrub.take()
        }?;
        let again = match self.deps.store.scrub() {
            Ok(true) => {
                tracing::debug!(code = "history_scrubbed");
                None
            }
            Ok(false) if due.tries + 1 < SCRUB_TRIES => Some(Scrub {
                due_ms: now_ms.saturating_add(SCRUB_RETRY_MS),
                tries: due.tries + 1,
                ..due
            }),
            Ok(false) => {
                tracing::warn!(code = "history_scrub_busy");
                None
            }
            Err(HistoryError::Newer) => None,
            Err(error) => {
                tracing::warn!(code = "history_scrub_failed", error = %error);
                None
            }
        };
        self.tell_store_notices();
        let mut progress = lock(&self.progress);
        if progress.scrub.is_none() {
            progress.scrub = again;
        }
        progress
            .scrub
            .map(|next| next.due_ms.saturating_sub(now_ms).max(1))
    }
}

impl ShotHistory for HistoryService {
    fn record_shot(&self, shot: &Shot) {
        Self::record_shot(self, shot);
    }
}
