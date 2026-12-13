use std::ffi::c_void;
use std::ops::Range;
use std::ptr::{self, NonNull};
use std::sync::{Arc, OnceLock};

use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::PhysRect;
use glintshot_core::ocr::{
    OCR_MIN_SIDE, OCR_TILE_SIDE, OcrEngine, OcrError, OcrLine, OcrOutput, OcrRequest, OcrWord,
};
use glintshot_core::redact::Redacted;
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    kCGColorSpaceSRGB,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSRange, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizeTextRequestRevision3,
    VNRecognizedText, VNRequest, VNRequestTextRecognitionLevel,
};

const WORD_ZONE: i64 = 128;

static LANGUAGES: OnceLock<Vec<String>> = OnceLock::new();

#[derive(Debug, Default, Clone, Copy)]
pub struct VisionOcr;

impl OcrEngine for VisionOcr {
    fn supported_languages(&self) -> Result<Vec<String>, OcrError> {
        if let Some(languages) = LANGUAGES.get() {
            return Ok(languages.clone());
        }
        let languages = autoreleasepool(|_| {
            let request = text_request(&[]);
            unsafe { request.supportedRecognitionLanguagesAndReturnError() }
                .map(|tags| tags.to_vec().iter().map(|tag| tag.to_string()).collect())
                .map_err(|error| vision_error("ocr_languages", &error))
        })?;
        Ok(LANGUAGES.get_or_init(|| languages).clone())
    }

    fn max_side(&self) -> Result<u32, OcrError> {
        Ok(OCR_TILE_SIDE)
    }

    fn recognize(
        &self,
        req: &OcrRequest<'_>,
        _cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<OcrOutput, OcrError> {
        let (width, height) = picture_size(req)?;
        autoreleasepool(|_| {
            let image = tile_image(req, width, height).ok_or(OcrError::Platform(UNUSABLE_IMAGE))?;
            let request = text_request(req.languages);
            let lines = perform(&request, &image, req)?;
            Ok(OcrOutput { lines })
        })
    }
}

const UNUSABLE_TILE: PlatformError = PlatformError::Unavailable {
    operation: "ocr_tile",
};
const UNUSABLE_IMAGE: PlatformError = PlatformError::Unavailable {
    operation: "ocr_image",
};

fn vision_error(operation: &'static str, error: &NSError) -> OcrError {
    OcrError::Platform(PlatformError::Os {
        operation,
        code: error.code() as i64,
    })
}

fn picture_size(req: &OcrRequest<'_>) -> Result<(usize, usize), OcrError> {
    let tile = req.tile;
    if tile.width.max(tile.height) > OCR_TILE_SIDE {
        return Err(OcrError::ImageTooLarge);
    }
    let stride = req.stride as usize;
    let fits = |start: i32, len: u32, limit: usize| {
        len >= OCR_MIN_SIDE
            && usize::try_from(start).is_ok_and(|start| start + len as usize <= limit)
    };
    if stride == 0 || !stride.is_multiple_of(4) || !req.pixels.len().is_multiple_of(stride) {
        return Err(UNUSABLE_TILE.into());
    }
    let (width, height) = (stride / 4, req.pixels.len() / stride);
    if !fits(tile.x, tile.width, width) || !fits(tile.y, tile.height, height) {
        return Err(UNUSABLE_TILE.into());
    }
    Ok((width, height))
}

unsafe extern "C-unwind" fn release_pixels(
    info: *mut c_void,
    _data: NonNull<c_void>,
    _size: usize,
) {
    drop(unsafe { Arc::from_raw(info.cast_const().cast::<Vec<u8>>()) });
}

fn tile_image(req: &OcrRequest<'_>, width: usize, height: usize) -> Option<CFRetained<CGImage>> {
    let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let witness = Arc::into_raw(Arc::clone(req.pixels));
    let provider = unsafe {
        CGDataProvider::with_data(
            witness.cast_mut().cast(),
            req.pixels.as_ptr().cast(),
            req.pixels.len(),
            Some(release_pixels),
        )
    };
    let Some(provider) = provider else {
        drop(unsafe { Arc::from_raw(witness) });
        return None;
    };
    let picture = unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            req.stride as usize,
            Some(&srgb),
            CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0),
            Some(&provider),
            ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }?;
    let tile = CGRect::new(
        CGPoint::new(f64::from(req.tile.x), f64::from(req.tile.y)),
        CGSize::new(f64::from(req.tile.width), f64::from(req.tile.height)),
    );
    CGImage::with_image_in_rect(Some(&picture), tile)
}

fn text_request(languages: &[String]) -> Retained<VNRecognizeTextRequest> {
    let request = VNRecognizeTextRequest::new();
    unsafe { request.setRevision(VNRecognizeTextRequestRevision3) };
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    request.setUsesLanguageCorrection(true);
    request.setAutomaticallyDetectsLanguage(true);
    if !languages.is_empty() {
        let tags: Vec<_> = languages
            .iter()
            .map(|tag| NSString::from_str(tag))
            .collect();
        request.setRecognitionLanguages(&NSArray::from_retained_slice(&tags));
    }
    request
}

fn perform(
    request: &VNRecognizeTextRequest,
    image: &CGImage,
    req: &OcrRequest<'_>,
) -> Result<Vec<OcrLine>, OcrError> {
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            image,
            &NSDictionary::new(),
        )
    };
    let requests: &VNRequest = request;
    handler
        .performRequests_error(&NSArray::from_slice(&[requests]))
        .map_err(|error| vision_error("ocr_perform", &error))?;
    let observations = request
        .results()
        .map_or_else(Vec::new, |results| results.to_vec());
    let lines = observations.iter().filter_map(|observation| {
        let recognized = observation.topCandidates(1).firstObject()?;
        let text = recognized.string().to_string();
        let bounds = pixel_rect(unsafe { observation.boundingBox() }, &req.tile);
        let words = if needs_words(&bounds, req.word_seams) {
            words_of(&recognized, &text, &req.tile)
        } else {
            Vec::new()
        };
        Some(OcrLine {
            text: Redacted::new(text),
            bounds,
            words,
        })
    });
    Ok(lines.collect())
}

fn words_of(recognized: &VNRecognizedText, text: &str, tile: &PhysRect) -> Vec<OcrWord> {
    let words: Result<Vec<OcrWord>, Retained<NSError>> = word_ranges(text)
        .into_iter()
        .map(|(word, range)| {
            let range = NSRange::new(range.start, range.len());
            let found = unsafe { recognized.boundingBoxForRange_error(range) }?;
            Ok(OcrWord {
                text: Redacted::new(word.to_owned()),
                bounds: pixel_rect(unsafe { found.boundingBox() }, tile),
            })
        })
        .collect();
    words.unwrap_or_else(|error| {
        tracing::warn!(code = "ocr_words_missing", os_code = error.code());
        Vec::new()
    })
}

fn pixel_rect(normalised: CGRect, tile: &PhysRect) -> PhysRect {
    let span = |from: f64, to: f64, len: u32| {
        let last = len.saturating_sub(1);
        let start = ((from * f64::from(len)).floor() as u32).min(last);
        let end = ((to * f64::from(len)).ceil() as u32).clamp(start + 1, len.max(start + 1));
        (start, end - start)
    };
    let CGRect { origin, size } = normalised;
    let (x, width) = span(origin.x, origin.x + size.width, tile.width);
    let (y, height) = span(1.0 - origin.y - size.height, 1.0 - origin.y, tile.height);
    PhysRect {
        x: tile.x + x as i32,
        y: tile.y + y as i32,
        width,
        height,
    }
}

fn needs_words(line: &PhysRect, seams: &[PhysRect]) -> bool {
    let edges = |rect: &PhysRect| {
        let start = i64::from(rect.x);
        (start, start + i64::from(rect.width))
    };
    let (start, end) = edges(line);
    seams.iter().map(edges).any(|(seam_start, seam_end)| {
        seam_start <= end + WORD_ZONE && start - WORD_ZONE <= seam_end
    })
}

fn word_ranges(text: &str) -> Vec<(&str, Range<usize>)> {
    let mut words: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let mut unit = 0;
    let mut is_open = false;
    for (byte, letter) in text.char_indices() {
        let (next_byte, next_unit) = (byte + letter.len_utf8(), unit + letter.len_utf16());
        let stands_alone = is_written_without_spaces(letter);
        match words.last_mut() {
            Some((bytes, units)) if bytes.end == byte && joins(letter, is_open) => {
                bytes.end = next_byte;
                units.end = next_unit;
            }
            _ if letter.is_whitespace() => is_open = false,
            _ => {
                words.push((byte..next_byte, unit..next_unit));
                is_open = !stands_alone;
            }
        }
        unit = next_unit;
    }
    words
        .into_iter()
        .map(|(bytes, units)| (&text[bytes], units))
        .collect()
}

fn joins(letter: char, is_open: bool) -> bool {
    is_mark(letter) || (is_open && !letter.is_whitespace() && !is_written_without_spaces(letter))
}

fn is_mark(letter: char) -> bool {
    matches!(
        letter,
        '\u{300}'..='\u{36f}'
            | '\u{e31}'
            | '\u{e34}'..='\u{e3a}'
            | '\u{e47}'..='\u{e4e}'
            | '\u{200d}'
            | '\u{3099}'
            | '\u{309a}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{ff9e}'
            | '\u{ff9f}'
            | '\u{e0100}'..='\u{e01ef}'
    )
}

fn is_written_without_spaces(letter: char) -> bool {
    matches!(
        letter,
        '\u{e01}'..='\u{e5b}'
            | '\u{2e80}'..='\u{2fdf}'
            | '\u{3001}'..='\u{30ff}'
            | '\u{3100}'..='\u{312f}'
            | '\u{31a0}'..='\u{31ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff00}'..='\u{ff9f}'
            | '\u{20000}'..='\u{3ffff}'
    )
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

    fn normalised(x: f64, y: f64, width: f64, height: f64) -> CGRect {
        CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
    }

    #[test]
    fn boxes_are_turned_over_moved_to_the_tile_and_rounded_outward() {
        let cases = [
            (
                "whole pixels",
                normalised(0.25, 0.125, 0.5, 0.25),
                rect(100, 200, 800, 400),
                rect(300, 450, 400, 100),
            ),
            (
                "parts of pixels",
                normalised(0.25, 0.25, 0.5, 0.5),
                rect(1_000, 2_000, 10, 10),
                rect(1_002, 2_002, 6, 6),
            ),
            (
                "outside the tile",
                normalised(-0.25, 0.75, 1.5, 0.5),
                rect(40, 60, 100, 200),
                rect(40, 60, 100, 50),
            ),
            (
                "empty at the far corner",
                normalised(1.0, 0.0, 0.0, 0.0),
                rect(40, 60, 100, 200),
                rect(139, 259, 1, 1),
            ),
        ];
        for (case, bounds, tile, expected) in cases {
            assert_eq!(pixel_rect(bounds, &tile), expected, "{case}");
        }
    }

    #[test]
    fn words_are_needed_within_the_zone_of_a_border() {
        let seam = [rect(1_000, 0, 1, 500)];
        let cases = [
            ("ends at the zone", rect(0, 40, 872, 20), true),
            ("ends before the zone", rect(0, 40, 871, 20), false),
            ("crosses the border", rect(0, 40, 2_000, 20), true),
            ("starts at the zone", rect(1_129, 40, 50, 20), true),
            ("starts after the zone", rect(1_130, 40, 50, 20), false),
        ];
        for (case, line, expected) in cases {
            assert_eq!(needs_words(&line, &seam), expected, "{case}");
        }
        assert!(!needs_words(&rect(0, 40, 2_000, 20), &[]));
    }

    #[test]
    fn words_are_split_at_spaces_and_scripts_without_spaces_at_characters() {
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, Range<usize>)]);
        let cases: [Case<'_>; 7] = [
            ("nothing", " \u{a0} ", &[]),
            (
                "spaces around and between",
                "  İstanbul  ve\u{a0}IĞDIR, ",
                &[("İstanbul", 2..10), ("ve", 12..14), ("IĞDIR,", 15..21)],
            ),
            (
                "two units for one character",
                "😀 lamp 𠮷x",
                &[("😀", 0..2), ("lamp", 3..7), ("𠮷", 8..10), ("x", 10..11)],
            ),
            (
                "Japanese beside Latin",
                "2048年の東京 tower。",
                &[
                    ("2048", 0..4),
                    ("年", 4..5),
                    ("の", 5..6),
                    ("東", 6..7),
                    ("京", 7..8),
                    ("tower", 9..14),
                    ("。", 14..15),
                ],
            ),
            (
                "marks stay with their character",
                "か\u{3099}葛\u{e0100}น\u{e49}\u{e33}",
                &[
                    ("か\u{3099}", 0..2),
                    ("葛\u{e0100}", 2..5),
                    ("น\u{e49}", 5..7),
                    ("\u{e33}", 7..8),
                ],
            ),
            (
                "Korean has spaces",
                "한국어 문장",
                &[("한국어", 0..3), ("문장", 4..6)],
            ),
            (
                "a mark after a Latin letter",
                "e\u{301}tude",
                &[("e\u{301}tude", 0..6)],
            ),
        ];
        for (case, text, expected) in cases {
            assert_eq!(word_ranges(text), expected, "{case}");
        }
    }

    #[test]
    fn a_tile_that_does_not_fit_the_picture_is_refused() {
        let invalid = OcrError::Platform(PlatformError::Unavailable {
            operation: "ocr_tile",
        });
        let cases = [
            ("no bytes", 0, 400, rect(0, 0, 100, 10), invalid),
            ("no stride", 4_000, 0, rect(0, 0, 100, 10), invalid),
            ("part of a pixel", 4_010, 401, rect(0, 0, 100, 10), invalid),
            ("part of a row", 4_001, 400, rect(0, 0, 100, 10), invalid),
            ("too wide", 4_000, 400, rect(1, 0, 100, 10), invalid),
            ("too high", 4_000, 400, rect(0, 1, 100, 10), invalid),
            ("left of it", 4_000, 400, rect(-1, 0, 50, 10), invalid),
            ("above it", 4_000, 400, rect(0, -1, 50, 5), invalid),
            ("too narrow", 4_000, 400, rect(0, 0, 2, 10), invalid),
            ("too low", 4_000, 400, rect(0, 0, 10, 2), invalid),
            (
                "over the side limit",
                2_049 * 4 * 3,
                2_049 * 4,
                rect(0, 0, 2_049, 3),
                OcrError::ImageTooLarge,
            ),
        ];
        for (case, bytes, stride, tile, expected) in cases {
            let pixels = Arc::new(vec![u8::MAX; bytes]);
            let request = OcrRequest {
                pixels: &pixels,
                stride,
                tile,
                languages: &[],
                word_seams: &[],
            };
            assert_eq!(
                VisionOcr.recognize(&request, &|| false),
                Err(expected),
                "{case}"
            );
            assert_eq!(Arc::strong_count(&pixels), 1, "{case}");
        }
    }
}
