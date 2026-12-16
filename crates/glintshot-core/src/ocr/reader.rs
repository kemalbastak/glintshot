use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use tracing::dispatcher;

use super::{
    OCR_MIN_SIDE, OCR_TILE_SIDE, OcrEngine, OcrError, OcrRequest, TilePlanError, join_lines,
    merge_lines, request_languages, tile_plan, time_limit_ms,
};
use crate::capture::CaptureId;
use crate::capture::controller::{ReadState, ToastKey};
use crate::capture::driver::{CaptureDriver, ReadGuard};
use crate::clipboard::{ClipboardBackend, ClipboardFormat, ClipboardWrite, PrivacyMarkers};
use crate::clock::Clock;
use crate::i18n::{Locale, resolve};
use crate::redact::Redacted;
use crate::settings::SettingsStore;
use crate::spans::SPAN_OCR;
use crate::system::SoundPlayer;

pub const OCR_STUCK_MS: u64 = 30_000;

const WAIT_STEP: Duration = Duration::from_millis(50);
const ENGINE_THREAD: &str = "glintshot-ocr";

pub struct ExportedPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOutcome {
    Copied { chars: u64 },
    NoText,
    TooLarge,
    NoEngine,
    Busy,
    Failed,
    ClipboardFailed,
    TimedOut,
    Cancelled,
}

impl ReadOutcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Copied { .. } => "copied",
            Self::NoText => "no-text",
            Self::TooLarge => "too-large",
            Self::NoEngine => "no-engine",
            Self::Busy => "busy",
            Self::Failed => "failed",
            Self::ClipboardFailed => "clipboard-failed",
            Self::TimedOut => "timed-out",
            Self::Cancelled => "cancelled",
        }
    }

    fn toast(self) -> Option<ToastKey> {
        match self {
            Self::Copied { .. } => Some(ToastKey::TextCopied),
            Self::NoText => Some(ToastKey::NoTextFound),
            Self::TooLarge => Some(ToastKey::OcrTooLarge),
            Self::NoEngine => Some(ToastKey::OcrNoEngine),
            Self::Busy => Some(ToastKey::OcrBusy),
            Self::Failed => Some(ToastKey::OcrFailed),
            Self::ClipboardFailed => Some(ToastKey::ClipboardFailed),
            Self::TimedOut | Self::Cancelled => None,
        }
    }
}

impl From<TilePlanError> for ReadOutcome {
    fn from(error: TilePlanError) -> Self {
        match error {
            TilePlanError::Empty => Self::NoText,
            TilePlanError::TooLarge => Self::TooLarge,
        }
    }
}

impl From<OcrError> for ReadOutcome {
    fn from(error: OcrError) -> Self {
        match error {
            OcrError::NoEngine | OcrError::LanguageUnavailable => Self::NoEngine,
            OcrError::ImageTooLarge => Self::TooLarge,
            OcrError::Cancelled | OcrError::Panicked | OcrError::Platform(_) => Self::Failed,
        }
    }
}

pub fn read_limit_ms(width: u32, height: u32) -> u64 {
    let tiles = tile_plan(width, height, OCR_TILE_SIDE).map_or(1, |plan| plan.tiles.len());
    time_limit_ms(tiles)
}

struct RunningTile {
    since_ms: u64,
    is_reported: bool,
}

#[derive(Default)]
struct Slot(Mutex<Option<RunningTile>>);

impl Slot {
    fn tile(&self) -> MutexGuard<'_, Option<RunningTile>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(self: &Arc<Self>, now_ms: u64) -> Option<SlotHold> {
        let mut tile = self.tile();
        if tile.is_some() {
            return None;
        }
        *tile = Some(RunningTile {
            since_ms: now_ms,
            is_reported: false,
        });
        Some(SlotHold(Arc::clone(self)))
    }

    fn report_stuck(&self, now_ms: u64) -> bool {
        let mut tile = self.tile();
        let Some(tile) = tile.as_mut() else {
            return false;
        };
        let is_stuck = now_ms.saturating_sub(tile.since_ms) > OCR_STUCK_MS;
        if is_stuck && !tile.is_reported {
            tile.is_reported = true;
            tracing::warn!(code = "ocr_stuck");
        }
        is_stuck
    }
}

struct SlotHold(Arc<Slot>);

impl SlotHold {
    fn tile_started(&self, now_ms: u64) {
        *self.0.tile() = Some(RunningTile {
            since_ms: now_ms,
            is_reported: false,
        });
    }
}

impl Drop for SlotHold {
    fn drop(&mut self) {
        *self.0.tile() = None;
    }
}

fn caught<T>(work: impl FnOnce() -> Result<T, ReadOutcome>) -> Result<T, ReadOutcome> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_payload| {
        tracing::error!(code = "ocr_panicked");
        Err(ReadOutcome::Failed)
    })
}

fn still_reading(driver: &CaptureDriver, capture: CaptureId) -> Result<(), ReadOutcome> {
    match driver.read_state(capture) {
        ReadState::Reading => Ok(()),
        ReadState::TimedOut => Err(ReadOutcome::TimedOut),
        ReadState::Ended => Err(ReadOutcome::Cancelled),
    }
}

struct FoundText {
    text: Option<Redacted<String>>,
    tiles: usize,
    lines: usize,
}

struct EngineJob {
    engine: Arc<dyn OcrEngine>,
    driver: Arc<CaptureDriver>,
    clock: Arc<dyn Clock>,
    capture: CaptureId,
    image: ExportedPixels,
    app_language: Locale,
    system_languages: Vec<String>,
}

impl EngineJob {
    fn run(&self, slot: &SlotHold) -> Result<FoundText, ReadOutcome> {
        let ExportedPixels {
            width,
            height,
            rgba,
        } = &self.image;
        let supported = self.logged(self.engine.supported_languages())?;
        let languages = request_languages(self.app_language, &self.system_languages, &supported);
        let side = self.logged(self.engine.max_side())?;
        let plan = tile_plan(*width, *height, side)?;
        let mut parts = Vec::with_capacity(plan.tiles.len());
        for tile in &plan.tiles {
            self.still_reading()?;
            slot.tile_started(self.clock.monotonic_ms());
            let request = OcrRequest {
                pixels: rgba,
                stride: *width * 4,
                tile: tile.rect,
                languages: &languages,
                word_seams: &tile.word_seams(*width),
            };
            let is_cancelled = || self.still_reading().is_err();
            let answer = self.engine.recognize(&request, &is_cancelled);
            self.still_reading()?;
            parts.push((*tile, self.logged(answer)?));
        }
        let lines = merge_lines(parts);
        Ok(FoundText {
            text: join_lines(&lines),
            tiles: plan.tiles.len(),
            lines: lines.len(),
        })
    }

    fn still_reading(&self) -> Result<(), ReadOutcome> {
        still_reading(&self.driver, self.capture)
    }

    fn logged<T>(&self, answer: Result<T, OcrError>) -> Result<T, ReadOutcome> {
        answer.map_err(|error| {
            tracing::warn!(code = "ocr_failed", error = %error);
            error.into()
        })
    }
}

#[derive(Default)]
struct ReadNumbers {
    tiles: usize,
    lines: usize,
    waited_ms: u64,
    ocr_ms: u64,
}

pub struct TextReaderDeps {
    pub engine: Arc<dyn OcrEngine>,
    pub driver: Arc<CaptureDriver>,
    pub clipboard: Arc<dyn ClipboardBackend>,
    pub sound: Arc<dyn SoundPlayer>,
    pub settings: Arc<SettingsStore>,
    pub clock: Arc<dyn Clock>,
}

pub struct TextReader {
    deps: TextReaderDeps,
    slot: Arc<Slot>,
}

impl TextReader {
    pub fn new(deps: TextReaderDeps) -> Self {
        Self {
            deps,
            slot: Arc::default(),
        }
    }

    pub fn read(
        &self,
        guard: ReadGuard,
        image: ExportedPixels,
        system_languages: &[String],
    ) -> ReadOutcome {
        let pixels = u64::from(image.width) * u64::from(image.height);
        let mut numbers = ReadNumbers::default();
        let span = tracing::info_span!(SPAN_OCR, pixels);
        let answer = span.in_scope(|| {
            caught(|| self.find_text(guard.capture(), image, system_languages, &mut numbers))
        });
        let outcome = self.settle(&guard, answer);
        tracing::info!(
            outcome = outcome.as_str(),
            pixels,
            tiles = numbers.tiles,
            lines = numbers.lines,
            waited_ms = numbers.waited_ms,
            ocr_ms = numbers.ocr_ms,
            "ocr_done"
        );
        outcome
    }

    fn settle(
        &self,
        guard: &ReadGuard,
        answer: Result<Option<Redacted<String>>, ReadOutcome>,
    ) -> ReadOutcome {
        let outcome = match guard.finish() {
            Ok(true) => match answer {
                Ok(Some(text)) => caught(|| self.copy(&text)).unwrap_or_else(|failed| failed),
                Ok(None) => ReadOutcome::NoText,
                Err(outcome) => outcome,
            },
            Ok(false) => {
                let ended = still_reading(&self.deps.driver, guard.capture());
                return ended.err().unwrap_or(ReadOutcome::Cancelled);
            }
            Err(error) => {
                tracing::error!(code = "ocr_finish_failed", error = %error);
                ReadOutcome::Failed
            }
        };
        if let Some(toast) = outcome.toast() {
            self.deps.driver.show_toast(toast);
        }
        outcome
    }

    fn copy(&self, text: &Redacted<String>) -> Result<ReadOutcome, ReadOutcome> {
        let text = text.expose();
        let write = ClipboardWrite {
            entries: vec![(ClipboardFormat::PlainText, text.as_bytes())],
            markers: PrivacyMarkers::default(),
        };
        self.deps.clipboard.write(&write).map_err(|error| {
            tracing::warn!(code = "ocr_clipboard_failed", error = %error);
            ReadOutcome::ClipboardFailed
        })?;
        if self.deps.settings.get().general.after_capture.play_sound
            && let Err(error) = self.deps.sound.play_shutter()
        {
            tracing::warn!(code = "sound_failed", error = %error);
        }
        Ok(ReadOutcome::Copied {
            chars: text.chars().count() as u64,
        })
    }

    fn find_text(
        &self,
        capture: CaptureId,
        image: ExportedPixels,
        system_languages: &[String],
        numbers: &mut ReadNumbers,
    ) -> Result<Option<Redacted<String>>, ReadOutcome> {
        let plan = tile_plan(image.width, image.height, OCR_TILE_SIDE)?;
        if image.width.min(image.height) < OCR_MIN_SIDE {
            return Ok(None);
        }
        numbers.tiles = plan.tiles.len();
        let arrived_ms = self.now_ms();
        let slot = self.wait_for_slot(capture, arrived_ms);
        let started_ms = self.now_ms();
        numbers.waited_ms = started_ms.saturating_sub(arrived_ms);
        let language = &self.deps.settings.get().general.language;
        let job = EngineJob {
            engine: Arc::clone(&self.deps.engine),
            driver: Arc::clone(&self.deps.driver),
            clock: Arc::clone(&self.deps.clock),
            capture,
            image,
            app_language: resolve(language, system_languages.first().map(String::as_str)),
            system_languages: system_languages.to_vec(),
        };
        let found = self.run_engine(job, slot?);
        numbers.ocr_ms = self.now_ms().saturating_sub(started_ms);
        let found = found?;
        numbers.tiles = found.tiles;
        numbers.lines = found.lines;
        Ok(found.text)
    }

    fn wait_for_slot(&self, capture: CaptureId, arrived_ms: u64) -> Result<SlotHold, ReadOutcome> {
        if self.slot.report_stuck(arrived_ms) {
            return Err(ReadOutcome::Busy);
        }
        loop {
            still_reading(&self.deps.driver, capture)?;
            if let Some(hold) = self.slot.take(self.now_ms()) {
                return Ok(hold);
            }
            self.slot.report_stuck(self.now_ms());
            thread::sleep(WAIT_STEP);
        }
    }

    fn run_engine(&self, job: EngineJob, slot: SlotHold) -> Result<FoundText, ReadOutcome> {
        let capture = job.capture;
        let (sender, answers) = mpsc::channel();
        let work = move || {
            let answer = caught(|| job.run(&slot));
            drop(job);
            drop(slot);
            if sender.send(answer).is_err() {
                tracing::debug!("ocr_answer_dropped");
            }
        };
        let span = tracing::Span::current();
        let subscriber = dispatcher::get_default(Clone::clone);
        thread::Builder::new()
            .name(ENGINE_THREAD.to_owned())
            .spawn(move || dispatcher::with_default(&subscriber, || span.in_scope(work)))
            .map_err(|error| {
                tracing::error!(code = "ocr_thread_failed", error = %error);
                ReadOutcome::Failed
            })?;
        loop {
            match answers.recv_timeout(WAIT_STEP) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Disconnected) => return Err(ReadOutcome::Failed),
                Err(RecvTimeoutError::Timeout) => {
                    still_reading(&self.deps.driver, capture)?;
                    self.slot.report_stuck(self.now_ms());
                }
            }
        }
    }

    fn now_ms(&self) -> u64 {
        self.deps.clock.monotonic_ms()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::capture::CaptureId;
    use crate::capture::controller::{CaptureMode, ControllerConfig, ControllerEvent, ToastKey};
    use crate::capture::layout_cell::LayoutCell;
    use crate::capture::mock::{DriverMocks, layout_of, monitor};
    use crate::clipboard::{ClipboardError, ClipboardFormat, PrivacyMarkers};
    use crate::errors::PlatformError;
    use crate::geometry::PhysRect;
    use crate::ocr::mock::{MockOcr, OcrScript};
    use crate::ocr::{OcrError, OcrLine, OcrOutput, OcrRequest, OcrWord};
    use crate::post_capture::AfterCapture;
    use crate::post_capture::mock::PostCaptureMocks;
    use crate::redact::Redacted;
    use crate::settings::{LanguagePref, SettingsPatch};
    use crate::spans::trace_capture::capture_trace;
    use crate::ui_port::ScheduledEvent;
    use crate::ui_port::mock::{UiCall, UiMethod};

    const ANSWERED: Duration = Duration::from_secs(10);
    const POLL: Duration = Duration::from_millis(5);
    const STILL_RUNNING: Duration = Duration::from_millis(150);

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysRect {
        PhysRect {
            x,
            y,
            width,
            height,
        }
    }

    fn line(text: &str, bounds: PhysRect) -> OcrLine {
        OcrLine {
            text: Redacted::new(text.to_owned()),
            bounds,
            words: Vec::new(),
        }
    }

    fn found(lines: &[&str]) -> OcrOutput {
        OcrOutput {
            lines: (0..)
                .zip(lines)
                .map(|(index, text)| line(text, rect(0, index * 30, 90, 20)))
                .collect(),
        }
    }

    fn page(width: u32, height: u32) -> ExportedPixels {
        ExportedPixels {
            width,
            height,
            rgba: Arc::new(vec![7; width as usize * height as usize * 4]),
        }
    }

    fn languages() -> Vec<String> {
        ["en-US", "tr-TR"].map(str::to_owned).to_vec()
    }

    fn eventually(done: impl Fn() -> bool) {
        let tries = ANSWERED.as_millis() / POLL.as_millis();
        let came = (0..tries).any(|_| {
            thread::sleep(POLL);
            done()
        });
        assert!(came, "nothing happened within {ANSWERED:?}");
    }

    struct Running {
        capture: CaptureId,
        limit_ms: u64,
        answer: Receiver<ReadOutcome>,
    }

    impl Running {
        fn outcome(&self) -> ReadOutcome {
            self.answer.recv_timeout(ANSWERED).unwrap()
        }

        fn assert_waits(&self) {
            let answer = self.answer.recv_timeout(STILL_RUNNING);
            assert_eq!(answer, Err(RecvTimeoutError::Timeout));
        }
    }

    struct Rig {
        mocks: DriverMocks,
        post: PostCaptureMocks,
        engine: Arc<MockOcr>,
        driver: Arc<CaptureDriver>,
        reader: Arc<TextReader>,
    }

    impl Rig {
        fn new() -> Self {
            let engine = Arc::new(MockOcr::new(languages(), Ok(found(&["text"]))));
            Self::with_engine(Arc::clone(&engine) as Arc<dyn OcrEngine>, engine)
        }

        fn with_engine(used: Arc<dyn OcrEngine>, engine: Arc<MockOcr>) -> Self {
            let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
            let mocks = DriverMocks::new(layout.clone(), 77);
            let post = PostCaptureMocks::new(&mocks, layout.clone());
            let driver = Arc::new(CaptureDriver::new(
                mocks.deps(Arc::new(|_| {})),
                ControllerConfig::default(),
                LayoutCell::new(layout),
            ));
            let reader = Arc::new(TextReader::new(TextReaderDeps {
                engine: used,
                driver: Arc::clone(&driver),
                clipboard: post.clipboard.clone(),
                sound: post.sound.clone(),
                settings: Arc::clone(&post.settings),
                clock: mocks.clock.clone(),
            }));
            Self {
                mocks,
                post,
                engine,
                driver,
                reader,
            }
        }

        fn begin(&self, limit_ms: u64) -> ReadGuard {
            self.mocks.clock.advance(301);
            self.driver
                .dispatch(ControllerEvent::Trigger {
                    mode: CaptureMode::Text,
                })
                .unwrap();
            let capture = self.driver.active_capture().unwrap();
            self.driver
                .begin_reading(capture, limit_ms)
                .unwrap()
                .unwrap()
        }

        fn read(&self, image: ExportedPixels) -> ReadOutcome {
            let guard = self.begin(read_limit_ms(image.width, image.height));
            self.reader.read(guard, image, &languages())
        }

        fn start(&self, width: u32, height: u32) -> Running {
            let limit_ms = read_limit_ms(width, height);
            let guard = self.begin(limit_ms);
            let capture = guard.capture();
            let reader = Arc::clone(&self.reader);
            let (send, answer) = mpsc::channel();
            thread::spawn(move || send.send(reader.read(guard, page(width, height), &languages())));
            Running {
                capture,
                limit_ms,
                answer,
            }
        }

        fn wait_asked(&self, tiles: usize) {
            eventually(|| self.engine.requests().len() >= tiles);
        }

        fn cancel(&self, read: &Running) {
            let capture = read.capture;
            self.driver
                .dispatch(ControllerEvent::Cancel { capture })
                .unwrap();
        }

        fn reach_the_limit(&self, read: &Running) {
            let capture = read.capture;
            let armed = (read.limit_ms, ScheduledEvent::ReadTimeout { capture });
            assert!(self.mocks.scheduler.scheduled().contains(&armed));
            self.mocks.clock.advance(read.limit_ms);
            self.driver
                .dispatch(ControllerEvent::ReadTimeout { capture })
                .unwrap();
        }

        fn toasts(&self) -> Vec<ToastKey> {
            let toast = |call| match call {
                UiCall::Toast { spec, .. } => Some(spec.key),
                _ => None,
            };
            self.mocks
                .ui
                .calls()
                .into_iter()
                .filter_map(toast)
                .collect()
        }

        fn copied(&self) -> Vec<String> {
            self.post
                .clipboard
                .writes()
                .into_iter()
                .map(|mut record| {
                    assert_eq!(record.markers, PrivacyMarkers::default());
                    assert_eq!(record.entries.len(), 1);
                    let (format, bytes) = record.entries.remove(0);
                    assert_eq!(format, ClipboardFormat::PlainText);
                    String::from_utf8(bytes).unwrap()
                })
                .collect()
        }
    }

    #[test]
    fn each_answer_has_its_outcome_toast_and_clipboard() {
        use ReadOutcome as O;
        let platform = OcrError::Platform(PlatformError::Unavailable { operation: "ocr" });
        let long = "x".repeat(1_024 * 1_024);
        let chars = |chars| O::Copied { chars };
        let cases: [(_, _, _, _, &[&str]); 12] = [
            (
                "three lines",
                OcrScript::Answer(Ok(found(&["ışık  ", "l2", "l3 "]))),
                chars(10),
                ToastKey::TextCopied,
                &["ışık\nl2\nl3"],
            ),
            (
                "1 MB",
                OcrScript::Answer(Ok(found(&[&long]))),
                chars(1_024 * 1_024),
                ToastKey::TextCopied,
                &[&long],
            ),
            (
                "no line",
                OcrScript::Answer(Ok(OcrOutput::default())),
                O::NoText,
                ToastKey::NoTextFound,
                &[],
            ),
            (
                "blank lines",
                OcrScript::Answer(Ok(found(&[" ", "\t"]))),
                O::NoText,
                ToastKey::NoTextFound,
                &[],
            ),
            (
                "too large for the engine",
                OcrScript::Answer(Err(OcrError::ImageTooLarge)),
                O::TooLarge,
                ToastKey::OcrTooLarge,
                &[],
            ),
            (
                "no engine",
                OcrScript::Answer(Err(OcrError::NoEngine)),
                O::NoEngine,
                ToastKey::OcrNoEngine,
                &[],
            ),
            (
                "no language",
                OcrScript::Answer(Err(OcrError::LanguageUnavailable)),
                O::NoEngine,
                ToastKey::OcrNoEngine,
                &[],
            ),
            (
                "system error",
                OcrScript::Answer(Err(platform)),
                O::Failed,
                ToastKey::OcrFailed,
                &[],
            ),
            (
                "engine stopped by itself",
                OcrScript::Answer(Err(OcrError::Cancelled)),
                O::Failed,
                ToastKey::OcrFailed,
                &[],
            ),
            (
                "engine reports a panic",
                OcrScript::Answer(Err(OcrError::Panicked)),
                O::Failed,
                ToastKey::OcrFailed,
                &[],
            ),
            (
                "engine panics",
                OcrScript::Panic,
                O::Failed,
                ToastKey::OcrFailed,
                &[],
            ),
            (
                "clipboard refuses",
                OcrScript::Answer(Ok(found(&["text"]))),
                O::ClipboardFailed,
                ToastKey::ClipboardFailed,
                &[],
            ),
        ];
        for (case, script, outcome, toast, copied) in cases {
            let rig = Rig::new();
            rig.engine.push_script(script);
            if outcome == O::ClipboardFailed {
                let refused = Some(ClipboardError::WriteRejected);
                rig.post.clipboard.set_fail(refused);
            }
            assert_eq!(rig.read(page(40, 30)), outcome, "{case}");
            assert_eq!(rig.toasts(), [toast], "{case}");
            assert_eq!(rig.copied(), copied, "{case}");
            assert_eq!(rig.engine.requests().len(), 1, "{case}");
            assert_eq!(rig.mocks.ui.count(UiMethod::CloseOverlays), 1, "{case}");
            assert_eq!(rig.driver.active_capture(), None, "{case}");
            assert_eq!(rig.mocks.shots.len(), 0, "{case}");
        }
    }

    #[test]
    fn the_overlay_closes_before_the_clipboard_is_written() {
        let rig = Rig::new();
        let clipboard = Arc::clone(&rig.post.clipboard);
        let writes = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&writes);
        rig.mocks.ui.set_hook(
            UiMethod::CloseOverlays,
            Arc::new(move || seen.lock().unwrap().push(clipboard.writes().len())),
        );
        assert_eq!(rig.read(page(40, 30)), ReadOutcome::Copied { chars: 4 });
        assert_eq!(*writes.lock().unwrap(), [0]);
    }

    #[test]
    fn sizes_that_cannot_be_read_never_reach_the_engine() {
        let unread = |width, height| ExportedPixels {
            width,
            height,
            rgba: Arc::new(Vec::new()),
        };
        let cases = [
            (unread(10_001, 10_000), None, ReadOutcome::TooLarge),
            (page(2, 100), None, ReadOutcome::NoText),
            (page(100, 2), None, ReadOutcome::NoText),
            (page(10_000, 3), Some(300), ReadOutcome::TooLarge),
        ];
        for (image, side, outcome) in cases {
            let case = (image.width, image.height);
            let rig = Rig::new();
            if let Some(side) = side {
                rig.engine.set_max_side(Ok(side));
            }
            assert_eq!(rig.read(image), outcome, "{case:?}");
            assert_eq!(rig.engine.requests().len(), 0, "{case:?}");
            assert_eq!(rig.copied(), [] as [&str; 0], "{case:?}");
            let toast = if outcome == ReadOutcome::NoText {
                ToastKey::NoTextFound
            } else {
                ToastKey::OcrTooLarge
            };
            assert_eq!(rig.toasts(), [toast], "{case:?}");
        }
        let smallest = Rig::new();
        assert_eq!(smallest.read(page(3, 3)), ReadOutcome::Copied { chars: 4 });
    }

    #[test]
    fn the_limit_grows_with_the_tiles_of_the_picture() {
        for ((width, height), limit_ms) in [
            ((1_920, 1_080), 10_000),
            ((5_120, 2_880), 25_000),
            ((10_000, 10_000), 60_000),
            ((10_001, 10_000), 10_000),
            ((0, 10), 10_000),
        ] {
            assert_eq!(read_limit_ms(width, height), limit_ms, "{width}x{height}");
        }
    }

    #[test]
    fn an_engine_that_never_answers_ends_at_the_limit() {
        let rig = Rig::new();
        rig.engine.push_script(OcrScript::Hang);
        let read = rig.start(2_100, 3);
        rig.wait_asked(1);
        rig.mocks.clock.advance(read.limit_ms - 1);
        read.assert_waits();
        assert_eq!(rig.toasts(), []);

        rig.reach_the_limit(&read);
        assert_eq!(read.outcome(), ReadOutcome::TimedOut);
        assert_eq!(rig.toasts(), [ToastKey::OcrTimeout]);
        assert_eq!(rig.mocks.ui.count(UiMethod::CloseOverlays), 1);
        assert_eq!(rig.copied(), [] as [&str; 0]);
        assert_eq!(rig.engine.requests().len(), 1);
    }

    #[test]
    fn a_late_answer_is_dropped_and_the_next_tile_is_not_asked() {
        let rig = Rig::new();
        rig.engine.push_script(OcrScript::Block);
        let read = rig.start(2_100, 3);
        rig.wait_asked(1);
        rig.cancel(&read);
        assert_eq!(read.outcome(), ReadOutcome::Cancelled);

        rig.engine.release();
        assert_eq!(rig.read(page(40, 30)), ReadOutcome::Copied { chars: 4 });
        assert_eq!(rig.copied(), ["text"]);
        assert_eq!(rig.toasts(), [ToastKey::TextCopied]);
        let tiles: Vec<u32> = rig
            .engine
            .requests()
            .iter()
            .map(|request| request.tile.width)
            .collect();
        assert_eq!(tiles, [2_048, 40]);
    }

    #[test]
    fn an_answer_that_meets_the_end_of_its_capture_is_not_copied() {
        type End = fn(CaptureId) -> ControllerEvent;
        let cases: [(End, ReadOutcome, &[ToastKey]); 2] = [
            (
                |capture| ControllerEvent::Cancel { capture },
                ReadOutcome::Cancelled,
                &[],
            ),
            (
                |capture| ControllerEvent::ReadTimeout { capture },
                ReadOutcome::TimedOut,
                &[ToastKey::OcrTimeout],
            ),
        ];
        for (end, outcome, toasts) in cases {
            let rig = Rig::new();
            let guard = rig.begin(10_000);
            rig.driver.dispatch(end(guard.capture())).unwrap();
            let text = Redacted::new("text".to_owned());
            assert_eq!(rig.reader.settle(&guard, Ok(Some(text))), outcome);
            assert_eq!(rig.copied(), [] as [&str; 0]);
            assert_eq!(rig.toasts(), toasts);
        }
    }

    #[test]
    fn a_new_read_waits_for_the_old_tile_inside_its_own_limit() {
        let rig = Rig::new();
        rig.engine.push_script(OcrScript::Block);
        let old = rig.start(40, 30);
        rig.wait_asked(1);
        rig.cancel(&old);
        assert_eq!(old.outcome(), ReadOutcome::Cancelled);

        let late = rig.start(40, 30);
        late.assert_waits();
        rig.reach_the_limit(&late);
        assert_eq!(late.outcome(), ReadOutcome::TimedOut);
        assert_eq!(rig.toasts(), [ToastKey::OcrTimeout]);

        let stopped = rig.start(40, 30);
        stopped.assert_waits();
        rig.cancel(&stopped);
        assert_eq!(stopped.outcome(), ReadOutcome::Cancelled);
        assert_eq!(rig.toasts(), [ToastKey::OcrTimeout]);
        assert_eq!(rig.engine.requests().len(), 1);
        assert_eq!(rig.copied(), [] as [&str; 0]);

        let lucky = rig.start(40, 30);
        lucky.assert_waits();
        rig.engine.release();
        assert_eq!(lucky.outcome(), ReadOutcome::Copied { chars: 4 });
        assert_eq!(rig.copied(), ["text"]);
    }

    #[test]
    fn a_tile_older_than_the_stuck_limit_makes_new_reads_busy_until_it_ends() {
        let rig = Rig::new();
        rig.engine.push_script(OcrScript::Block);
        let old = rig.start(40, 30);
        rig.wait_asked(1);
        rig.cancel(&old);
        assert_eq!(old.outcome(), ReadOutcome::Cancelled);

        rig.mocks.clock.advance(OCR_STUCK_MS - 301);
        let at_the_limit = rig.start(40, 30);
        at_the_limit.assert_waits();
        rig.cancel(&at_the_limit);
        assert_eq!(at_the_limit.outcome(), ReadOutcome::Cancelled);

        let ((), trace) = capture_trace(|| {
            assert_eq!(rig.read(page(40, 30)), ReadOutcome::Busy);
            assert_eq!(rig.read(page(40, 30)), ReadOutcome::Busy);
        });
        assert_eq!(rig.toasts(), [ToastKey::OcrBusy, ToastKey::OcrBusy]);
        assert_eq!(trace.matches("ocr_stuck").count(), 1, "{trace}");
        assert_eq!(rig.engine.requests().len(), 1);

        rig.engine.release();
        eventually(|| rig.read(page(40, 30)) == ReadOutcome::Copied { chars: 4 });
    }

    #[test]
    fn a_read_of_many_tiles_is_as_old_as_its_running_tile() {
        let rig = Rig::new();
        for _ in 0..12 {
            rig.engine.push_script(OcrScript::Block);
        }
        let old = rig.start(20_000, 3);
        for tile in 1..=8 {
            rig.wait_asked(tile);
            rig.mocks.clock.advance(5_000);
            rig.engine.release();
        }
        rig.wait_asked(9);
        rig.cancel(&old);
        assert_eq!(old.outcome(), ReadOutcome::Cancelled);

        let next = rig.start(40, 30);
        next.assert_waits();
        rig.cancel(&next);
        assert_eq!(next.outcome(), ReadOutcome::Cancelled);
        assert_eq!(rig.toasts(), []);
    }

    #[derive(Default)]
    struct SilentEngine {
        asked: AtomicBool,
    }

    impl OcrEngine for SilentEngine {
        fn supported_languages(&self) -> Result<Vec<String>, OcrError> {
            self.asked.store(true, Ordering::SeqCst);
            loop {
                thread::park();
            }
        }

        fn max_side(&self) -> Result<u32, OcrError> {
            Err(OcrError::NoEngine)
        }

        fn recognize(
            &self,
            _req: &OcrRequest<'_>,
            _cancelled: &(dyn Fn() -> bool + Sync),
        ) -> Result<OcrOutput, OcrError> {
            Err(OcrError::NoEngine)
        }
    }

    #[test]
    fn an_engine_that_hangs_before_the_first_tile_also_gets_stuck() {
        let engine = Arc::new(SilentEngine::default());
        let mock = Arc::new(MockOcr::new(languages(), Ok(OcrOutput::default())));
        let rig = Rig::with_engine(engine.clone(), mock);
        let read = rig.start(40, 30);
        eventually(|| engine.asked.load(Ordering::SeqCst));
        rig.cancel(&read);
        assert_eq!(read.outcome(), ReadOutcome::Cancelled);

        rig.mocks.clock.advance(OCR_STUCK_MS);
        assert_eq!(rig.read(page(40, 30)), ReadOutcome::Busy);
    }

    #[test]
    fn a_panic_of_the_engine_is_logged_without_its_message_and_frees_the_slot() {
        let rig = Rig::new();
        rig.engine.push_script(OcrScript::Panic);
        let (outcome, trace) = capture_trace(|| rig.read(page(40, 30)));
        assert_eq!(outcome, ReadOutcome::Failed);
        assert_eq!(trace.matches("ocr_panicked").count(), 1, "{trace}");
        assert!(!trace.contains("mock OCR panic"), "{trace}");
        assert_eq!(rig.read(page(40, 30)), ReadOutcome::Copied { chars: 4 });
    }

    #[test]
    fn a_panic_after_the_overlay_closed_still_shows_a_toast() {
        struct BrokenSound;
        impl SoundPlayer for BrokenSound {
            fn play_shutter(&self) -> Result<(), PlatformError> {
                panic!("sound")
            }

            fn play_copy(&self) -> Result<(), PlatformError> {
                panic!("sound")
            }
        }
        let rig = Rig::new();
        rig.post.set_after(after(true));
        let reader = TextReader::new(TextReaderDeps {
            engine: rig.engine.clone(),
            driver: Arc::clone(&rig.driver),
            clipboard: rig.post.clipboard.clone(),
            sound: Arc::new(BrokenSound),
            settings: Arc::clone(&rig.post.settings),
            clock: rig.mocks.clock.clone(),
        });
        let guard = rig.begin(10_000);
        assert_eq!(reader.read(guard, page(40, 30), &[]), ReadOutcome::Failed);
        assert_eq!(rig.copied(), ["text"]);
        assert_eq!(rig.toasts(), [ToastKey::OcrFailed]);
    }

    #[test]
    fn tiles_carry_their_seams_and_a_line_over_a_seam_is_copied_once() {
        let rig = Rig::new();
        let word = |text: &str, x| OcrWord {
            text: Redacted::new(text.to_owned()),
            bounds: rect(x, 4, 100, 20),
        };
        let over_the_seam = OcrOutput {
            lines: vec![OcrLine {
                words: vec![
                    word("alpha", 1_100),
                    word("beta", 1_390),
                    word("gamma", 1_700),
                ],
                ..line("alpha beta gamma", rect(1_100, 4, 700, 20))
            }],
        };
        rig.engine.set_output(Ok(over_the_seam));
        assert_eq!(rig.read(page(2_880, 30)), ReadOutcome::Copied { chars: 16 });
        assert_eq!(rig.copied(), ["alpha beta gamma"]);

        let seam = rect(1_440, 0, 1, 30);
        let asked: Vec<_> = rig
            .engine
            .requests()
            .into_iter()
            .map(|request| (request.stride, request.tile, request.word_seams))
            .collect();
        assert_eq!(
            asked,
            [
                (11_520, rect(0, 0, 2_048, 30), vec![seam]),
                (11_520, rect(832, 0, 2_048, 30), vec![seam]),
            ]
        );
    }

    #[test]
    fn the_engine_gets_the_pixels_untouched_and_the_app_language_first() {
        let rig = Rig::new();
        let turkish = LanguagePref::Tag("tr".to_owned());
        rig.post
            .settings
            .apply(SettingsPatch::SetLanguage(turkish))
            .unwrap();
        let image = page(40, 30);
        let pixels = Arc::clone(&image.rgba);
        let guard = rig.begin(10_000);
        rig.reader.read(guard, image, &["en-GB".to_owned()]);
        let request = rig.engine.requests().remove(0);
        assert!(Arc::ptr_eq(&request.pixels, &pixels));
        assert_eq!(request.languages, ["tr-TR", "en-US"]);
    }

    fn after(play_sound: bool) -> AfterCapture {
        AfterCapture {
            copy_to_clipboard: false,
            show_quick_card: true,
            play_sound,
            shutter_effect: true,
        }
    }

    #[test]
    fn the_sound_follows_its_switch_and_never_fails_a_copy() {
        for (on, broken, text, plays) in [
            (true, false, "text", 1),
            (false, false, "text", 0),
            (true, true, "text", 0),
            (true, false, " ", 0),
        ] {
            let rig = Rig::new();
            rig.post.set_after(after(on));
            rig.post.sound.set_fail(broken);
            rig.engine.set_output(Ok(found(&[text])));
            let (outcome, trace) = capture_trace(|| rig.read(page(40, 30)));
            let copied = text == "text";
            assert_eq!(outcome == ReadOutcome::Copied { chars: 4 }, copied);
            assert_eq!(rig.post.sound.plays(), plays, "{on} {broken} {text}");
            assert_eq!(trace.contains("sound_failed"), broken, "{trace}");
            assert_eq!(rig.mocks.ui.count(UiMethod::ShowQuickCard), 0);
        }
    }

    #[test]
    fn a_read_leaves_one_line_with_its_numbers() {
        let rig = Rig::new();
        rig.engine.set_output(Ok(found(&["one", "two"])));
        let (_, trace) = capture_trace(|| rig.read(page(40, 30)));
        let lines: Vec<&str> = trace.lines().filter(|l| l.contains("ocr_done")).collect();
        assert_eq!(lines.len(), 1, "{trace}");
        for field in [
            "outcome=\"copied\"",
            "pixels=1200",
            "tiles=1",
            "lines=2",
            "waited_ms=0",
            "ocr_ms=0",
        ] {
            assert!(lines[0].contains(field), "{field}: {}", lines[0]);
        }
        assert!(trace.contains("ocr{"), "{trace}");

        rig.engine.push_script(OcrScript::Block);
        let blocked = rig.start(40, 30);
        rig.wait_asked(2);
        rig.cancel(&blocked);
        assert_eq!(blocked.outcome(), ReadOutcome::Cancelled);
        let (clock, engine) = (Arc::clone(&rig.mocks.clock), Arc::clone(&rig.engine));
        let releaser = thread::spawn(move || {
            thread::sleep(STILL_RUNNING);
            clock.advance(2_000);
            engine.release();
        });
        let (_, trace) = capture_trace(|| rig.read(page(40, 30)));
        releaser.join().unwrap();
        assert!(trace.contains("waited_ms=2000"), "{trace}");
    }
}
