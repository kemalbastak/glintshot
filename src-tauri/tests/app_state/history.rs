use std::fs;
use std::io;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, ThreadId};

use glintshot_app::history::{HistoryEvents, start};
use glintshot_core::clipboard::{
    ChangeToken, ClipSample, ClipSubscription, ClipTick, ClipboardBackend, ClipboardEvents,
    ClipboardFormat, ClipboardKind, ClipboardWrite, PrivacyMarkers,
};
use glintshot_core::clock::Clock;
use glintshot_core::errors::PlatformError;
use glintshot_core::history::{
    Body, Classified, ClipText, HistorySink, HistoryState, ItemId, PictureFailed, Wake,
};
use glintshot_core::ocr::{ExportedPixels, OcrLine, ReadOutcome};
use glintshot_core::redact::Redacted;
use glintshot_core::store::{Counts, ItemQuery, ItemRow, NewItem, Recorded, Section};
use glintshot_core::system::AppIdentity;
use serde_json::{Value, json};
use tauri::{Listener, WebviewUrl, WebviewWindowBuilder};

use super::*;

const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 24 * HOUR_MS;
const PATIENCE: Duration = Duration::from_secs(10);
const MAIN_THREAD_LIMIT: Duration = Duration::from_secs(2);
const EXIT_LIMIT: Duration = Duration::from_millis(1_200);
const EVENT_GAP_MS: usize = 100;

fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

struct Bed {
    state: AppState,
    clock: Arc<MockClock>,
    clipboard: Arc<MockClipboard>,
    events: Arc<MockClipboardEvents>,
    _dir: tempfile::TempDir,
}

#[allow(clippy::unwrap_used)]
impl Bed {
    fn new(arrange: impl FnOnce(&mut StateParts)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(MockClock::new(0, 1_800_000_000_000, LOCAL));
        let clipboard = Arc::new(MockClipboard::default());
        let events = Arc::new(MockClipboardEvents::new(Some(1_000)));
        let mut parts = parts(dir.path(), Arc::new(MockUi::new()), None);
        parts.services.clock = clock.clone();
        parts.services.clipboard = clipboard.clone();
        parts.services.clipboard_events = events.clone();
        arrange(&mut parts);
        Self {
            state: assemble_state(parts).unwrap(),
            clock,
            clipboard,
            events,
            _dir: dir,
        }
    }

    fn watch(&self) {
        self.sample();
        assert_eq!(self.state.history.step(Wake::Signal), None);
        assert!(self.events.is_subscribed());
    }

    fn sample(&self) {
        self.events.set_sample(Ok(ClipSample {
            token: self.clipboard.change_token().unwrap(),
            apps: vec![AppIdentity {
                pid: 7,
                name: "Editor".to_owned(),
                app_id: Some("com.example.editor".to_owned()),
            }],
        }));
    }

    fn watcher_pass(&self) {
        self.sample();
        self.events.tick();
        let mut wake = Wake::Signal;
        while let Some(wait_ms) = self.state.history.step(wake) {
            self.clock.advance(wait_ms);
            wake = Wake::Timeout;
        }
    }

    fn rows(&self) -> Vec<ItemRow> {
        let everything = ItemQuery {
            section: Section::All,
            text: String::new(),
            after: None,
            limit: 100,
        };
        self.state.store.page(&everything).unwrap().rows
    }

    fn kinds(&self) -> Vec<ClipboardKind> {
        self.rows().iter().map(|row| row.kind).collect()
    }

    fn set_history(&self, enabled: bool, images: bool) {
        let mut clipboard = self.state.settings.get().clipboard;
        clipboard.enabled = enabled;
        clipboard.types.image = images;
        self.state.settings.set_clipboard(clipboard);
    }
}

#[allow(clippy::unwrap_used)]
fn capture(state: &AppState, copy: bool) -> (bool, usize) {
    let meta = FinishMeta {
        capture: CaptureId(1),
        monitor: MonitorId(1),
        width: 2,
        height: 1,
        action: FinishAction::Done,
        rect: PhysRect {
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        },
        source: FinishSource::Area,
    };
    let patch = glintshot_core::settings::SettingsPatch::SetCopyToClipboard(copy);
    state.settings.apply(patch).unwrap();
    let shot = state.post.build_shot(&meta, vec![9; 8], None).unwrap();
    let report = state.post.run(&shot, FinishAction::Done, None);
    assert!(report.card_shown);
    (report.copied, report.errors.len())
}

fn plain(text: &str) -> Vec<(ClipboardFormat, Vec<u8>)> {
    vec![(ClipboardFormat::PlainText, text.as_bytes().to_vec())]
}

fn old_text() -> NewItem {
    NewItem {
        item: Classified {
            kind: ClipboardKind::Text,
            body: Body::Text(ClipText::limited("long ago".to_owned(), 8)),
            html: None,
            rtf: None,
            title: None,
        },
        source: None,
        sensitive: None,
        scale: None,
    }
}

#[test]
fn a_capture_is_one_screenshot_row_with_and_without_the_copy() {
    for copy in [true, false] {
        let bed = Bed::new(|_| {});
        bed.watch();
        assert_eq!(capture(&bed.state, copy), (copy, 0));
        bed.watcher_pass();
        assert_eq!(bed.kinds(), [ClipboardKind::Screenshot], "copy {copy}");
    }
}

#[test]
fn a_capture_leaves_nothing_while_saving_or_images_are_off() {
    for (enabled, images) in [(false, true), (true, false)] {
        let bed = Bed::new(|_| {});
        bed.set_history(enabled, images);
        assert_eq!(capture(&bed.state, true), (true, 0));
        assert!(!bed.state.paths.history.exists(), "{enabled} {images}");
    }
}

#[test]
fn a_history_that_cannot_open_changes_neither_the_capture_nor_the_start() {
    let bed = Bed::new(|parts| {
        fs::create_dir_all(&parts.paths.data).unwrap();
        fs::write(&parts.paths.history, b"in the way").unwrap();
    });
    assert_eq!(capture(&bed.state, true), (true, 0));
    let ((), log) = logged(|| deliver(&bed.state, ScheduledEvent::HistoryCleanup));
    assert!(log.contains("WARN"), "{log}");
    assert!(log.contains("history_cleanup_failed"), "{log}");
    start(&bed.state);
    until("the recorder listens", || bed.events.is_subscribed());
    bed.state.history.stop();
}

#[test]
fn every_writer_of_the_app_is_known_to_the_recorder() {
    let words = OcrLine {
        text: Redacted::new("read from the screen".to_owned()),
        bounds: PhysRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        },
        words: Vec::new(),
    };
    let bed = Bed::new(|parts| {
        let found = OcrOutput { lines: vec![words] };
        parts.services.ocr = Arc::new(MockOcr::new(Vec::new(), Ok(found)));
    });
    bed.watch();
    let state = &bed.state;

    let mode = CaptureMode::Area;
    state
        .driver
        .dispatch(ControllerEvent::Trigger { mode })
        .unwrap();
    let reading = state.driver.active_capture().unwrap();
    let guard = state.driver.begin_reading(reading, 10_000);
    let guard = guard.unwrap().unwrap();
    let image = ExportedPixels {
        width: 64,
        height: 64,
        rgba: Arc::new(vec![255; 64 * 64 * 4]),
    };
    let read = state.reader.read(guard, image, &[]);
    assert_eq!(read, ReadOutcome::Copied { chars: 20 });
    bed.watcher_pass();
    assert_eq!(bed.kinds(), [], "text of a capture");

    let shot = state.shots.get(card_shot(state)).unwrap();
    state.store.delete(bed.rows()[0].id).unwrap();
    state.post.copy_shot(&shot).unwrap();
    bed.watcher_pass();
    assert_eq!(bed.kinds(), [], "copy of a shown shot");

    let own = ClipboardWrite {
        entries: vec![(ClipboardFormat::PlainText, b"own")],
        markers: PrivacyMarkers::default(),
    };
    state.platform.clipboard.write(&own).unwrap();
    bed.watcher_pass();
    assert_eq!(bed.kinds(), [], "platform clipboard");

    bed.clipboard.copy(plain("own"));
    bed.watcher_pass();
    assert_eq!(bed.kinds(), [ClipboardKind::Text], "another app");
}

struct CallerClock {
    inner: Arc<MockClock>,
    callers: Arc<Mutex<Vec<ThreadId>>>,
}

#[allow(clippy::unwrap_used)]
impl Clock for CallerClock {
    fn monotonic_ms(&self) -> u64 {
        self.inner.monotonic_ms()
    }

    fn unix_ms(&self) -> u64 {
        self.callers.lock().unwrap().push(thread::current().id());
        self.inner.unix_ms()
    }

    fn local_now(&self) -> Result<LocalDateTime, PlatformError> {
        self.inner.local_now()
    }
}

#[test]
fn the_history_is_cleaned_at_the_start_and_again_every_hour_with_one_timer() {
    let scheduler = Arc::new(MockScheduler::new());
    let clock = Arc::new(MockClock::new(0, 1_800_000_000_000, LOCAL));
    let callers = Arc::new(Mutex::new(Vec::new()));
    let bed = Bed::new(|parts| {
        parts.scheduler = scheduler.clone();
        parts.services.clock = Arc::new(CallerClock {
            inner: clock.clone(),
            callers: callers.clone(),
        });
    });
    assert!(!bed.state.paths.history.exists());
    let total = || bed.state.store.counts().unwrap().total;
    bed.state.store.record(old_text()).unwrap();
    clock.advance(31 * DAY_MS);
    callers.lock().unwrap().clear();

    start(&bed.state);
    until("the first cleanup", || total() == 0);
    assert!(!callers.lock().unwrap().contains(&thread::current().id()));
    let timer = [(HOUR_MS, ScheduledEvent::HistoryCleanup)];
    assert_eq!(scheduler.scheduled(), timer);

    for _ in 0..2 {
        bed.state.store.record(old_text()).unwrap();
        clock.advance(31 * DAY_MS);
        let due = scheduler.fire_next().unwrap();
        deliver(&bed.state, due);
        assert_eq!(total(), 0);
        assert_eq!(scheduler.scheduled(), timer);
    }
    bed.state.history.stop();
}

#[test]
fn an_item_the_history_let_go_leaves_the_queue() {
    type LetGo = fn(&Bed, ItemId);
    let too_old: LetGo = |bed, _| {
        bed.clock.advance(31 * DAY_MS);
        bed.state.history.cleanup();
    };
    let gone_before_a_copy: LetGo = |bed, id| {
        bed.state.store.delete(id).unwrap();
        capture(&bed.state, false);
    };
    for (case, let_go) in [("cleanup", too_old), ("a new item", gone_before_a_copy)] {
        let bed = Bed::new(|_| {});
        capture(&bed.state, false);
        let kept = bed.rows()[0].id;
        bed.state.store.set_pinned(kept, true).unwrap();
        let Ok(Recorded::Inserted(old)) = bed.state.store.record(old_text()) else {
            panic!("the text is new");
        };
        for id in [old, kept] {
            bed.state.shelf.toggle_queued(id).unwrap();
        }
        let_go(&bed, old);
        assert_eq!(bed.state.shelf.queue(), [kept], "{case}");
    }
}

#[cfg(unix)]
#[test]
fn the_history_folder_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let bed = Bed::new(|_| {});
    capture(&bed.state, false);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let folder = &bed.state.paths.history;
    assert!(folder.starts_with(&bed.state.paths.data));
    assert_eq!(mode(folder), 0o700);
    assert_eq!(mode(&folder.join("history.db")), 0o600);
}

#[allow(clippy::unwrap_used)]
fn app_with(state: AppState) -> tauri::App<MockRuntime> {
    build_app(mock_builder(), Some(TestDeps { state }))
        .build(mock_context(noop_assets()))
        .unwrap()
}

#[test]
fn the_exit_ends_the_recorder_and_empties_the_write_ahead_log() {
    let Bed {
        state,
        events,
        _dir: dir,
        ..
    } = Bed::new(|_| {});
    let wal = state.paths.history.join("history.db-wal");
    let history = Arc::clone(&state.history);
    start(&state);
    until("the recorder listens", || events.is_subscribed());
    capture(&state, false);
    assert!(fs::metadata(&wal).unwrap().len() > 0);

    let app = app_with(state);
    on_exit(app.handle());
    assert!(!events.is_subscribed());
    assert_eq!(history.step(Wake::Signal), None);
    // The exit waits only so long for the stop thread, which may still be emptying the log.
    until("the write-ahead log is empty", || {
        fs::metadata(&wal).unwrap().len() == 0
    });
    let ((), log) = logged(|| on_exit(app.handle()));
    assert_eq!(log, "");
    drop(dir);
}

struct BusyMainThread {
    asked: Sender<()>,
    answer: Mutex<Receiver<()>>,
}

#[allow(clippy::unwrap_used)]
impl ClipboardEvents for BusyMainThread {
    fn subscribe(&self, _tick: ClipTick) -> Result<ClipSubscription, PlatformError> {
        Ok(ClipSubscription {
            max_gap_ms: None,
            guard: Box::new(()),
        })
    }

    fn sample(&self) -> Result<ClipSample, PlatformError> {
        self.asked.send(()).unwrap();
        match self.answer.lock().unwrap().recv_timeout(MAIN_THREAD_LIMIT) {
            Ok(()) => Ok(ClipSample {
                token: ChangeToken(0),
                apps: Vec::new(),
            }),
            Err(_) => Err(PlatformError::Unavailable {
                operation: "main_thread",
            }),
        }
    }
}

#[test]
fn the_exit_does_not_wait_for_a_recorder_that_waits_for_the_main_thread() {
    let (asked, asking) = channel();
    let (answers, answer) = channel();
    let bed = Bed::new(|parts| {
        parts.services.clipboard_events = Arc::new(BusyMainThread {
            asked,
            answer: Mutex::new(answer),
        });
    });
    let history = Arc::clone(&bed.state.history);
    let held = Arc::strong_count(&history);
    let drag_folder = bed.state.paths.drag.clone();
    start(&bed.state);
    asking.recv_timeout(PATIENCE).unwrap();
    drag(&bed.state, card_shot(&bed.state));

    let app = app_with(bed.state);
    let started = Instant::now();
    let ((), log) = logged(|| on_exit(app.handle()));
    let waited = started.elapsed();
    assert!(waited < EXIT_LIMIT, "{waited:?}");
    assert!(log.contains("WARN"), "{log}");
    assert!(log.contains("history_stop_slow"), "{log}");
    assert_eq!(files_in(&drag_folder), [] as [PathBuf; 0]);
    answers.send(()).unwrap();
    until("the recorder ends", || Arc::strong_count(&history) == held);
}

const NEVER: Duration = Duration::from_secs(30);

struct Reading {
    bed: Bed,
    reader: Arc<MockPictureReader>,
    sink: Arc<MockHistorySink>,
}

#[allow(clippy::unwrap_used)]
impl Reading {
    fn new() -> Self {
        let reader = Arc::new(MockPictureReader::default());
        let sink = Arc::new(MockHistorySink::default());
        let bed = Bed::new(|parts| {
            parts.picture_reader = reader.clone();
            parts.history = sink.clone();
            parts.system_locale = Some("tr-TR".to_owned());
        });
        Self { bed, reader, sink }
    }

    fn reads_as(&self, words: &'static str) {
        self.reader.answer(move |_, _| Ok(Some(words.to_owned())));
    }

    fn reads_until_stopped(&self) -> Arc<Mutex<Vec<&'static str>>> {
        let steps = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&steps);
        self.reader.answer(move |_, go_on| {
            seen.lock().unwrap().push("started");
            let started = Instant::now();
            while go_on() && started.elapsed() < NEVER {
                thread::sleep(Duration::from_millis(2));
            }
            seen.lock().unwrap().push("stopped");
            Err(PictureFailed::Stopped)
        });
        steps
    }

    fn until_told(&self, pictures: usize) {
        until("the picture was read", || {
            self.sink.texts_read().len() == pictures
        });
    }

    fn found(&self, words: &str) -> usize {
        let query = ItemQuery {
            section: Section::All,
            text: words.to_owned(),
            after: None,
            limit: 10,
        };
        self.bed.state.store.page(&query).unwrap().rows.len()
    }
}

#[test]
fn a_recorded_picture_is_read_in_the_background_in_the_language_of_the_app() {
    let reading = Reading::new();
    reading.reads_as("lantern");
    start(&reading.bed.state);
    capture(&reading.bed.state, false);
    reading.until_told(1);
    assert_eq!(reading.sink.texts_read(), [reading.bed.rows()[0].id]);
    assert_eq!(reading.found("lantern"), 1);
    assert_eq!(reading.reader.languages()[0].app, Locale::Tr);
    reading.bed.state.history.stop();
}

#[test]
fn pictures_that_wait_are_read_after_the_start() {
    let reading = Reading::new();
    let state = &reading.bed.state;
    capture(state, false);
    state.pictures.wake();
    until("the reader was asked", || {
        !reading.reader.reads().is_empty()
    });
    reading.reads_as("lantern");

    start(state);
    reading.until_told(1);
    state.history.stop();
}

#[test]
fn a_capture_stops_the_reading_and_its_end_starts_it_again() {
    let reading = Reading::new();
    let state = &reading.bed.state;
    let steps = reading.reads_until_stopped();
    capture(state, false);
    start(state);
    until("the read", || steps.lock().unwrap().len() == 1);

    let mode = CaptureMode::Area;
    let trigger = ControllerEvent::Trigger { mode };
    state.driver.dispatch(trigger).unwrap();
    until("the read was stopped", || steps.lock().unwrap().len() == 2);
    reading.reads_as("lantern");

    let capture = state.driver.active_capture().unwrap();
    let cancel = ControllerEvent::Cancel { capture };
    state.driver.dispatch(cancel).unwrap();
    reading.until_told(1);
    state.history.stop();
}

#[test]
fn the_exit_ends_a_read() {
    let reading = Reading::new();
    let steps = reading.reads_until_stopped();
    let Reading { bed, sink, .. } = reading;
    let Bed {
        state, _dir: dir, ..
    } = bed;
    capture(&state, false);
    state.pictures.wake();
    until("the read", || steps.lock().unwrap().len() == 1);

    let app = app_with(state);
    on_exit(app.handle());
    assert_eq!(*steps.lock().unwrap(), ["started", "stopped"]);
    assert_eq!(sink.texts_read(), []);
    drop(dir);
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

#[allow(clippy::unwrap_used)]
impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[allow(clippy::unwrap_used)]
fn logged<T>(work: impl FnOnce() -> T) -> (T, String) {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .with_writer(move || writer.clone())
        .finish();
    let result = tracing::subscriber::with_default(subscriber, work);
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    (result, text)
}

fn history_state(total: u64) -> HistoryState {
    HistoryState {
        counts: Counts {
            total,
            pinned: 1,
            kept: 2,
            old_copy: false,
        },
        read_denied: true,
    }
}

#[allow(clippy::unwrap_used)]
fn heard(app: &tauri::App<MockRuntime>) -> Arc<Mutex<Vec<Value>>> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&heard);
    app.listen_any("history:changed", move |event| {
        let state = serde_json::from_str(event.payload()).unwrap();
        sink.lock().unwrap().push(state);
    });
    heard
}

#[allow(clippy::unwrap_used)]
fn open_settings(app: &tauri::App<MockRuntime>) {
    WebviewWindowBuilder::new(app, "settings", WebviewUrl::default())
        .build()
        .unwrap();
}

#[test]
fn a_change_is_told_to_an_open_settings_window_only() {
    let app = tauri::test::mock_app();
    let heard = heard(&app);
    let bed = Bed::new(|parts| {
        parts.history = Arc::new(HistoryEvents::new(app.handle().clone()));
    });
    capture(&bed.state, false);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(*heard.lock().unwrap(), [] as [Value; 0]);

    open_settings(&app);
    capture(&bed.state, false);
    until("the event", || !heard.lock().unwrap().is_empty());
    assert_eq!(
        *heard.lock().unwrap(),
        [json!({"total": 1, "pinned": 0, "kept": 0, "oldCopy": false, "readDenied": false})]
    );
}

#[test]
fn many_changes_are_told_at_most_every_100_ms_and_the_last_one_always() {
    let app = tauri::test::mock_app();
    let heard = heard(&app);
    open_settings(&app);
    let events = HistoryEvents::new(app.handle().clone());
    let started = Instant::now();
    for total in 1..=50 {
        events.changed(&history_state(total));
        thread::sleep(Duration::from_millis(5));
    }
    let last = json!({"total": 50, "pinned": 1, "kept": 2, "oldCopy": false, "readDenied": true});
    until("the last state", || {
        heard.lock().unwrap().last() == Some(&last)
    });
    let most = started.elapsed().as_millis() as usize / EVENT_GAP_MS + 1;
    let told = heard.lock().unwrap().len();
    assert!((2..=most).contains(&told), "{told} of at most {most}");
}
