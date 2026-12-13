use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::PhysRect;
use glintshot_core::ocr::OcrError;

use super::{is_written_without_spaces, pixel_span};

#[cfg(target_os = "windows")]
pub use engine::WinRtOcr;

const NULL_RESULT: i32 = 0;
const E_ABORT: i32 = 0x8000_4004_u32 as i32;
const E_CANCELLED: i32 = 0x8007_04c7_u32 as i32;

pub(crate) fn rgba_to_bgra(tile: &PhysRect, stride: u32, rgba: &[u8]) -> Vec<u8> {
    let left = tile.x as usize * 4;
    let row_bytes = tile.width as usize * 4;
    let mut bgra = Vec::with_capacity(row_bytes * tile.height as usize);
    let rows = rgba
        .chunks_exact(stride as usize)
        .skip(tile.y as usize)
        .take(tile.height as usize);
    for row in rows {
        let (pixels, _) = row[left..left + row_bytes].as_chunks::<4>();
        bgra.extend(pixels.iter().flat_map(|[r, g, b, _]| [*b, *g, *r, u8::MAX]));
    }
    bgra
}

pub(crate) fn ocr_error(code: i32) -> OcrError {
    match code {
        NULL_RESULT => OcrError::NoEngine,
        E_ABORT | E_CANCELLED => OcrError::Cancelled,
        _ => OcrError::Platform(PlatformError::Os {
            operation: "ocr_windows",
            code: i64::from(code),
        }),
    }
}

pub(crate) fn line_bounds(words: &[PhysRect]) -> Option<PhysRect> {
    let left = words.iter().map(|word| word.x).min()?;
    let top = words.iter().map(|word| word.y).min()?;
    let right = words.iter().map(|word| word.x + word.width as i32).max()?;
    let bottom = words.iter().map(|word| word.y + word.height as i32).max()?;
    Some(PhysRect {
        x: left,
        y: top,
        width: left.abs_diff(right),
        height: top.abs_diff(bottom),
    })
}

pub(crate) fn word_rect(x: f32, y: f32, width: f32, height: f32, tile: &PhysRect) -> PhysRect {
    let (left, width) = pixel_span(f64::from(x), f64::from(x + width), tile.width);
    let (top, height) = pixel_span(f64::from(y), f64::from(y + height), tile.height);
    PhysRect {
        x: tile.x + left as i32,
        y: tile.y + top as i32,
        width,
        height,
    }
}

pub(crate) fn line_text(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        let is_superfluous = letter == ' '
            && line.ends_with(is_written_without_spaces)
            && letters
                .peek()
                .is_some_and(|next| is_written_without_spaces(*next));
        if !is_superfluous {
            line.push(letter);
        }
    }
    line
}

#[cfg(target_os = "windows")]
mod engine {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    use glintshot_core::errors::PlatformError;
    use glintshot_core::geometry::PhysRect;
    use glintshot_core::ocr::{
        OCR_TILE_SIDE, OcrEngine, OcrError, OcrLine, OcrOutput, OcrRequest, OcrWord,
    };
    use glintshot_core::redact::Redacted;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::{OcrEngine as WinEngine, OcrLine as WinLine, OcrResult};
    use windows::Storage::Streams::DataWriter;
    use windows::core::{Error, HSTRING};

    use super::{line_bounds, line_text, ocr_error, rgba_to_bgra, word_rect};
    use crate::ocr::picture_size;

    const POLL: Duration = Duration::from_millis(50);

    #[derive(Debug, Default, Clone, Copy)]
    pub struct WinRtOcr;

    impl OcrEngine for WinRtOcr {
        fn supported_languages(&self) -> Result<Vec<String>, OcrError> {
            WinEngine::AvailableRecognizerLanguages()
                .map_err(windows_error)?
                .into_iter()
                .map(|language| {
                    let tag = language.LanguageTag().map_err(windows_error)?;
                    Ok(tag.to_string_lossy())
                })
                .collect()
        }

        fn max_side(&self) -> Result<u32, OcrError> {
            WinEngine::MaxImageDimension()
                .map(|side| side.min(OCR_TILE_SIDE))
                .map_err(windows_error)
        }

        fn recognize(
            &self,
            req: &OcrRequest<'_>,
            cancelled: &(dyn Fn() -> bool + Sync),
        ) -> Result<OcrOutput, OcrError> {
            picture_size(req, self.max_side()?)?;
            let engine = engine_for(req.languages)?;
            let bitmap = bitmap_of(req).map_err(windows_error)?;
            let result = run(&engine, &bitmap, cancelled)?;
            let lines = result
                .Lines()
                .map_err(windows_error)?
                .into_iter()
                .filter_map(|line| line_of(&line, &req.tile).transpose())
                .collect::<Result<_, _>>()
                .map_err(windows_error)?;
            Ok(OcrOutput { lines })
        }
    }

    fn windows_error(error: Error) -> OcrError {
        ocr_error(error.code().0)
    }

    fn engine_for(languages: &[String]) -> Result<WinEngine, OcrError> {
        let mut failure = match WinEngine::TryCreateFromUserProfileLanguages() {
            Ok(engine) => return Ok(engine),
            Err(error) => windows_error(error),
        };
        for tag in languages {
            let engine = Language::CreateLanguage(&HSTRING::from(tag))
                .and_then(|language| WinEngine::TryCreateFromLanguage(&language));
            match engine {
                Ok(engine) => return Ok(engine),
                Err(error) => failure = windows_error(error),
            }
        }
        Err(failure)
    }

    fn bitmap_of(req: &OcrRequest<'_>) -> Result<SoftwareBitmap, Error> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(&rgba_to_bgra(&req.tile, req.stride, req.pixels))?;
        SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            req.tile.width as i32,
            req.tile.height as i32,
            BitmapAlphaMode::Premultiplied,
        )
    }

    fn run(
        engine: &WinEngine,
        bitmap: &SoftwareBitmap,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<OcrResult, OcrError> {
        let operation = engine.RecognizeAsync(bitmap).map_err(windows_error)?;
        let (sender, answer) = mpsc::channel();
        operation
            .when(move |result| {
                if sender.send(result).is_err() {
                    tracing::warn!(code = "ocr_answer_dropped");
                }
            })
            .map_err(windows_error)?;
        let mut is_cancelled = false;
        loop {
            match answer.recv_timeout(POLL) {
                Ok(_) if is_cancelled => return Err(OcrError::Cancelled),
                Ok(result) => return result.map_err(windows_error),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(PlatformError::Unavailable {
                        operation: "ocr_windows",
                    }
                    .into());
                }
                Err(RecvTimeoutError::Timeout) if !is_cancelled && cancelled() => {
                    is_cancelled = true;
                    if let Err(error) = operation.Cancel() {
                        tracing::warn!(code = "ocr_cancel_failed", os_code = error.code().0);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn line_of(line: &WinLine, tile: &PhysRect) -> Result<Option<OcrLine>, Error> {
        let mut words = Vec::new();
        for word in line.Words()? {
            let found = word.BoundingRect()?;
            words.push(OcrWord {
                text: Redacted::new(word.Text()?.to_string_lossy()),
                bounds: word_rect(found.X, found.Y, found.Width, found.Height, tile),
            });
        }
        let boxes: Vec<PhysRect> = words.iter().map(|word| word.bounds).collect();
        let Some(bounds) = line_bounds(&boxes) else {
            return Ok(None);
        };
        Ok(Some(OcrLine {
            text: Redacted::new(line_text(&line.Text()?.to_string_lossy())),
            bounds,
            words,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysRect {
        PhysRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn pixels_of_the_tile_become_opaque_bgra_without_row_gaps() {
        let picture: Vec<u8> = (0..3 * 5)
            .flat_map(|n: u8| [n, 100 + n, 200 + n, 17 * n])
            .collect();
        let pixel = |n: u8| [200 + n, 100 + n, n, u8::MAX];
        let cases: [(&str, PhysRect, &[u8]); 4] = [
            ("odd width", rect(1, 1, 3, 2), &[6, 7, 8, 11, 12, 13]),
            ("one pixel wide", rect(4, 0, 1, 3), &[4, 9, 14]),
            ("one pixel high", rect(0, 2, 2, 1), &[10, 11]),
            (
                "the whole picture",
                rect(0, 0, 5, 3),
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14],
            ),
        ];
        for (case, tile, expected) in cases {
            let expected: Vec<u8> = expected.iter().flat_map(|n| pixel(*n)).collect();
            assert_eq!(rgba_to_bgra(&tile, 20, &picture), expected, "{case}");
        }
    }

    #[test]
    fn codes_of_windows_become_typed_errors() {
        let cases = [
            (0, OcrError::NoEngine),
            (0x8000_4004_u32 as i32, OcrError::Cancelled),
            (0x8007_04c7_u32 as i32, OcrError::Cancelled),
            (
                0x8007_000e_u32 as i32,
                OcrError::Platform(PlatformError::Os {
                    operation: "ocr_windows",
                    code: i64::from(0x8007_000e_u32 as i32),
                }),
            ),
        ];
        for (code, expected) in cases {
            assert_eq!(ocr_error(code), expected, "{code:#x}");
        }
    }

    #[test]
    fn the_box_of_a_line_holds_all_its_words() {
        let cases: [(&str, &[PhysRect], Option<PhysRect>); 3] = [
            ("no words", &[], None),
            (
                "one word",
                &[rect(-5, 7, 30, 12)],
                Some(rect(-5, 7, 30, 12)),
            ),
            (
                "words of different heights in any order",
                &[
                    rect(60, 8, 40, 10),
                    rect(10, 12, 30, 20),
                    rect(45, 10, 5, 4),
                ],
                Some(rect(10, 8, 90, 24)),
            ),
        ];
        for (case, words, expected) in cases {
            assert_eq!(line_bounds(words), expected, "{case}");
        }
    }

    #[test]
    fn word_boxes_move_to_the_picture_and_are_rounded_outward() {
        let tile = rect(1_000, 500, 200, 100);
        assert_eq!(
            word_rect(10.5, 20.25, 30.0, 9.5, &tile),
            rect(1_010, 520, 31, 10)
        );
        assert_eq!(
            word_rect(-3.0, 95.0, 250.0, 9.0, &tile),
            rect(1_000, 595, 200, 5)
        );
    }

    #[test]
    fn spaces_between_characters_that_need_none_are_removed() {
        let cases = [
            ("日 本 語", "日本語"),
            ("東京 tower 2 階", "東京 tower 2 階"),
            ("문장 하나", "문장 하나"),
            ("güneş ışık", "güneş ışık"),
            (" 日 ", " 日 "),
        ];
        for (text, expected) in cases {
            assert_eq!(line_text(text), expected);
        }
    }
}
