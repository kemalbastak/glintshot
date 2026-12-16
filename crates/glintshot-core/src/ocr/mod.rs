use std::fmt;
use std::sync::Arc;

use crate::errors::PlatformError;
use crate::geometry::PhysRect;
use crate::redact::Redacted;

mod languages;
mod lines;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
mod reader;
mod scan;
mod tiles;

pub use languages::{OCR_MAX_LANGUAGES, request_languages};
pub use lines::{OCR_MAX_BOXES_PER_TILE, OCR_MAX_TEXT_BYTES, join_lines, merge_lines};
pub use reader::{
    ExportedPixels, OCR_STUCK_MS, ReadOutcome, TextReader, TextReaderDeps, read_limit_ms,
};
pub use scan::{FoundText, ScanStop, read_tiles};
pub use tiles::{OCR_MAX_TILES, Tile, TilePlan, TilePlanError, tile_plan, time_limit_ms};

pub const OCR_MAX_PIXELS: u64 = 100_000_000;
pub const OCR_TILE_SIDE: u32 = 2_048;
pub const OCR_OVERLAP: u32 = 256;
pub const OCR_MIN_SIDE: u32 = 3;

pub struct OcrRequest<'a> {
    pub pixels: &'a Arc<Vec<u8>>,
    pub stride: u32,
    pub tile: PhysRect,
    pub languages: &'a [String],
    pub word_seams: &'a [PhysRect],
}

impl fmt::Debug for OcrRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OcrRequest")
            .field("pixel_bytes", &self.pixels.len())
            .field("stride", &self.stride)
            .field("width", &self.tile.width)
            .field("height", &self.tile.height)
            .field("languages", &self.languages.len())
            .field("word_seams", &self.word_seams.len())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct OcrWord {
    pub text: Redacted<String>,
    pub bounds: PhysRect,
}

impl fmt::Debug for OcrWord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OcrWord").finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct OcrLine {
    pub text: Redacted<String>,
    pub bounds: PhysRect,
    pub words: Vec<OcrWord>,
}

impl fmt::Debug for OcrLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OcrLine")
            .field("words", &self.words.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct OcrOutput {
    pub lines: Vec<OcrLine>,
}

impl fmt::Debug for OcrOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OcrOutput")
            .field("lines", &self.lines.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OcrError {
    #[error("no OCR engine is available")]
    NoEngine,
    #[error("requested OCR language is unavailable")]
    LanguageUnavailable,
    #[error("image is too large for OCR")]
    ImageTooLarge,
    #[error("text recognition was cancelled")]
    Cancelled,
    #[error("the OCR engine panicked")]
    Panicked,
    #[error(transparent)]
    Platform(#[from] PlatformError),
}

pub trait OcrEngine: Send + Sync {
    fn supported_languages(&self) -> Result<Vec<String>, OcrError>;
    fn max_side(&self) -> Result<u32, OcrError>;
    fn recognize(
        &self,
        req: &OcrRequest<'_>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<OcrOutput, OcrError>;
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    const SENTINEL: &str = "SENTINEL-TEXT-7f3a";

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysRect {
        PhysRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn debug_of_the_output_prints_counts_only() {
        let bounds = rect(7_001, 7_002, 7_003, 7_004);
        let word = OcrWord {
            text: Redacted::new(SENTINEL.to_owned()),
            bounds,
        };
        let line = OcrLine {
            text: Redacted::new(SENTINEL.to_owned()),
            bounds,
            words: vec![word.clone(), word.clone()],
        };
        let output = OcrOutput {
            lines: vec![line.clone()],
        };

        assert_eq!(format!("{word:?}"), "OcrWord { .. }");
        assert_eq!(format!("{line:?}"), "OcrLine { words: 2, .. }");
        assert_eq!(format!("{output:?}"), "OcrOutput { lines: 1 }");
    }

    #[test]
    fn debug_of_the_request_prints_sizes_only() {
        let pixels = Arc::new(SENTINEL.as_bytes().to_vec());
        let languages = [SENTINEL.to_owned(), SENTINEL.to_owned()];
        let request = OcrRequest {
            pixels: &pixels,
            stride: 24,
            tile: rect(5, 6, 4, 3),
            languages: &languages,
            word_seams: &[rect(7_001, 0, 1, 3)],
        };

        assert_eq!(
            format!("{request:?}"),
            "OcrRequest { pixel_bytes: 18, stride: 24, width: 4, height: 3, languages: 2, \
             word_seams: 1 }"
        );
    }

    fn runtime_sources(dir: &Path) -> Vec<(PathBuf, String)> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
            .filter(|path| path.file_name().is_some_and(|name| name != "mock.rs"))
            .map(|path| {
                let source = std::fs::read_to_string(&path).unwrap();
                let runtime = source.split("#[cfg(test)]\nmod tests {").next();
                (path, runtime.unwrap().to_owned())
            })
            .collect()
    }

    #[test]
    fn text_recognition_knows_no_place_that_keeps_a_capture() {
        let core = Path::new(env!("CARGO_MANIFEST_DIR"));
        for (dir, files) in [("src/ocr", 5), ("../glintshot-platform/src/ocr", 3)] {
            let sources = runtime_sources(&core.join(dir));
            assert!(sources.len() >= files, "{dir}");
            for (path, source) in sources {
                for store in [
                    "ShotStore",
                    "FrameCache",
                    "recents",
                    "frame_cache",
                    "shots::",
                ] {
                    assert!(!source.contains(store), "{store} in {}", path.display());
                }
            }
        }
    }
}
