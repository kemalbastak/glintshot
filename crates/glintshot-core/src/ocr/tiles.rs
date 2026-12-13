use super::{OCR_MAX_PIXELS, OCR_OVERLAP, OCR_TILE_SIDE};
use crate::geometry::PhysRect;

pub const OCR_MAX_TILES: usize = 40;

const FIRST_TILE_MS: u64 = 10_000;
const FURTHER_TILE_MS: u64 = 3_000;
const LONGEST_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub rect: PhysRect,
    pub owned: PhysRect,
}

impl Tile {
    pub fn word_seams(&self, picture_width: u32) -> Vec<PhysRect> {
        let owned = self.owned;
        let seam = |x: i32| PhysRect {
            x,
            width: 1,
            ..self.rect
        };
        let inner = |x: &i32| *x > 0 && *x < picture_width as i32;
        [owned.x, owned.x + owned.width as i32]
            .into_iter()
            .filter(inner)
            .map(seam)
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TilePlan {
    pub tiles: Vec<Tile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TilePlanError {
    #[error("the picture has no pixels")]
    Empty,
    #[error("the picture is too large for OCR")]
    TooLarge,
}

struct AxisTile {
    start: u32,
    len: u32,
    owned_start: u32,
    owned_end: u32,
}

pub fn tile_plan(width: u32, height: u32, max_side: u32) -> Result<TilePlan, TilePlanError> {
    let side = max_side.min(OCR_TILE_SIDE);
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 {
        return Err(TilePlanError::Empty);
    }
    if pixels > OCR_MAX_PIXELS {
        return Err(TilePlanError::TooLarge);
    }
    let columns = axis_tiles(width, side).ok_or(TilePlanError::TooLarge)?;
    let rows = axis_tiles(height, side).ok_or(TilePlanError::TooLarge)?;
    if columns.len() * rows.len() > OCR_MAX_TILES {
        return Err(TilePlanError::TooLarge);
    }
    let tiles = rows
        .iter()
        .flat_map(|row| columns.iter().map(move |column| tile_at(column, row)))
        .collect();
    Ok(TilePlan { tiles })
}

fn axis_tiles(length: u32, limit: u32) -> Option<Vec<AxisTile>> {
    if length <= limit {
        return Some(vec![AxisTile {
            start: 0,
            len: length,
            owned_start: 0,
            owned_end: length,
        }]);
    }
    let step = limit.checked_sub(OCR_OVERLAP).filter(|step| *step > 0)?;
    let count = (length - OCR_OVERLAP).div_ceil(step);
    if count as usize > OCR_MAX_TILES {
        return None;
    }
    let start = |index: u32| index * (length - limit) / (count - 1);
    let border = |index: u32| (start(index) + start(index + 1) + limit) / 2;
    let tile = |index: u32| AxisTile {
        start: start(index),
        len: limit,
        owned_start: if index == 0 { 0 } else { border(index - 1) },
        owned_end: if index + 1 == count {
            length
        } else {
            border(index)
        },
    };
    Some((0..count).map(tile).collect())
}

fn tile_at(column: &AxisTile, row: &AxisTile) -> Tile {
    Tile {
        rect: PhysRect {
            x: column.start as i32,
            y: row.start as i32,
            width: column.len,
            height: row.len,
        },
        owned: PhysRect {
            x: column.owned_start as i32,
            y: row.owned_start as i32,
            width: column.owned_end - column.owned_start,
            height: row.owned_end - row.owned_start,
        },
    }
}

pub fn time_limit_ms(tiles: usize) -> u64 {
    let further = u64::try_from(tiles.saturating_sub(1)).unwrap_or(u64::MAX);
    further
        .saturating_mul(FURTHER_TILE_MS)
        .saturating_add(FIRST_TILE_MS)
        .min(LONGEST_MS)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use proptest::test_runner::RngSeed;

    use super::*;

    type Span = (i32, u32);

    fn planned(width: u32, height: u32, max_side: u32) -> Vec<Tile> {
        tile_plan(width, height, max_side).unwrap().tiles
    }

    fn spans(tiles: &[Tile], of: impl Fn(&Tile) -> (Span, Span)) -> (Vec<Span>, Vec<Span>) {
        let (mut columns, mut rows): (Vec<Span>, Vec<Span>) = tiles.iter().map(of).unzip();
        columns.sort_unstable();
        columns.dedup();
        rows.sort_unstable();
        rows.dedup();
        (columns, rows)
    }

    fn rect_spans(tile: &Tile) -> (Span, Span) {
        let r = tile.rect;
        ((r.x, r.width), (r.y, r.height))
    }

    fn owned_spans(tile: &Tile) -> (Span, Span) {
        let r = tile.owned;
        ((r.x, r.width), (r.y, r.height))
    }

    fn end((start, len): Span) -> i64 {
        i64::from(start) + i64::from(len)
    }

    #[test]
    fn one_axis_table() {
        let side = OCR_TILE_SIDE;
        let cases: [(u32, &[Span], &[Span]); 7] = [
            (1, &[(0, 1)], &[(0, 1)]),
            (2_047, &[(0, 2_047)], &[(0, 2_047)]),
            (2_048, &[(0, 2_048)], &[(0, 2_048)]),
            (
                2_049,
                &[(0, side), (1, side)],
                &[(0, 1_024), (1_024, 1_025)],
            ),
            (
                3_840,
                &[(0, side), (1_792, side)],
                &[(0, 1_920), (1_920, 1_920)],
            ),
            (
                3_841,
                &[(0, side), (896, side), (1_793, side)],
                &[(0, 1_472), (1_472, 896), (2_368, 1_473)],
            ),
            (
                5_120,
                &[(0, side), (1_536, side), (3_072, side)],
                &[(0, 1_792), (1_792, 1_536), (3_328, 1_792)],
            ),
        ];
        for (length, rects, owned) in cases {
            let wide = planned(length, 10, side);
            assert_eq!(spans(&wide, rect_spans).0, rects, "{length}");
            assert_eq!(spans(&wide, owned_spans).0, owned, "{length}");
            assert_eq!(spans(&wide, rect_spans).1, [(0, 10)], "{length}");

            let tall = planned(10, length, side);
            assert_eq!(spans(&tall, rect_spans).1, rects, "{length}");
            assert_eq!(spans(&tall, owned_spans).1, owned, "{length}");
            assert_eq!(spans(&tall, rect_spans).0, [(0, 10)], "{length}");
        }
    }

    #[test]
    fn tiles_run_row_by_row() {
        let starts: Vec<(i32, i32)> = planned(5_120, 2_880, OCR_TILE_SIDE)
            .iter()
            .map(|tile| (tile.rect.x, tile.rect.y))
            .collect();
        assert_eq!(
            starts,
            [
                (0, 0),
                (1_536, 0),
                (3_072, 0),
                (0, 832),
                (1_536, 832),
                (3_072, 832),
            ]
        );
    }

    #[test]
    fn tile_counts_of_known_sizes() {
        let cases = [
            ((1_920, 1_080), 1),
            ((5_120, 2_880), 6),
            ((7_680, 4_320), 15),
            ((16_384, 400), 9),
            ((10_000, 400), 6),
            ((10_000, 10_000), 36),
            ((12_801, 7_811), 40),
        ];
        for ((width, height), count) in cases {
            assert_eq!(
                planned(width, height, OCR_TILE_SIDE).len(),
                count,
                "{width} x {height}"
            );
        }
    }

    #[test]
    fn a_larger_engine_limit_does_not_make_larger_tiles() {
        assert_eq!(
            tile_plan(5_120, 2_880, u32::MAX),
            tile_plan(5_120, 2_880, OCR_TILE_SIDE)
        );
    }

    #[test]
    fn sizes_that_cannot_be_planned_are_refused() {
        let side = OCR_TILE_SIDE;
        let cases = [
            ("zero width", 0, 10, side),
            ("zero height", 10, 0, side),
            ("zero limit", 10, 10, 0),
            ("one pixel over 100 MP", 100_000_001, 1, side),
            ("over 100 MP", 10_001, 10_000, side),
            ("u32 overflow", u32::MAX, u32::MAX, side),
            ("product wraps to a small number", 65_536, 65_537, side),
            ("limit of the overlap", 257, 10, OCR_OVERLAP),
            ("too many tiles", 10_000, 10_000, 1_024),
            ("too many tiles on one axis", 100_000, 10, side),
            ("longest allowed strip", 100_000_000, 1, side),
        ];
        for (case, width, height, max_side) in cases {
            let refusal = if width == 0 || height == 0 {
                TilePlanError::Empty
            } else {
                TilePlanError::TooLarge
            };
            assert_eq!(tile_plan(width, height, max_side), Err(refusal), "{case}");
        }
        assert_eq!(planned(OCR_OVERLAP, 10, OCR_OVERLAP).len(), 1);
        assert_eq!(planned(OCR_OVERLAP + 1, 10, OCR_OVERLAP + 1).len(), 1);
    }

    #[test]
    fn time_limit_table() {
        let cases = [
            (0, 10_000),
            (1, 10_000),
            (2, 13_000),
            (6, 25_000),
            (15, 52_000),
            (17, 58_000),
            (18, 60_000),
            (40, 60_000),
            (usize::MAX, 60_000),
        ];
        for (tiles, limit) in cases {
            assert_eq!(time_limit_ms(tiles), limit, "{tiles}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 1_000,
            rng_seed: RngSeed::Fixed(0x6f63_7274_696c_6573),
            ..ProptestConfig::default()
        })]
        #[test]
        fn a_plan_covers_the_image_exactly(
            width in 1u32..=16_384,
            height in 1u32..=16_384,
            max_side in 1_024u32..=4_096,
        ) {
            let side = max_side.min(OCR_TILE_SIDE);
            let plan = tile_plan(width, height, max_side);
            let axis_tiles = |length: u32| {
                if length <= side {
                    1
                } else {
                    (length - OCR_OVERLAP).div_ceil(side - OCR_OVERLAP) as usize
                }
            };
            let expected = axis_tiles(width) * axis_tiles(height);
            let pixels = u64::from(width) * u64::from(height);
            if pixels > OCR_MAX_PIXELS || expected > OCR_MAX_TILES {
                prop_assert_eq!(plan, Err(TilePlanError::TooLarge));
                return Ok(());
            }
            let tiles = plan.unwrap().tiles;
            prop_assert_eq!(tiles.len(), expected);

            let (columns, rows) = spans(&tiles, rect_spans);
            let (owned_columns, owned_rows) = spans(&tiles, owned_spans);
            prop_assert_eq!(columns.len() * rows.len(), tiles.len());
            prop_assert_eq!(owned_columns.len() * owned_rows.len(), tiles.len());
            for (index, tile) in tiles.iter().enumerate() {
                let (column, row) = (index % columns.len(), index / columns.len());
                prop_assert_eq!(rect_spans(tile), (columns[column], rows[row]));
                prop_assert_eq!(owned_spans(tile), (owned_columns[column], owned_rows[row]));
            }
            for (length, rects, owned) in [
                (width, columns, owned_columns),
                (height, rows, owned_rows),
            ] {
                prop_assert_eq!(rects[0].0, 0);
                prop_assert_eq!(owned[0].0, 0);
                prop_assert_eq!(rects.last().map(|s| end(*s)), Some(i64::from(length)));
                prop_assert_eq!(owned.last().map(|s| end(*s)), Some(i64::from(length)));
                for (rect, owned) in rects.iter().zip(&owned) {
                    prop_assert!(rect.1 <= side);
                    prop_assert!(rect.0 <= owned.0 && end(*owned) <= end(*rect));
                }
                for pair in rects.windows(2) {
                    prop_assert!(end(pair[0]) - i64::from(pair[1].0) >= i64::from(OCR_OVERLAP));
                }
                for pair in owned.windows(2) {
                    prop_assert_eq!(end(pair[0]), i64::from(pair[1].0));
                }
            }
        }
    }
}
