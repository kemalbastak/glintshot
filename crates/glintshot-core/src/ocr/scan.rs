use super::{
    ExportedPixels, OcrEngine, OcrError, OcrRequest, TilePlanError, join_lines, merge_lines,
    request_languages, tile_plan,
};
use crate::i18n::Locale;
use crate::redact::Redacted;

#[derive(Debug)]
pub struct FoundText {
    pub text: Option<Redacted<String>>,
    pub tiles: usize,
    pub lines: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ScanStop {
    #[error("the read was stopped")]
    Stopped,
    #[error(transparent)]
    Plan(#[from] TilePlanError),
    #[error(transparent)]
    Ocr(#[from] OcrError),
}

pub fn read_tiles(
    engine: &dyn OcrEngine,
    image: &ExportedPixels,
    app: Locale,
    system: &[String],
    go_on: &(dyn Fn() -> bool + Sync),
    tile_started: &dyn Fn(),
) -> Result<FoundText, ScanStop> {
    let languages = request_languages(app, system, &engine.supported_languages()?);
    let plan = tile_plan(image.width, image.height, engine.max_side()?)?;
    let mut parts = Vec::with_capacity(plan.tiles.len());
    for tile in &plan.tiles {
        if !go_on() {
            return Err(ScanStop::Stopped);
        }
        tile_started();
        let request = OcrRequest {
            pixels: &image.rgba,
            stride: image.width * 4,
            tile: tile.rect,
            languages: &languages,
            word_seams: &tile.word_seams(image.width),
        };
        let answer = engine.recognize(&request, &|| !go_on());
        if !go_on() {
            return Err(ScanStop::Stopped);
        }
        parts.push((*tile, answer?));
    }
    let lines = merge_lines(parts);
    Ok(FoundText {
        text: join_lines(&lines),
        tiles: plan.tiles.len(),
        lines: lines.len(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::ocr::OcrOutput;
    use crate::ocr::mock::{MockOcr, OcrScript};

    #[test]
    fn a_stop_wins_over_the_answer_of_the_running_tile() {
        let image = ExportedPixels {
            width: 2_100,
            height: 3,
            rgba: Arc::new(vec![7; 2_100 * 3 * 4]),
        };
        for (checks_passed, tiles_asked) in [(0, 0), (1, 1), (2, 1)] {
            let engine = MockOcr::new(vec!["en-US".to_owned()], Ok(OcrOutput::default()));
            if checks_passed == 1 {
                engine.push_script(OcrScript::Answer(Err(OcrError::Cancelled)));
            }
            let checks = AtomicUsize::new(0);
            let go_on = || checks.fetch_add(1, Ordering::SeqCst) < checks_passed;
            let stop = read_tiles(&engine, &image, Locale::En, &[], &go_on, &|| {});
            assert_eq!(stop.err(), Some(ScanStop::Stopped), "{checks_passed}");
            assert_eq!(engine.requests().len(), tiles_asked, "{checks_passed}");
        }
    }
}
