use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use super::{OCR_TILE_SIDE, OcrEngine, OcrError, OcrOutput, OcrRequest};
use crate::geometry::PhysRect;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone)]
pub enum OcrScript {
    Answer(Result<OcrOutput, OcrError>),
    Block,
    Hang,
    Panic,
}

#[derive(Clone)]
pub struct RecordedOcr {
    pub pixels: Arc<Vec<u8>>,
    pub stride: u32,
    pub tile: PhysRect,
    pub languages: Vec<String>,
    pub word_seams: Vec<PhysRect>,
}

impl RecordedOcr {
    fn of(req: &OcrRequest<'_>) -> Self {
        Self {
            pixels: Arc::clone(req.pixels),
            stride: req.stride,
            tile: req.tile,
            languages: req.languages.to_vec(),
            word_seams: req.word_seams.to_vec(),
        }
    }
}

impl fmt::Debug for RecordedOcr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let request = OcrRequest {
            pixels: &self.pixels,
            stride: self.stride,
            tile: self.tile,
            languages: &self.languages,
            word_seams: &self.word_seams,
        };
        fmt::Debug::fmt(&request, f)
    }
}

#[derive(Debug)]
struct OcrState {
    max_side: Result<u32, OcrError>,
    output: Result<OcrOutput, OcrError>,
    scripts: VecDeque<OcrScript>,
    requests: Vec<RecordedOcr>,
    releases: u32,
}

pub struct MockOcr {
    languages: Vec<String>,
    state: Mutex<OcrState>,
    changed: Condvar,
}

impl fmt::Debug for MockOcr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockOcr")
            .field("languages", &self.languages.len())
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl MockOcr {
    pub fn new(languages: Vec<String>, output: Result<OcrOutput, OcrError>) -> Self {
        Self {
            languages,
            state: Mutex::new(OcrState {
                max_side: Ok(OCR_TILE_SIDE),
                output,
                scripts: VecDeque::new(),
                requests: Vec::new(),
                releases: 0,
            }),
            changed: Condvar::new(),
        }
    }

    pub fn set_output(&self, output: Result<OcrOutput, OcrError>) {
        lock(&self.state).output = output;
    }

    pub fn set_max_side(&self, max_side: Result<u32, OcrError>) {
        lock(&self.state).max_side = max_side;
    }

    pub fn push_script(&self, script: OcrScript) {
        lock(&self.state).scripts.push_back(script);
    }

    pub fn requests(&self) -> Vec<RecordedOcr> {
        lock(&self.state).requests.clone()
    }

    pub fn wait_requests(&self, count: usize) {
        drop(self.wait_while(|state| state.requests.len() < count));
    }

    pub fn release(&self) {
        lock(&self.state).releases += 1;
        self.changed.notify_all();
    }

    fn wait_while(&self, waiting: impl Fn(&OcrState) -> bool) -> MutexGuard<'_, OcrState> {
        self.changed
            .wait_while(lock(&self.state), |state| waiting(state))
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl OcrEngine for MockOcr {
    fn supported_languages(&self) -> Result<Vec<String>, OcrError> {
        Ok(self.languages.clone())
    }

    fn max_side(&self) -> Result<u32, OcrError> {
        lock(&self.state).max_side
    }

    fn recognize(
        &self,
        req: &OcrRequest<'_>,
        _cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<OcrOutput, OcrError> {
        lock(&self.state).requests.push(RecordedOcr::of(req));
        self.changed.notify_all();
        if req.languages.iter().any(|l| !self.languages.contains(l)) {
            return Err(OcrError::LanguageUnavailable);
        }
        let script = lock(&self.state).scripts.pop_front();
        match script {
            None => lock(&self.state).output.clone(),
            Some(OcrScript::Answer(answer)) => answer,
            Some(OcrScript::Block) => {
                let mut state = self.wait_while(|state| state.releases == 0);
                state.releases -= 1;
                state.output.clone()
            }
            Some(OcrScript::Hang) => loop {
                thread::park();
            },
            Some(OcrScript::Panic) => scripted_panic(),
        }
    }
}

#[allow(clippy::panic)]
fn scripted_panic() -> ! {
    panic!("mock OCR panic")
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::ocr::OcrLine;
    use crate::redact::Redacted;

    const TILE: PhysRect = PhysRect {
        x: 1,
        y: 0,
        width: 2,
        height: 2,
    };

    fn found(text: &str) -> OcrOutput {
        OcrOutput {
            lines: vec![OcrLine {
                text: Redacted::new(text.to_owned()),
                bounds: PhysRect {
                    x: 1,
                    y: 2,
                    width: 30,
                    height: 8,
                },
                words: Vec::new(),
            }],
        }
    }

    fn english() -> Vec<String> {
        vec!["en-US".to_owned()]
    }

    fn mock() -> Arc<MockOcr> {
        Arc::new(MockOcr::new(english(), Ok(found("default"))))
    }

    fn recognize(engine: &dyn OcrEngine) -> Result<OcrOutput, OcrError> {
        let pixels = Arc::new(vec![0; 24]);
        let request = OcrRequest {
            pixels: &pixels,
            stride: 12,
            tile: TILE,
            languages: &[],
            word_seams: &[],
        };
        engine.recognize(&request, &|| false)
    }

    fn recognize_on_a_thread(mock: &Arc<MockOcr>) -> mpsc::Receiver<Result<OcrOutput, OcrError>> {
        let (send, receive) = mpsc::channel();
        let mock = Arc::clone(mock);
        thread::spawn(move || send.send(recognize(mock.as_ref())));
        receive
    }

    const STILL_RUNNING: Duration = Duration::from_millis(50);
    const ANSWERED: Duration = Duration::from_secs(10);

    #[test]
    fn mock_ocr_records_every_input_and_stays_redacted() {
        let mock = MockOcr::new(english(), Ok(found("IBAN SENTINEL")));
        let engine: &dyn OcrEngine = &mock;
        let pixels = Arc::new(b"SENTINEL-SENTINEL-SENTIN".to_vec());
        let languages = english();
        let seams = [PhysRect { width: 1, ..TILE }];
        let request = OcrRequest {
            pixels: &pixels,
            stride: 12,
            tile: TILE,
            languages: &languages,
            word_seams: &seams,
        };

        let output = engine.recognize(&request, &|| false).unwrap();

        assert_eq!(output.lines[0].text.expose(), "IBAN SENTINEL");
        let recorded = mock.requests();
        assert_eq!(recorded.len(), 1);
        assert!(Arc::ptr_eq(&recorded[0].pixels, &pixels));
        assert_eq!(recorded[0].stride, 12);
        assert_eq!(recorded[0].tile, TILE);
        assert_eq!(recorded[0].languages, languages);
        assert_eq!(recorded[0].word_seams, seams);
        let printed = format!("{output:?} {request:?} {mock:?} {recorded:?}");
        assert!(!printed.contains("SENTINEL"), "{printed}");
        assert!(!printed.contains("83, 69, 78"), "{printed}");
    }

    #[test]
    fn mock_ocr_refuses_a_language_it_does_not_support() {
        let mock = MockOcr::new(english(), Ok(found("default")));
        let pixels = Arc::new(vec![0; 24]);
        let request = OcrRequest {
            pixels: &pixels,
            stride: 12,
            tile: TILE,
            languages: &["tr-TR".to_owned()],
            word_seams: &[],
        };

        assert_eq!(
            mock.recognize(&request, &|| false),
            Err(OcrError::LanguageUnavailable)
        );
        assert_eq!(mock.requests().len(), 1);
        assert_eq!(mock.supported_languages(), Ok(english()));
    }

    #[test]
    fn mock_ocr_reports_the_side_limit_it_was_given() {
        let mock = mock();
        assert_eq!(mock.max_side(), Ok(OCR_TILE_SIDE));

        mock.set_max_side(Ok(512));
        assert_eq!(mock.max_side(), Ok(512));

        mock.set_max_side(Err(OcrError::NoEngine));
        assert_eq!(mock.max_side(), Err(OcrError::NoEngine));
    }

    #[test]
    fn mock_ocr_plays_its_scripts_in_order_and_then_answers_the_default() {
        let mock = mock();
        mock.push_script(OcrScript::Answer(Ok(found("first"))));
        mock.push_script(OcrScript::Answer(Err(OcrError::Cancelled)));

        assert_eq!(recognize(mock.as_ref()), Ok(found("first")));
        assert_eq!(recognize(mock.as_ref()), Err(OcrError::Cancelled));
        assert_eq!(recognize(mock.as_ref()), Ok(found("default")));

        mock.set_output(Ok(OcrOutput::default()));
        assert_eq!(recognize(mock.as_ref()), Ok(OcrOutput::default()));
        assert_eq!(mock.requests().len(), 4);
    }

    #[test]
    fn mock_ocr_blocks_until_it_is_released() {
        let mock = mock();
        mock.push_script(OcrScript::Block);
        let answer = recognize_on_a_thread(&mock);

        mock.wait_requests(1);
        assert_eq!(
            answer.recv_timeout(STILL_RUNNING),
            Err(mpsc::RecvTimeoutError::Timeout)
        );

        mock.release();
        assert_eq!(answer.recv_timeout(ANSWERED), Ok(Ok(found("default"))));

        mock.push_script(OcrScript::Block);
        let next = recognize_on_a_thread(&mock);
        mock.wait_requests(2);
        assert_eq!(
            next.recv_timeout(STILL_RUNNING),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        mock.release();
        assert_eq!(next.recv_timeout(ANSWERED), Ok(Ok(found("default"))));
    }

    #[test]
    fn mock_ocr_that_hangs_ignores_the_release_and_leaves_the_mock_usable() {
        let mock = mock();
        mock.push_script(OcrScript::Hang);
        let answer = recognize_on_a_thread(&mock);

        mock.wait_requests(1);
        mock.release();

        assert_eq!(
            answer.recv_timeout(STILL_RUNNING),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        assert_eq!(recognize(mock.as_ref()), Ok(found("default")));
    }

    #[test]
    fn mock_ocr_panics_once_and_stays_usable() {
        let mock = mock();
        mock.push_script(OcrScript::Panic);

        let caught = catch_unwind(AssertUnwindSafe(|| recognize(mock.as_ref())));

        assert!(caught.is_err());
        assert_eq!(mock.requests().len(), 1);
        assert_eq!(recognize(mock.as_ref()), Ok(found("default")));
    }
}
