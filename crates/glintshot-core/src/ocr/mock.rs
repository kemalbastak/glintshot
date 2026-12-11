use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{OcrEngine, OcrError, OcrOutput, OcrRequest};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub struct MockOcr {
    languages: Vec<String>,
    output: Mutex<Result<OcrOutput, OcrError>>,
    requests: Mutex<Vec<(u32, u32)>>,
}

impl MockOcr {
    pub fn new(languages: Vec<String>, output: Result<OcrOutput, OcrError>) -> Self {
        Self {
            languages,
            output: Mutex::new(output),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn set_output(&self, output: Result<OcrOutput, OcrError>) {
        *lock(&self.output) = output;
    }

    pub fn requests(&self) -> Vec<(u32, u32)> {
        lock(&self.requests).clone()
    }
}

impl OcrEngine for MockOcr {
    fn supported_languages(&self) -> Result<Vec<String>, OcrError> {
        Ok(self.languages.clone())
    }

    fn recognize(&self, req: &OcrRequest<'_>) -> Result<OcrOutput, OcrError> {
        lock(&self.requests).push((req.width, req.height));
        if req.languages.iter().any(|l| !self.languages.contains(l)) {
            return Err(OcrError::LanguageUnavailable);
        }
        lock(&self.output).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::PhysRect;
    use crate::ocr::OcrLine;
    use crate::redact::Redacted;

    #[test]
    fn mock_ocr_scripted_lines_stay_redacted() {
        let line = OcrLine {
            text: Redacted::new("IBAN SENTINEL".to_owned()),
            bounds: PhysRect {
                x: 1,
                y: 2,
                width: 30,
                height: 8,
            },
        };
        let mock = MockOcr::new(
            vec!["en-US".to_owned()],
            Ok(OcrOutput {
                lines: vec![line.clone()],
            }),
        );
        let engine: &dyn OcrEngine = &mock;
        let pixels = [0u8; 16];
        let english = ["en-US".to_owned()];
        let req = OcrRequest {
            rgba: &pixels,
            width: 2,
            height: 2,
            languages: &english,
        };
        let output = engine.recognize(&req).unwrap();
        assert_eq!(output.lines, [line]);
        assert_eq!(output.lines[0].text.expose(), "IBAN SENTINEL");
        assert!(!format!("{output:?} {req:?}").contains("SENTINEL"));

        let turkish = ["tr-TR".to_owned()];
        let unsupported = OcrRequest {
            languages: &turkish,
            ..req
        };
        assert_eq!(
            engine.recognize(&unsupported),
            Err(OcrError::LanguageUnavailable)
        );
        assert_eq!(mock.requests(), [(2, 2), (2, 2)]);
        assert_eq!(engine.supported_languages(), Ok(vec!["en-US".to_owned()]));
    }
}
