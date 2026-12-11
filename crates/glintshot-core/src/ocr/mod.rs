use std::fmt;

use crate::errors::PlatformError;
use crate::geometry::PhysRect;
use crate::redact::Redacted;

#[cfg(any(test, feature = "mock"))]
pub mod mock;

pub struct OcrRequest<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub languages: &'a [String],
}

impl fmt::Debug for OcrRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OcrRequest")
            .field("rgba_len", &self.rgba.len())
            .field("width", &self.width)
            .field("height", &self.height)
            .field("languages", &self.languages)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrLine {
    pub text: Redacted<String>,
    pub bounds: PhysRect,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OcrOutput {
    pub lines: Vec<OcrLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OcrError {
    #[error("no OCR engine is available")]
    NoEngine,
    #[error("requested OCR language is unavailable")]
    LanguageUnavailable,
    #[error("image is too large for OCR")]
    ImageTooLarge,
    #[error(transparent)]
    Platform(#[from] PlatformError),
}

pub trait OcrEngine: Send + Sync {
    fn supported_languages(&self) -> Result<Vec<String>, OcrError>;
    fn recognize(&self, req: &OcrRequest<'_>) -> Result<OcrOutput, OcrError>;
}
