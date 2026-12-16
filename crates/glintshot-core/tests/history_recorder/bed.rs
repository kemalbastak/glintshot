#![allow(dead_code)]

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glintshot_core::capture::controller::ToastKey;
use glintshot_core::capture::layout_cell::LayoutCell;
use glintshot_core::capture::mock::{layout_of, monitor};
use glintshot_core::clipboard::mock::{MockClipboard, MockClipboardEvents};
use glintshot_core::clipboard::{
    ChangeToken, ClipSample, ClipSubscription, ClipTick, ClipboardBackend, ClipboardError,
    ClipboardEvents, ClipboardFormat, ClipboardRead, ClipboardWrite,
};
use glintshot_core::clock::{Clock, EPOCH, LocalDateTime};
use glintshot_core::errors::PlatformError;
use glintshot_core::history::{
    HistoryDeps, HistoryService, HistorySink, HistoryState, ItemId, TrackedClipboard, Wake,
};
use glintshot_core::settings::{ClipboardSettings, Platform, SettingsStore};
use glintshot_core::shots::ShotStore;
use glintshot_core::store::{HistoryPaths, HistoryStore, ItemQuery, ItemRow, Section};
use glintshot_core::system::AppIdentity;
use glintshot_core::system::mock::MockSound;
use glintshot_core::toasts::{ToastPresenter, ToastRegistry};
use glintshot_core::ui_port::mock::{MockUi, UiCall};
use rusqlite::Connection;

use crate::common::test_fs::TestFs;

pub const NOW: u64 = 1_800_000_000_000;
pub const EDITOR: &str = "com.example.editor";
const BASELINE_WAIT: Duration = Duration::from_secs(10);
pub const SAMPLE_FAILED: PlatformError = PlatformError::Unavailable {
    operation: "clipboard_sample",
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn app(id: &str) -> AppIdentity {
    AppIdentity {
        pid: 7,
        name: format!("App {id}"),
        app_id: Some(id.to_owned()),
    }
}

pub fn text(content: &str) -> Vec<(ClipboardFormat, Vec<u8>)> {
    vec![(ClipboardFormat::PlainText, content.as_bytes().to_vec())]
}

pub struct TestClock {
    started: Instant,
    real_time: bool,
    offset_ms: AtomicU64,
    wall_panics: AtomicBool,
}

impl TestClock {
    pub fn advance(&self, ms: u64) {
        self.offset_ms.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn panic_on_wall_time(&self, on: bool) {
        self.wall_panics.store(on, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn monotonic_ms(&self) -> u64 {
        let elapsed = if self.real_time {
            self.started.elapsed().as_millis() as u64
        } else {
            0
        };
        self.offset_ms.load(Ordering::SeqCst) + elapsed
    }

    fn unix_ms(&self) -> u64 {
        assert!(
            !self.wall_panics.load(Ordering::SeqCst),
            "wall clock failed"
        );
        NOW + self.monotonic_ms()
    }

    fn local_now(&self) -> Result<LocalDateTime, PlatformError> {
        Ok(EPOCH)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Formats,
    Read,
    Token,
}

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct ProbeState {
    reads: Vec<(ClipboardFormat, usize)>,
    fail: Option<(Step, ClipboardError)>,
    after_read: Option<Hook>,
    image_len: Option<usize>,
    panic_with: Option<&'static str>,
}

pub struct Probe {
    inner: Arc<MockClipboard>,
    state: Mutex<ProbeState>,
}

impl Probe {
    pub fn reads(&self) -> Vec<(ClipboardFormat, usize)> {
        lock(&self.state).reads.clone()
    }

    pub fn read_formats(&self) -> Vec<ClipboardFormat> {
        self.reads().into_iter().map(|(format, _)| format).collect()
    }

    pub fn forget_reads(&self) {
        lock(&self.state).reads.clear();
    }

    pub fn fail_at(&self, fail: Option<(Step, ClipboardError)>) {
        lock(&self.state).fail = fail;
    }

    pub fn after_next_read(&self, hook: impl FnOnce() + Send + 'static) {
        lock(&self.state).after_read = Some(Box::new(hook));
    }

    pub fn report_image_len(&self, len: Option<usize>) {
        lock(&self.state).image_len = len;
    }

    pub fn panic_on_read(&self, message: Option<&'static str>) {
        lock(&self.state).panic_with = message;
    }

    fn failure(&self, step: Step) -> Result<(), ClipboardError> {
        match &lock(&self.state).fail {
            Some((failing, error)) if *failing == step => Err(error.clone()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
impl ClipboardBackend for Probe {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
        self.failure(Step::Token)?;
        self.inner.change_token()
    }

    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
        self.failure(Step::Formats)?;
        self.inner.available_formats()
    }

    fn read(
        &self,
        format: &ClipboardFormat,
        max_len: usize,
    ) -> Result<Option<ClipboardRead>, ClipboardError> {
        let (panic_with, image_len, hook) = {
            let mut state = lock(&self.state);
            state.reads.push((format.clone(), max_len));
            (state.panic_with, state.image_len, state.after_read.take())
        };
        if let Some(message) = panic_with {
            panic!("{message}");
        }
        self.failure(Step::Read)?;
        let is_image = matches!(format, ClipboardFormat::Png | ClipboardFormat::Tiff);
        let read = match image_len.filter(|_| is_image) {
            Some(full_len) => Ok(Some(ClipboardRead {
                bytes: Vec::new(),
                full_len,
            })),
            None => self.inner.read(format, max_len),
        };
        if let Some(hook) = hook {
            hook();
        }
        read
    }

    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        self.inner.write(data)
    }
}

pub struct ProbeEvents {
    inner: MockClipboardEvents,
    samples: AtomicUsize,
    failing: AtomicUsize,
    sampling: AtomicBool,
    overlaps: AtomicUsize,
}

impl ProbeEvents {
    pub fn tick(&self) {
        self.inner.tick();
    }

    pub fn set_sample(&self, sample: Result<ClipSample, PlatformError>) {
        self.inner.set_sample(sample);
    }

    pub fn is_subscribed(&self) -> bool {
        self.inner.is_subscribed()
    }

    pub fn samples(&self) -> usize {
        self.samples.load(Ordering::SeqCst)
    }

    pub fn fail_next(&self, samples: usize) {
        self.failing.store(samples, Ordering::SeqCst);
    }

    pub fn overlapping_samples(&self) -> usize {
        self.overlaps.load(Ordering::SeqCst)
    }
}

impl ClipboardEvents for ProbeEvents {
    fn subscribe(&self, tick: ClipTick) -> Result<ClipSubscription, PlatformError> {
        self.inner.subscribe(tick)
    }

    fn sample(&self) -> Result<ClipSample, PlatformError> {
        if self.sampling.swap(true, Ordering::SeqCst) {
            self.overlaps.fetch_add(1, Ordering::SeqCst);
        }
        std::thread::yield_now();
        let failing = self.failing.load(Ordering::SeqCst);
        let sampled = if failing > 0 {
            self.failing.store(failing - 1, Ordering::SeqCst);
            Err(SAMPLE_FAILED)
        } else {
            self.inner.sample()
        };
        self.samples.fetch_add(1, Ordering::SeqCst);
        self.sampling.store(false, Ordering::SeqCst);
        sampled
    }
}

#[derive(Default)]
pub struct Sink {
    states: Mutex<Vec<HistoryState>>,
    texts: Mutex<Vec<ItemId>>,
}

impl Sink {
    pub fn states(&self) -> Vec<HistoryState> {
        lock(&self.states).clone()
    }

    pub fn texts_read(&self) -> Vec<ItemId> {
        lock(&self.texts).clone()
    }
}

impl HistorySink for Sink {
    fn changed(&self, state: &HistoryState) {
        lock(&self.states).push(*state);
    }

    fn text_read(&self, id: ItemId) {
        lock(&self.texts).push(id);
    }
}

pub struct Setup {
    pub fs: TestFs,
    pub real_time: bool,
    pub max_gap_ms: Option<u64>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            fs: TestFs::default(),
            real_time: false,
            max_gap_ms: Some(1_000),
        }
    }
}

pub struct Bed {
    root: tempfile::TempDir,
    pub paths: HistoryPaths,
    pub clock: Arc<TestClock>,
    pub mock: Arc<MockClipboard>,
    pub probe: Arc<Probe>,
    pub tracked: Arc<TrackedClipboard>,
    pub events: Arc<ProbeEvents>,
    pub store: Arc<HistoryStore>,
    pub settings: Arc<SettingsStore>,
    pub ui: Arc<MockUi>,
    pub sink: Arc<Sink>,
    pub sound: Arc<MockSound>,
    pub service: Arc<HistoryService>,
}

#[cfg(test)]
impl Bed {
    pub fn new() -> Self {
        Self::with(Setup::default())
    }

    pub fn watching() -> Self {
        let bed = Self::new();
        bed.watch();
        bed
    }

    pub fn with(setup: Setup) -> Self {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("history");
        let paths = HistoryPaths {
            db: dir.join("history.db"),
            images: dir.join("images"),
            thumbs: dir.join("thumbs"),
            dir,
        };
        let clock = Arc::new(TestClock {
            started: Instant::now(),
            real_time: setup.real_time,
            offset_ms: AtomicU64::new(0),
            wall_panics: AtomicBool::new(false),
        });
        let mock = Arc::new(MockClipboard::default());
        let probe = Arc::new(Probe {
            inner: mock.clone(),
            state: Mutex::default(),
        });
        let tracked = Arc::new(TrackedClipboard::new(probe.clone()));
        let events = Arc::new(ProbeEvents {
            inner: MockClipboardEvents::new(setup.max_gap_ms),
            samples: AtomicUsize::new(0),
            failing: AtomicUsize::new(0),
            sampling: AtomicBool::new(false),
            overlaps: AtomicUsize::new(0),
        });
        let store = Arc::new(HistoryStore::new(
            paths.clone(),
            Arc::new(setup.fs),
            clock.clone(),
        ));
        let (settings, _) = SettingsStore::load(
            root.path().join("settings.json"),
            Arc::new(TestFs::default()),
            clock.clone(),
            Platform::MacOs,
            &root.path().join("Pictures"),
        )
        .unwrap();
        let settings = Arc::new(settings);
        let ui = Arc::new(MockUi::new());
        let toasts = Arc::new(ToastPresenter::new(
            ui.clone(),
            Arc::new(ToastRegistry::new(Arc::new(ShotStore::new()))),
            LayoutCell::new(layout_of(vec![monitor(1, 0.0, 1440.0, 900.0, 2.0)])),
        ));
        let sink = Arc::new(Sink::default());
        let sound = Arc::new(MockSound::default());
        let service = HistoryService::new(HistoryDeps {
            clipboard: tracked.clone(),
            events: events.clone(),
            store: store.clone(),
            settings: settings.clone(),
            toasts,
            sink: sink.clone(),
            sound: sound.clone(),
            clock: clock.clone(),
        });
        let bed = Self {
            root,
            paths,
            clock,
            mock,
            probe,
            tracked,
            events,
            store,
            settings,
            ui,
            sink,
            sound,
            service,
        };
        bed.set_front(&app(EDITOR));
        bed
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    pub fn watch(&self) {
        assert_eq!(self.service.step(Wake::Signal), None);
    }

    pub fn start(&self) {
        self.service.start().unwrap();
        let started = Instant::now();
        while self.events.samples() == 0 {
            assert!(started.elapsed() < BASELINE_WAIT, "no baseline sample");
            std::thread::yield_now();
        }
    }

    pub fn set_front(&self, front: &AppIdentity) {
        self.events.set_sample(Ok(ClipSample {
            token: self.mock.change_token().unwrap(),
            apps: vec![front.clone()],
        }));
    }

    pub fn copy(&self, entries: Vec<(ClipboardFormat, Vec<u8>)>, from: &AppIdentity) {
        self.mock.copy(entries);
        self.set_front(from);
    }

    pub fn drain(&self) {
        let mut wait = self.service.step(Wake::Signal);
        while let Some(ms) = wait {
            self.clock.advance(ms);
            wait = self.service.step(Wake::Timeout);
        }
    }

    pub fn record(&self, entries: Vec<(ClipboardFormat, Vec<u8>)>) {
        self.record_from(entries, &app(EDITOR));
    }

    pub fn record_from(&self, entries: Vec<(ClipboardFormat, Vec<u8>)>, from: &AppIdentity) {
        self.events.tick();
        self.copy(entries, from);
        self.events.tick();
        self.drain();
    }

    pub fn set_clipboard(&self, change: impl FnOnce(&mut ClipboardSettings)) {
        let mut clipboard = self.settings.get().clipboard;
        change(&mut clipboard);
        self.settings.set_clipboard(clipboard);
    }

    pub fn rows(&self) -> Vec<ItemRow> {
        let all = ItemQuery {
            section: Section::All,
            text: String::new(),
            after: None,
            limit: 100,
        };
        self.store.page(&all).unwrap().rows
    }

    pub fn total(&self) -> u64 {
        self.store.counts().unwrap().total
    }

    pub fn text_of(&self, id: ItemId) -> String {
        self.store.content(id).unwrap().text.unwrap()
    }

    pub fn texts(&self) -> Vec<String> {
        self.rows().iter().map(|row| self.text_of(row.id)).collect()
    }

    pub fn files(&self) -> (usize, usize) {
        let count = |dir: &Path| fs::read_dir(dir).map_or(0, Iterator::count);
        (count(&self.paths.images), count(&self.paths.thumbs))
    }

    pub fn toasts(&self, key: ToastKey) -> usize {
        self.ui
            .calls()
            .iter()
            .filter(|call| matches!(call, UiCall::Toast { spec, .. } if spec.key == key))
            .count()
    }

    pub fn all_toasts(&self) -> usize {
        self.ui
            .calls()
            .iter()
            .filter(|call| matches!(call, UiCall::Toast { .. }))
            .count()
    }

    pub fn db(&self) -> Connection {
        Connection::open(&self.paths.db).unwrap()
    }

    pub fn wal_len(&self) -> u64 {
        let mut wal = self.paths.db.clone().into_os_string();
        wal.push("-wal");
        fs::metadata(wal).map_or(0, |file| file.len())
    }
}
