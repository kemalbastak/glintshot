use glintshot_core::errors::PlatformError;
use glintshot_core::ocr::{OCR_MIN_SIDE, OcrError, OcrRequest};

mod child;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

pub use child::{ChildReader, is_child_call, run_child, run_child_within};
#[cfg(target_os = "macos")]
pub use macos::{VisionOcr, VisionOcr as SystemOcr};
#[cfg(target_os = "windows")]
pub use windows::{WinRtOcr, WinRtOcr as SystemOcr};

const UNUSABLE_TILE: PlatformError = PlatformError::Unavailable {
    operation: "ocr_tile",
};

fn picture_size(req: &OcrRequest<'_>, max_side: u32) -> Result<(usize, usize), OcrError> {
    let tile = req.tile;
    if tile.width.max(tile.height) > max_side {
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

fn pixel_span(from: f64, to: f64, len: u32) -> (u32, u32) {
    let start = (from.floor() as u32).min(len.saturating_sub(1));
    let end = (to.ceil() as u32).clamp(start + 1, len.max(start + 1));
    (start, end - start)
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
