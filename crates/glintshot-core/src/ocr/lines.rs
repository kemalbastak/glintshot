use std::cmp::Reverse;

use super::{OCR_MAX_TILES, OcrLine, OcrOutput, Tile};
use crate::geometry::PhysRect;
use crate::redact::Redacted;

pub const OCR_MAX_BOXES_PER_TILE: usize = 20_000;
pub const OCR_MAX_TEXT_BYTES: usize = 8 * 1_024 * 1_024;

const BORDER_SLACK: i64 = 8;
const WORD_ZONE: i64 = 128;
const COPY_DRIFT: i64 = 4;

struct Limits {
    tiles: usize,
    boxes_per_tile: usize,
    checks: usize,
}

const LIMITS: Limits = Limits {
    tiles: OCR_MAX_TILES,
    boxes_per_tile: OCR_MAX_BOXES_PER_TILE,
    checks: 500_000_000,
};

pub fn merge_lines(parts: Vec<(Tile, OcrOutput)>) -> Vec<Redacted<String>> {
    merge_within(parts, &LIMITS)
}

fn merge_within(parts: Vec<(Tile, OcrOutput)>, limits: &Limits) -> Vec<Redacted<String>> {
    let mut checks = limits.checks;
    let (mut pieces, fragments) = pieces_of(parts, limits);
    let groups = same_line_groups(&fragments, &mut checks);
    drop_words_of_other_tiles(&mut pieces, &fragments, &groups);
    let pieces = without_doubles(pieces, &mut checks);
    if checks == 0 {
        tracing::warn!(code = "ocr_checks_spent", pieces = pieces.len());
    }
    rows_to_text(runs_of(pieces, &groups))
}

#[derive(Clone, Copy)]
struct Span {
    start: i64,
    end: i64,
}

impl Span {
    fn new(start: i32, len: u32) -> Self {
        let start = i64::from(start);
        Self {
            start,
            end: start + i64::from(len),
        }
    }

    fn len(self) -> i64 {
        self.end - self.start
    }

    fn doubled_middle(self) -> i64 {
        self.start + self.end
    }

    fn overlap(self, other: Self) -> i64 {
        self.end.min(other.end) - self.start.max(other.start)
    }

    fn hull(self, other: Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    fn widened(self, by: i64) -> Self {
        Self {
            start: self.start - by,
            end: self.end + by,
        }
    }

    fn is_within(self, other: Self, drift: i64) -> bool {
        other.start - drift <= self.start && self.end <= other.end + drift
    }

    fn is_level_with(self, other: Self) -> bool {
        (self.doubled_middle() - other.doubled_middle()).abs() < self.len().min(other.len())
    }
}

#[derive(Clone, Copy)]
struct Area {
    x: Span,
    y: Span,
}

impl From<PhysRect> for Area {
    fn from(rect: PhysRect) -> Self {
        Self {
            x: Span::new(rect.x, rect.width),
            y: Span::new(rect.y, rect.height),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct InnerBorder {
    tile_edge: i64,
    line: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TileAxis {
    low: Option<InnerBorder>,
    high: Option<InnerBorder>,
}

impl TileAxis {
    fn new(rect: Span, owned: Span) -> Self {
        let border = |tile_edge: i64, line: i64| {
            (tile_edge != line).then_some(InnerBorder { tile_edge, line })
        };
        Self {
            low: border(rect.start, owned.start),
            high: border(rect.end, owned.end),
        }
    }

    fn owns(&self, span: Span, slack: i64) -> bool {
        let middle = span.doubled_middle();
        self.low.is_none_or(|b| middle >= 2 * (b.line - slack))
            && self.high.is_none_or(|b| middle < 2 * (b.line + slack))
    }

    fn is_near_border(&self, span: Span) -> bool {
        [self.low, self.high]
            .into_iter()
            .flatten()
            .any(|b| span.start - WORD_ZONE <= b.line && b.line <= span.end + WORD_ZONE)
    }

    fn room_before(&self, span: Span) -> i64 {
        self.low.map_or(i64::MAX, |b| span.start - b.tile_edge)
    }

    fn room_after(&self, span: Span) -> i64 {
        self.high.map_or(i64::MAX, |b| b.tile_edge - span.end)
    }

    fn room(&self, span: Span) -> i64 {
        self.room_before(span).min(self.room_after(span))
    }
}

struct Piece {
    text: Redacted<String>,
    area: Area,
    tile: usize,
    fragment: Option<usize>,
    is_owned: bool,
    room: i64,
    cut_before: bool,
    cut_after: bool,
}

impl Piece {
    fn can_be_copy_of(&self, other: &Self) -> bool {
        let (one, two) = (self.area.y, other.area.y);
        self.tile != other.tile
            && (one.is_level_with(two) || (!self.is_owned && one.overlap(two) > 0))
            && !self.goes_on_where_it_is_cut(other)
    }

    fn is_covered_by(&self, copies: impl Iterator<Item = Span>) -> bool {
        let x = self.area.x;
        let letter = COPY_DRIFT.max(self.area.y.len() / 2);
        let reach = if self.is_owned { 0 } else { letter };
        let mut covered: Option<Span> = None;
        for copy in copies {
            if x.is_within(copy, COPY_DRIFT) {
                return true;
            }
            let copy = copy.widened(reach);
            if x.overlap(copy) <= 0 {
                continue;
            }
            let hull = covered.map_or(copy, |span| span.hull(copy));
            let shared = x.overlap(hull);
            if 2 * shared > x.len() && x.len() - shared <= letter {
                return true;
            }
            covered = Some(hull);
        }
        false
    }

    fn goes_on_where_it_is_cut(&self, other: &Self) -> bool {
        (other.cut_before && self.area.x.start + COPY_DRIFT < other.area.x.start)
            || (other.cut_after && self.area.x.end > other.area.x.end + COPY_DRIFT)
    }

    fn shares_text_with(&self, other: &Self) -> bool {
        let (one, two) = (self.area.x, other.area.x);
        one.overlap(two) > 0 || one.is_within(two, COPY_DRIFT) || two.is_within(one, COPY_DRIFT)
    }
}

struct Fragment {
    area: Area,
    columns: TileAxis,
}

struct Frame {
    index: usize,
    columns: TileAxis,
    rows: TileAxis,
}

impl Frame {
    fn new(index: usize, tile: &Tile) -> Self {
        let (rect, owned) = (Area::from(tile.rect), Area::from(tile.owned));
        Self {
            index,
            columns: TileAxis::new(rect.x, owned.x),
            rows: TileAxis::new(rect.y, owned.y),
        }
    }

    fn piece(&self, text: Redacted<String>, area: Area, fragment: Option<usize>) -> Piece {
        Piece {
            text,
            area,
            tile: self.index,
            fragment,
            is_owned: self.columns.owns(area.x, BORDER_SLACK),
            room: self.columns.room(area.x).min(self.rows.room(area.y)),
            cut_before: self.columns.room_before(area.x) < area.y.len(),
            cut_after: self.columns.room_after(area.x) < area.y.len(),
        }
    }
}

fn pieces_of(parts: Vec<(Tile, OcrOutput)>, limits: &Limits) -> (Vec<Piece>, Vec<Fragment>) {
    let mut pieces = Vec::new();
    let mut fragments = Vec::new();
    for (index, (tile, output)) in within_limits(parts, limits).into_iter().enumerate() {
        let frame = Frame::new(index, &tile);
        for line in output.lines {
            let area = Area::from(line.bounds);
            if !frame.rows.owns(area.y, BORDER_SLACK) {
                continue;
            }
            if frame.columns.is_near_border(area.x) {
                let fragment = Some(fragments.len());
                fragments.push(Fragment {
                    area,
                    columns: frame.columns,
                });
                pieces.extend(
                    words_of(line)
                        .into_iter()
                        .map(|(text, x)| frame.piece(text, Area { x, y: area.y }, fragment)),
                );
            } else if frame.columns.owns(area.x, 0) {
                pieces.push(frame.piece(line.text, area, None));
            }
        }
    }
    pieces.retain(|piece| !is_blank(&piece.text));
    (pieces, fragments)
}

fn within_limits(mut parts: Vec<(Tile, OcrOutput)>, limits: &Limits) -> Vec<(Tile, OcrOutput)> {
    parts.sort_by_key(|(tile, _)| (tile.rect.y, tile.rect.x));
    let mut cut: usize = parts
        .drain(limits.tiles.min(parts.len())..)
        .map(|(_, output)| output.lines.len())
        .sum();
    for (_, output) in &mut parts {
        let mut boxes = 0;
        let fitting = output
            .lines
            .iter()
            .take_while(|line| {
                boxes += 1 + line.words.len();
                boxes <= limits.boxes_per_tile
            })
            .count();
        cut += output.lines.len() - fitting;
        output.lines.truncate(fitting);
    }
    if cut > 0 {
        tracing::warn!(code = "ocr_output_cut", lines = cut);
    }
    parts
}

fn words_of(line: OcrLine) -> Vec<(Redacted<String>, Span)> {
    let words: Vec<_> = line
        .words
        .into_iter()
        .filter(|word| !is_blank(&word.text))
        .map(|word| (word.text, Area::from(word.bounds).x))
        .collect();
    if words.is_empty() {
        vec![(line.text, Area::from(line.bounds).x)]
    } else {
        words
    }
}

fn is_blank(text: &Redacted<String>) -> bool {
    text.expose().trim().is_empty()
}

fn drop_words_of_other_tiles(pieces: &mut Vec<Piece>, fragments: &[Fragment], groups: &[usize]) {
    let mut readers: Vec<Vec<TileAxis>> = groups.iter().map(|_| Vec::new()).collect();
    for (fragment, group) in fragments.iter().zip(groups) {
        if !readers[*group].contains(&fragment.columns) {
            readers[*group].push(fragment.columns);
        }
    }
    pieces.retain(|piece| {
        let is_owned_by = |columns: &TileAxis| columns.owns(piece.area.x, BORDER_SLACK);
        piece
            .fragment
            .is_none_or(|fragment| readers[groups[fragment]].iter().any(is_owned_by))
    });
}

struct Candidate {
    index: usize,
    turn: (bool, usize),
}

const BEST_READING_OF_AN_OWNED_PLACE: (bool, usize) = (false, 0);

fn by_best_reading(pieces: &[Piece], checks: &mut usize) -> Vec<Candidate> {
    let areas: Vec<Area> = pieces.iter().map(|piece| piece.area).collect();
    let places = connected(&areas, checks, |one, other| {
        pieces[one].shares_text_with(&pieces[other])
    });
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    order.sort_by_key(|index| {
        let piece = &pieces[*index];
        (places[*index], piece.tile, piece.area.x.start)
    });
    let mut candidates = Vec::with_capacity(pieces.len());
    for place in order.chunk_by(|a, b| places[*a] == places[*b]) {
        let is_unclaimed = !place.iter().any(|index| pieces[*index].is_owned);
        for (rank, reading) in ranked_readings(place, pieces, &areas).iter().enumerate() {
            candidates.extend(reading.iter().map(|index| Candidate {
                index: *index,
                turn: (is_unclaimed, rank),
            }));
        }
    }
    candidates.sort_by_key(|candidate| candidate.turn);
    candidates
}

fn ranked_readings<'a>(place: &'a [usize], pieces: &[Piece], areas: &[Area]) -> Vec<&'a [usize]> {
    let mut readings: Vec<(i64, &[usize])> = place
        .chunk_by(|a, b| pieces[*a].tile == pieces[*b].tile)
        .map(|reading| (covered_width(reading, areas), reading))
        .collect();
    let widest = readings.iter().map(|(width, _)| *width).max();
    let height = place.iter().map(|index| areas[*index].y.len()).max();
    let wide_enough = widest.zip(height).map(|(width, height)| width - height);
    readings.sort_by_key(|(width, reading)| {
        let room = reading.iter().map(|index| pieces[*index].room).min();
        (Some(*width) < wide_enough, Reverse(room))
    });
    readings.into_iter().map(|(_, reading)| reading).collect()
}

fn covered_width(reading: &[usize], areas: &[Area]) -> i64 {
    let mut covered = 0;
    let mut end = i64::MIN;
    for index in reading {
        let x = areas[*index].x;
        covered += (x.end - x.start.max(end)).max(0);
        end = end.max(x.end);
    }
    covered
}

fn without_doubles(mut pieces: Vec<Piece>, checks: &mut usize) -> Vec<Piece> {
    pieces.sort_by_key(|piece| piece.area.y.doubled_middle());
    let mut kept = vec![false; pieces.len()];
    for Candidate { index, turn } in by_best_reading(&pieces, checks) {
        if turn == BEST_READING_OF_AN_OWNED_PLACE {
            kept[index] = true;
            continue;
        }
        let piece = &pieces[index];
        let farthest = piece.area.y.len() * if piece.is_owned { 1 } else { 2 };
        let is_near = |other: &usize| {
            let distance = piece.area.y.doubled_middle() - pieces[*other].area.y.doubled_middle();
            distance.abs() < farthest
        };
        let above = (0..index).rev().take_while(is_near);
        let below = (index + 1..pieces.len()).take_while(is_near);
        let copies = above
            .chain(below)
            .take_while(|_| spend(checks))
            .filter(|other| kept[*other] && piece.can_be_copy_of(&pieces[*other]))
            .map(|other| pieces[other].area.x);
        kept[index] = !piece.is_covered_by(copies);
    }
    pieces
        .into_iter()
        .zip(kept)
        .filter_map(|(piece, kept)| kept.then_some(piece))
        .collect()
}

fn spend(checks: &mut usize) -> bool {
    let is_left = *checks > 0;
    *checks = checks.saturating_sub(1);
    is_left
}

fn same_line_groups(fragments: &[Fragment], checks: &mut usize) -> Vec<usize> {
    let areas: Vec<Area> = fragments.iter().map(|fragment| fragment.area).collect();
    connected(&areas, checks, |one, other| {
        areas[one].x.overlap(areas[other].x) > 0
    })
}

fn connected(
    areas: &[Area],
    checks: &mut usize,
    is_linked: impl Fn(usize, usize) -> bool,
) -> Vec<usize> {
    let mut sorted: Vec<usize> = (0..areas.len()).collect();
    sorted.sort_by_key(|index| areas[*index].y.doubled_middle());
    let mut parents: Vec<usize> = (0..areas.len()).collect();
    for (position, first) in sorted.iter().enumerate() {
        let one = areas[*first].y;
        for second in &sorted[position + 1..] {
            let other = areas[*second].y;
            let distance = other.doubled_middle() - one.doubled_middle();
            if distance >= one.len() || *checks == 0 {
                break;
            }
            *checks -= 1;
            if one.is_level_with(other) && is_linked(*first, *second) {
                let (a, b) = (root(&mut parents, *first), root(&mut parents, *second));
                parents[a.max(b)] = a.min(b);
            }
        }
    }
    (0..areas.len())
        .map(|index| root(&mut parents, index))
        .collect()
}

fn root(parents: &mut [usize], mut index: usize) -> usize {
    while parents[index] != index {
        parents[index] = parents[parents[index]];
        index = parents[index];
    }
    index
}

struct Run {
    pieces: Vec<Piece>,
    x: Span,
    y: Span,
    joins: bool,
}

impl Run {
    fn new(mut pieces: Vec<Piece>) -> Option<Self> {
        pieces.sort_by_key(|piece| (piece.area.x.start, piece.tile));
        let first = pieces.first()?;
        let (area, joins) = (first.area, first.fragment.is_some());
        let end = pieces.iter().map(|piece| piece.area.x.end).max()?;
        Some(Self {
            x: Span {
                start: area.x.start,
                end,
            },
            y: area.y,
            joins,
            pieces,
        })
    }

    fn text(&self) -> String {
        if !self.joins {
            return self
                .pieces
                .iter()
                .map(|p| p.text.expose().as_str())
                .collect();
        }
        let words: Vec<&str> = self.pieces.iter().map(|p| p.text.expose().trim()).collect();
        words.join(" ")
    }

    fn continues(&self, before: &Self) -> bool {
        let gap = self.x.start - before.x.end;
        self.joins && before.joins && gap < self.y.len().min(before.y.len())
    }
}

fn runs_of(pieces: Vec<Piece>, groups: &[usize]) -> Vec<Run> {
    let mut grouped: Vec<Vec<Piece>> = groups.iter().map(|_| Vec::new()).collect();
    for piece in pieces {
        match piece.fragment {
            Some(fragment) => grouped[groups[fragment]].push(piece),
            None => grouped.push(vec![piece]),
        }
    }
    grouped.into_iter().filter_map(Run::new).collect()
}

fn rows_to_text(mut runs: Vec<Run>) -> Vec<Redacted<String>> {
    runs.sort_by_key(|run| (run.y.doubled_middle(), run.x.start));
    let mut lines: Vec<String> = Vec::new();
    let mut rest = runs.as_mut_slice();
    while let Some(anchor) = rest.first().map(|run| run.y) {
        let level = rest
            .iter()
            .take_while(|run| run.y.is_level_with(anchor))
            .count();
        let (row, below) = rest.split_at_mut(level.max(1));
        row.sort_by_key(|run| run.x.start);
        for (index, run) in row.iter().enumerate() {
            match lines.last_mut() {
                Some(line) if index > 0 && run.continues(&row[index - 1]) => {
                    line.push(' ');
                    line.push_str(&run.text());
                }
                _ => lines.push(run.text()),
            }
        }
        rest = below;
    }
    lines.into_iter().map(Redacted::new).collect()
}

pub fn join_lines(lines: &[Redacted<String>]) -> Option<Redacted<String>> {
    join_within(lines, OCR_MAX_TEXT_BYTES)
}

fn join_within(lines: &[Redacted<String>], max_bytes: usize) -> Option<Redacted<String>> {
    let mut joined = String::new();
    for (index, line) in lines.iter().enumerate() {
        let separator = if index == 0 { "" } else { "\n" };
        let text = line.expose().trim_end();
        let room = max_bytes - joined.len();
        if separator.len() + text.len() > room {
            joined.push_str(&separator[..separator.len().min(room)]);
            let room = max_bytes - joined.len();
            joined.push_str(&text[..text.floor_char_boundary(room)]);
            tracing::warn!(code = "ocr_text_cut", lines = lines.len() - index);
            break;
        }
        joined.push_str(separator);
        joined.push_str(text);
    }
    joined.truncate(joined.trim_end().len());
    (!joined.is_empty()).then(|| Redacted::new(joined))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::{OCR_TILE_SIDE, OcrWord, tile_plan};

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysRect {
        PhysRect {
            x,
            y,
            width,
            height,
        }
    }

    fn redacted(text: &str) -> Redacted<String> {
        Redacted::new(text.to_owned())
    }

    fn whole(text: &str, bounds: PhysRect) -> OcrLine {
        OcrLine {
            text: redacted(text),
            bounds,
            words: Vec::new(),
        }
    }

    fn worded(y: i32, height: u32, words: &[(&str, i32, u32)]) -> OcrLine {
        let left = words.iter().map(|w| w.1).min().unwrap();
        let right = words.iter().map(|w| w.1 + w.2 as i32).max().unwrap();
        let texts: Vec<&str> = words.iter().map(|w| w.0).collect();
        OcrLine {
            text: redacted(&texts.join(" ")),
            bounds: rect(left, y, (right - left) as u32, height),
            words: words
                .iter()
                .map(|(text, x, width)| OcrWord {
                    text: redacted(text),
                    bounds: rect(*x, y, *width, height),
                })
                .collect(),
        }
    }

    fn planned(width: u32, height: u32) -> Vec<Tile> {
        tile_plan(width, height, OCR_TILE_SIDE).unwrap().tiles
    }

    fn parts(width: u32, height: u32, lines: Vec<Vec<OcrLine>>) -> Vec<(Tile, OcrOutput)> {
        let tiles = planned(width, height);
        assert_eq!(tiles.len(), lines.len());
        tiles
            .into_iter()
            .zip(lines)
            .map(|(tile, lines)| (tile, OcrOutput { lines }))
            .collect()
    }

    fn exposed(lines: &[Redacted<String>]) -> Vec<&str> {
        lines.iter().map(|line| line.expose().as_str()).collect()
    }

    fn merged(width: u32, height: u32, lines: Vec<Vec<OcrLine>>) -> Vec<String> {
        exposed(&merge_lines(parts(width, height, lines)))
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn the_seams_of_the_table_pages() {
        let wide = planned(2_880, 700);
        assert_eq!(wide[0].rect, rect(0, 0, 2_048, 700));
        assert_eq!(wide[1].rect, rect(832, 0, 2_048, 700));
        assert_eq!(wide[1].owned.x, 1_440);
        let large = planned(2_880, 2_600);
        assert_eq!(large[3].rect, rect(832, 552, 2_048, 2_048));
        assert_eq!((large[3].owned.x, large[3].owned.y), (1_440, 1_300));
        let narrow = planned(3_840, 700);
        assert_eq!(narrow[1].rect.x, 1_792);
        assert_eq!(narrow[1].owned.x, 1_920);
    }

    #[test]
    fn a_line_across_a_vertical_border_comes_out_once() {
        let left = worded(
            100,
            26,
            &[
                ("one", 0, 200),
                ("two", 800, 60),
                ("three", 1_400, 80),
                ("four", 1_500, 100),
                ("fi", 2_000, 48),
            ],
        );
        let right = worded(
            103,
            26,
            &[
                ("wo", 832, 28),
                ("three", 1_402, 80),
                ("four", 1_501, 100),
                ("five", 2_001, 120),
                ("six", 2_600, 80),
            ],
        );
        assert_eq!(
            merged(2_880, 700, vec![vec![left], vec![right]]),
            ["one two three four five six"]
        );
    }

    #[test]
    fn a_long_line_loses_nothing_where_the_overlap_is_wide() {
        let left = worded(
            100,
            26,
            &[("a", 5, 700), ("b", 800, 600), ("c", 1_450, 590)],
        );
        let right = worded(100, 26, &[("b", 840, 560), ("c", 1_450, 590)]);
        assert_eq!(merged(2_880, 700, vec![vec![left], vec![right]]), ["a b c"]);
    }

    #[test]
    fn a_line_on_a_horizontal_border_comes_out_once() {
        for (upper, lower) in [
            (1_287, 1_287),
            (1_284, 1_288),
            (1_290, 1_286),
            (1_279, 1_283),
        ] {
            let first = whole("title", rect(100, upper, 400, 26));
            let second = whole("title", rect(101, lower, 400, 26));
            let text = merged(
                2_880,
                2_600,
                vec![vec![first], vec![], vec![second], vec![]],
            );
            assert_eq!(text, ["title"], "{upper} {lower}");
        }
    }

    #[test]
    fn a_line_away_from_a_horizontal_border_belongs_to_one_side() {
        let above = whole("above", rect(100, 1_270, 400, 26));
        let below = whole("below", rect(100, 1_304, 400, 26));
        let seen_below = vec![
            whole("stray above", rect(100, 1_270, 400, 26)),
            below.clone(),
        ];
        let seen_above = vec![
            above.clone(),
            whole("stray below", rect(100, 1_304, 400, 26)),
        ];
        assert_eq!(
            merged(2_880, 2_600, vec![seen_above, vec![], seen_below, vec![]]),
            ["above", "below"]
        );
    }

    #[test]
    fn a_line_on_a_corner_comes_out_once() {
        let words = |dx: i32, from: usize, to: usize| {
            let all = [
                ("alpha", 1_000 + dx, 120),
                ("beta", 1_400 + dx, 90),
                ("gamma", 1_500 + dx, 130),
            ];
            all[from..to].to_vec()
        };
        let lines = vec![
            vec![worded(1_286, 26, &words(0, 0, 3))],
            vec![worded(1_289, 26, &words(2, 0, 3))],
            vec![worded(1_288, 26, &words(1, 0, 3))],
            vec![worded(1_285, 26, &words(-1, 0, 3))],
        ];
        assert_eq!(merged(2_880, 2_600, lines), ["alpha beta gamma"]);
    }

    #[test]
    fn a_line_that_is_whole_in_one_tile_and_words_in_the_other_comes_out_once() {
        for (upper, lower) in [(1_311, 1_313), (1_313, 1_311)] {
            let line = |right: i32, y: i32| {
                worded(
                    y,
                    26,
                    &[("left", 900, 100), ("end", 1_100, (right - 1_100) as u32)],
                )
            };
            let lines = vec![
                vec![line(upper, 1_286)],
                vec![],
                vec![line(lower, 1_288)],
                vec![],
            ];
            assert_eq!(merged(2_880, 2_600, lines), ["left end"], "{upper} {lower}");
        }
    }

    #[test]
    fn two_columns_come_out_row_by_row() {
        let left = vec![
            whole("a1", rect(10, 100, 500, 26)),
            whole("a2", rect(10, 140, 500, 26)),
            worded(180, 26, &[("a3", 10, 1_390)]),
        ];
        let right = vec![
            whole("b1", rect(1_700, 98, 500, 26)),
            whole("b2", rect(1_700, 142, 500, 26)),
            worded(181, 26, &[("b3", 1_430, 300)]),
        ];
        assert_eq!(
            merged(2_880, 700, vec![left, right]),
            ["a1", "b1", "a2", "b2", "a3", "b3"]
        );
    }

    #[test]
    fn words_of_one_row_join_below_one_line_height_only() {
        for (gap, expected) in [(25, vec!["end start"]), (26, vec!["end", "start"])] {
            for shift in [0, 35] {
                let left = worded(100, 26, &[("end", 1_300 + shift, 100)]);
                let right = worded(100, 26, &[("start", 1_400 + shift + gap, 200)]);
                assert_eq!(merged(2_880, 700, vec![vec![left], vec![right]]), expected);
            }
        }
    }

    #[test]
    fn a_line_away_from_the_border_joins_no_other_line() {
        let across = || {
            vec![worded(
                100,
                26,
                &[("left", 1_300, 100), ("mid", 1_410, 190)],
            )]
        };
        let mut right = across();
        right.push(whole("other", rect(1_610, 100, 200, 26)));
        assert_eq!(
            merged(2_880, 700, vec![across(), right]),
            ["left mid", "other"]
        );
    }

    #[test]
    fn a_small_line_beside_the_middle_of_a_tall_one_stays_apart() {
        let lines = || {
            vec![
                worded(100, 80, &[("TITLE", 1_300, 300)]),
                worded(155, 10, &[("small", 1_310, 280)]),
            ]
        };
        assert_eq!(
            merged(2_880, 700, vec![lines(), lines()]),
            ["TITLE", "small"]
        );
    }

    #[test]
    fn a_wide_gap_inside_one_line_stays_inside_the_line() {
        let words = [
            ("left", 1_200, 100),
            ("mid", 1_410, 50),
            ("right", 1_600, 90),
        ];
        let in_one_tile = vec![vec![worded(100, 26, &words)], vec![]];
        assert_eq!(merged(2_880, 700, in_one_tile), ["left mid"]);

        let in_both = vec![vec![worded(100, 26, &words)], vec![worded(102, 26, &words)]];
        assert_eq!(merged(2_880, 700, in_both), ["left mid right"]);
    }

    #[test]
    fn a_staggered_column_does_not_split_a_line_across_rows() {
        let words = [("left", 1_200, 100), ("right", 1_600, 90)];
        for (left_tile, right_tile) in [(111, 115), (115, 111)] {
            let first = vec![
                whole("other", rect(10, 100, 400, 26)),
                worded(left_tile, 26, &words),
            ];
            let second = vec![worded(right_tile, 26, &words)];
            assert_eq!(
                merged(2_880, 700, vec![first, second]),
                ["other", "left right"],
                "{left_tile} {right_tile}"
            );
        }
    }

    #[test]
    fn a_narrow_word_on_a_border_comes_out_once() {
        let line = |dx: i32| {
            let words = [
                ("am", 1_410 + dx, 20),
                ("I", 1_437 + dx, 4),
                ("a", 1_446 + dx, 6),
            ];
            vec![worded(100, 13, &words)]
        };
        for (left, right) in [(0, 4), (4, 0), (2, 5)] {
            assert_eq!(
                merged(2_880, 700, vec![line(left), line(right)]),
                ["am I a"],
                "{left} {right}"
            );
        }
    }

    #[test]
    fn nested_heights_are_not_doubles() {
        let upper = vec![whole("TITLE", rect(100, 1_260, 400, 80))];
        let lower = vec![
            whole("small top", rect(110, 1_290, 300, 10)),
            whole("small low", rect(110, 1_300, 300, 10)),
        ];
        assert_eq!(
            merged(2_880, 2_600, vec![upper, vec![], lower, vec![]]),
            ["small top", "TITLE", "small low"]
        );

        let upper = vec![whole("TITLE", rect(100, 1_260, 400, 80))];
        let lower = vec![whole("TITLE", rect(100, 1_280, 400, 44))];
        assert_eq!(
            merged(2_880, 2_600, vec![upper, vec![], lower, vec![]]),
            ["TITLE"]
        );
    }

    #[test]
    fn close_lines_that_are_not_the_same_both_stay() {
        let cases = [
            (
                "below",
                rect(100, 1_287, 400, 14),
                rect(100, 1_301, 400, 14),
            ),
            (
                "beside",
                rect(100, 1_287, 400, 26),
                rect(300, 1_287, 400, 26),
            ),
        ];
        for (case, first, second) in cases {
            let text = merged(
                2_880,
                2_600,
                vec![
                    vec![whole("first", first)],
                    vec![],
                    vec![whole("second", second)],
                    vec![],
                ],
            );
            assert_eq!(text, ["first", "second"], "{case}");
        }
        let twins = vec![
            whole("first", rect(100, 1_287, 400, 26)),
            whole("second", rect(101, 1_287, 400, 26)),
        ];
        assert_eq!(
            merged(2_880, 2_600, vec![twins, vec![], vec![], vec![]]),
            ["first", "second"]
        );
    }

    #[test]
    fn the_copy_farther_from_an_inner_edge_stays() {
        let copy = |text: &str, y: i32| vec![whole(text, rect(0, y, 400, 26))];
        let cases = [
            ("equal distance", 1_287, 1_287, "upper"),
            ("upper is farther", 1_285, 1_285, "upper"),
            ("lower is farther", 1_290, 1_290, "lower"),
        ];
        for (case, upper, lower, expected) in cases {
            let lines = vec![copy("upper", upper), vec![], copy("lower", lower), vec![]];
            assert_eq!(merged(2_880, 2_600, lines), [expected], "{case}");
        }
        let mut reversed = parts(
            2_880,
            2_600,
            vec![copy("upper", 1_287), vec![], copy("lower", 1_287), vec![]],
        );
        reversed.reverse();
        assert_eq!(exposed(&merge_lines(reversed)), ["upper"]);
    }

    #[test]
    fn a_copy_of_a_removed_copy_is_not_lost() {
        let far = whole("far", rect(0, 1_290, 100, 26));
        let middle = whole("middle", rect(10, 1_289, 160, 26));
        let near = whole("near", rect(80, 1_288, 100, 26));
        let mut pages = parts(2_880, 2_600, vec![vec![], vec![], vec![], vec![]]);
        pages[0].1.lines = vec![near, far];
        pages[2].1.lines = vec![middle];
        assert_eq!(exposed(&merge_lines(pages.clone())), ["middle"]);

        pages[2].1.lines[0].bounds.x = 40;
        pages[2].1.lines[0].bounds.width = 100;
        assert_eq!(exposed(&merge_lines(pages)), ["far", "near"]);
    }

    #[test]
    fn a_line_at_the_edge_of_the_picture_stays() {
        let lines = vec![
            vec![
                whole("top", rect(-3, -9, 300, 14)),
                whole("left", rect(-40, 300, 60, 20)),
            ],
            vec![],
            vec![whole("bottom", rect(0, 2_592, 300, 20))],
            vec![whole("right", rect(2_860, 2_000, 60, 20))],
        ];
        assert_eq!(
            merged(2_880, 2_600, lines),
            ["top", "left", "right", "bottom"]
        );
    }

    #[test]
    fn a_line_without_words_near_a_border_is_not_lost() {
        let complete = vec![
            vec![whole("label", rect(1_300, 100, 280, 26))],
            vec![whole("label", rect(1_302, 101, 280, 26))],
        ];
        assert_eq!(merged(2_880, 700, complete), ["label"]);

        let mut blank_words = worded(100, 26, &[(" ", 1_300, 10), ("", 1_320, 10)]);
        blank_words.text = redacted("label");
        assert_eq!(
            merged(2_880, 700, vec![vec![blank_words], vec![]]),
            ["label"]
        );
    }

    #[test]
    fn a_word_that_two_tiles_split_differently_comes_out_once() {
        let readings: [&[(&str, i32, u32)]; 5] = [
            &[("foo-bar", 0, 86)],
            &[("foo-ba", 0, 84), ("r", 87, 3)],
            &[("foo-", 0, 48), ("bar", 50, 40)],
            &[("foo", 0, 36), ("-bar", 38, 52)],
            &[("f", 0, 10), ("oo-ba", 12, 72), ("r", 86, 4)],
        ];
        for shift in 1_300..=1_500 {
            let line = |reading: &[(&str, i32, u32)]| {
                let mut words = vec![("one", shift - 60, 50)];
                words.extend(reading.iter().map(|(text, x, w)| (*text, x + shift, *w)));
                words.push(("two", shift + 100, 50));
                vec![worded(100, 26, &words)]
            };
            for left in readings {
                for right in readings {
                    let lines = merged(2_880, 700, vec![line(left), line(right)]);
                    let letters: Vec<String> = lines.iter().map(|l| l.replace(' ', "")).collect();
                    assert_eq!(letters, ["onefoo-bartwo"], "{shift} {left:?} {right:?}");
                }
            }
        }
    }

    #[test]
    fn a_word_that_only_the_other_tile_reads_is_not_lost() {
        let complete = [("one", 1_300, 50), ("two", 1_360, 50), ("six", 1_420, 50)];
        let gap = [complete[0], complete[2]];
        assert_eq!(
            merged(
                2_880,
                700,
                vec![
                    vec![worded(100, 26, &gap)],
                    vec![worded(100, 26, &complete)]
                ]
            ),
            ["one two six"]
        );
    }

    #[test]
    fn a_line_without_words_in_one_tile_loses_nothing_to_the_words_of_the_other() {
        let words = [("one", 900, 400), ("two", 1_310, 150), ("six", 1_470, 300)];
        let complete = || vec![worded(100, 26, &words)];
        let wordless = || vec![whole("one two six", rect(901, 101, 870, 26))];
        for lines in [vec![wordless(), complete()], vec![complete(), wordless()]] {
            assert_eq!(merged(2_880, 700, lines), ["one two six"]);
        }
    }

    #[test]
    fn a_word_beyond_the_cut_end_of_a_longer_copy_is_not_lost() {
        let wordless = vec![whole("one two thre", rect(500, 100, 1_548, 26))];
        let words = vec![worded(
            100,
            26,
            &[("ne", 832, 500), ("two", 1_350, 600), ("three", 1_960, 100)],
        )];
        assert_eq!(
            merged(2_880, 700, vec![wordless, words]),
            ["one two thre three"]
        );

        let words = vec![worded(
            100,
            26,
            &[("one", 820, 100), ("two", 930, 600), ("thr", 1_540, 508)],
        )];
        let wordless = vec![whole("ne two three", rect(832, 100, 1_548, 26))];
        assert_eq!(
            merged(2_880, 700, vec![words, wordless]),
            ["one ne two three"]
        );
    }

    #[test]
    fn a_half_covered_word_keeps_its_letters() {
        let left = vec![worded(100, 26, &[("foobar", 1_300, 135), ("x", 1_440, 30)])];
        let right = vec![worded(100, 26, &[("barx", 1_390, 110), ("y", 1_520, 30)])];
        assert_eq!(merged(2_880, 700, vec![left, right]), ["foobar barx x y"]);
    }

    #[test]
    fn copies_far_from_the_border_come_out_once_when_their_boxes_drift() {
        let words = |dx: i32| {
            [
                ("one", 1_000 + dx, 20),
                ("two", 1_030 + dx, 14),
                ("six", 1_060 + dx, 18),
                ("i", 1_100 + dx, 8),
                ("end", 1_400, 100),
            ]
        };
        for (dx, dy) in [(0, 0), (8, 0), (8, -1), (-8, 1), (0, 7), (0, -7)] {
            let first = vec![worded(1_294, 13, &words(0))];
            let second = vec![worded(1_294 + dy, 13, &words(dx))];
            let link = vec![worded(1_294 + dy / 2, 13, &words(0))];
            assert_eq!(
                merged(2_880, 2_600, vec![first, second, link, vec![]]),
                ["one two six i end"],
                "{dx} {dy}"
            );
        }
    }

    #[test]
    fn lines_that_two_tiles_break_differently_come_out_once() {
        let upper = vec![whole("a b", rect(100, 1_285, 300, 26))];
        let lower = vec![
            whole("a", rect(100, 1_285, 60, 26)),
            whole("b c", rect(190, 1_285, 340, 26)),
        ];
        assert_eq!(
            merged(2_880, 2_600, vec![upper, vec![], lower, vec![]]),
            ["a", "b c"]
        );
    }

    #[test]
    fn both_halves_of_a_word_wider_than_the_overlap_stay_on_one_line() {
        for (short_left, short_right) in [(0, 0), (9, 0), (0, 9)] {
            let first = ("Incomprehe", 1_620, 428 - short_left);
            let second = ("prehensible", 1_792 + short_right, 428 - short_right as u32);
            let left = worded(100, 80, &[("a", 1_500, 60), first]);
            let right = worded(100, 80, &[second, ("b", 2_300, 60)]);
            assert_eq!(
                merged(3_840, 700, vec![vec![left], vec![right]]),
                ["a Incomprehe prehensible b"],
                "{short_left} {short_right}"
            );
        }
    }

    #[test]
    fn blank_lines_and_blank_words_leave_no_trace() {
        let left = vec![
            whole(" \t", rect(10, 20, 100, 26)),
            worded(
                100,
                26,
                &[("one ", 1_300, 50), ("  ", 1_360, 10), (" two", 1_380, 50)],
            ),
        ];
        assert_eq!(merged(2_880, 700, vec![left, vec![]]), ["one two"]);

        let mut blank_text = worded(100, 26, &[("words", 1_300, 50)]);
        blank_text.text = redacted(" ");
        assert_eq!(
            merged(2_880, 700, vec![vec![blank_text], vec![]]),
            ["words"]
        );
        assert_eq!(merge_lines(Vec::new()), []);
    }

    #[test]
    fn boxes_at_the_limits_of_the_number_range_do_not_overflow() {
        let extremes = [
            rect(i32::MIN, i32::MIN, u32::MAX, u32::MAX),
            rect(i32::MAX, i32::MAX, u32::MAX, u32::MAX),
            rect(i32::MIN, i32::MAX, 0, 0),
            rect(1_440, 1_300, 0, 0),
        ];
        let lines = extremes
            .iter()
            .map(|bounds| {
                let mut line = whole("x", *bounds);
                line.words = vec![OcrWord {
                    text: redacted("x"),
                    bounds: *bounds,
                }];
                line
            })
            .collect::<Vec<_>>();
        let seen = merged(
            2_880,
            2_600,
            vec![lines.clone(), lines.clone(), lines.clone(), lines],
        );
        assert!(!seen.is_empty());
        assert!(seen.iter().all(|line| line.split(' ').all(|w| w == "x")));
    }

    #[test]
    fn an_output_above_the_limits_is_cut_at_a_line() {
        let limits = Limits {
            tiles: 1,
            boxes_per_tile: 4,
            checks: 100,
        };
        let first = vec![
            whole("1", rect(10, 100, 100, 26)),
            worded(200, 26, &[("2", 10, 50), ("3", 100, 50)]),
            whole("4", rect(10, 300, 100, 26)),
        ];
        let second = vec![whole("5", rect(2_000, 100, 100, 26))];
        let kept = merge_within(parts(2_880, 700, vec![first, second]), &limits);
        assert_eq!(exposed(&kept), ["1", "2 3"]);
    }

    #[test]
    fn a_merge_out_of_checks_keeps_doubles_and_loses_nothing() {
        let copies = || {
            parts(
                2_880,
                2_600,
                vec![
                    vec![whole("upper", rect(0, 1_287, 400, 26))],
                    vec![],
                    vec![whole("lower", rect(0, 1_287, 400, 26))],
                    vec![],
                ],
            )
        };
        let limits = |checks| Limits {
            tiles: 4,
            boxes_per_tile: 10,
            checks,
        };
        assert_eq!(exposed(&merge_within(copies(), &limits(2))), ["upper"]);
        for spent in [0, 1] {
            assert_eq!(
                exposed(&merge_within(copies(), &limits(spent))),
                ["upper", "lower"],
                "{spent}"
            );
        }
    }

    #[test]
    fn join_table() {
        let cases: [(&[&str], Option<&str>); 9] = [
            (&[], None),
            (&[""], None),
            (&["  ", "\t", "\u{a0}"], None),
            (&["one"], Some("one")),
            (&["one  ", "two\t"], Some("one\ntwo")),
            (&["  one", "two"], Some("  one\ntwo")),
            (&["one", " ", "two"], Some("one\n\ntwo")),
            (&["one", "", "  "], Some("one")),
            (&["İstanbul", "ısparta"], Some("İstanbul\nısparta")),
        ];
        for (lines, expected) in cases {
            let lines: Vec<_> = lines.iter().map(|line| redacted(line)).collect();
            let joined = join_lines(&lines);
            assert_eq!(joined.as_ref().map(|text| text.expose().as_str()), expected);
        }
    }

    #[test]
    fn a_joined_text_never_exceeds_its_limit() {
        let lines = [redacted("abc"), redacted("ısı"), redacted("z")];
        let cases = [
            (11, "abc\nısı\nz"),
            (10, "abc\nısı"),
            (9, "abc\nısı"),
            (8, "abc\nıs"),
            (6, "abc\nı"),
            (5, "abc"),
            (4, "abc"),
            (2, "ab"),
        ];
        for (limit, expected) in cases {
            let joined = join_within(&lines, limit).unwrap();
            assert_eq!(joined.expose(), expected, "{limit}");
            assert!(joined.expose().len() <= limit);
        }
        assert_eq!(join_within(&lines, 0), None);
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut mixed = self.0;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            mixed ^ (mixed >> 31)
        }

        fn within(&mut self, low: i32, high: i32) -> i32 {
            let span = u64::try_from(high - low + 1).unwrap();
            low + i32::try_from(self.next() % span).unwrap()
        }

        fn pick<T: Copy>(&mut self, from: &[T]) -> T {
            from[self.next() as usize % from.len()]
        }

        fn shuffle<T>(&mut self, items: &mut [T]) {
            for index in (1..items.len()).rev() {
                let other = self.next() as usize % (index + 1);
                items.swap(index, other);
            }
        }
    }

    const PAGE_SIZES: [(i32, i32); 8] = [
        (2_880, 700),
        (2_880, 2_600),
        (3_400, 2_600),
        (5_120, 700),
        (3_840, 2_600),
        (3_840, 3_840),
        (5_120, 2_880),
        (10_000, 400),
    ];
    const TEXT_SIZES: [i32; 4] = [13, 20, 26, 48];
    const WIDEST_WORD: i32 = 230;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Sizes {
        Plain,
        PerPage,
        PerRow,
        PerColumn,
    }

    struct PageWord {
        text: String,
        left: i32,
        width: i32,
        top: i32,
        height: i32,
    }

    struct PageLine {
        column: usize,
        top: i32,
        height: i32,
        words: Vec<PageWord>,
    }

    impl PageLine {
        fn text(&self) -> String {
            let words: Vec<&str> = self.words.iter().map(|w| w.text.as_str()).collect();
            words.join(" ")
        }
    }

    struct Page {
        width: i32,
        height: i32,
        sizes: Sizes,
        lines: Vec<PageLine>,
    }

    fn vertical_borders(width: i32, height: i32) -> Vec<i32> {
        planned(width as u32, height as u32)
            .iter()
            .map(|tile| tile.owned.x)
            .filter(|x| *x > 0)
            .collect()
    }

    fn column_spans(rng: &mut Rng, width: i32, height: i32, tallest: i32) -> Vec<(i32, i32)> {
        let count = rng.within(1, 3);
        let borders = vertical_borders(width, height);
        let mut left = rng.within(0, 20);
        let mut spans = Vec::new();
        for index in 1..=count {
            let even = width * index / count;
            let end = if index == count {
                width - rng.within(0, 20)
            } else if rng.within(0, 1) == 0 {
                rng.pick(&borders) + rng.within(-160, 160)
            } else {
                even + rng.within(-100, 100)
            };
            if end - left < 400 {
                continue;
            }
            spans.push((left, end));
            left = end + rng.within(tallest * 2, tallest * 5);
        }
        spans
    }

    fn page_line(
        rng: &mut Rng,
        name: &str,
        (column, (left, end)): (usize, (i32, i32)),
        (top, height): (i32, i32),
        widest_gap: i32,
    ) -> PageLine {
        let stop = if rng.within(0, 2) == 0 {
            end
        } else {
            rng.within(left + 100, end)
        };
        let mut words = Vec::new();
        let mut x = left;
        loop {
            let width = (rng.within(1, 12) * height / 2).clamp(4, WIDEST_WORD);
            if x + width > end || (words.len() >= 3 && x + width > stop) {
                break;
            }
            let short = rng.within(0, height * 2 / 5);
            words.push(PageWord {
                text: format!("{name}w{}", words.len()),
                left: x,
                width,
                top: top + rng.within(0, short),
                height: height - short,
            });
            x += width + rng.within(height / 4, (height * widest_gap / 10).max(height / 4));
        }
        PageLine {
            column,
            top,
            height,
            words,
        }
    }

    fn page(seed: u64) -> Page {
        let mut rng = Rng(seed);
        let (width, height) = rng.pick(&PAGE_SIZES);
        let sizes = rng.pick(&[
            Sizes::Plain,
            Sizes::PerPage,
            Sizes::PerRow,
            Sizes::PerColumn,
        ]);
        let widest_gap = rng.pick(&[5, 16]);
        let page_size = rng.pick(&TEXT_SIZES);
        let tallest = 48;
        let columns = column_spans(&mut rng, width, height, tallest);
        let mut lines = Vec::new();
        if sizes == Sizes::PerColumn {
            for (column, span) in columns.iter().enumerate() {
                let size = rng.pick(&TEXT_SIZES);
                let mut top = rng.within(0, 40);
                while top + size <= height {
                    let name = format!("c{column}y{top}");
                    let at = (column, *span);
                    lines.push(page_line(&mut rng, &name, at, (top, size), widest_gap));
                    top += size + rng.within(size / 4 + 1, size);
                }
            }
        } else {
            let mut top = rng.within(0, 40);
            loop {
                let size = match sizes {
                    Sizes::Plain | Sizes::PerColumn => 26,
                    Sizes::PerPage => page_size,
                    Sizes::PerRow => rng.pick(&TEXT_SIZES),
                };
                if top + size > height {
                    break;
                }
                for (column, span) in columns.iter().enumerate() {
                    let name = format!("c{column}y{top}");
                    let at = (column, *span);
                    lines.push(page_line(&mut rng, &name, at, (top, size), widest_gap));
                }
                top += size + rng.within(size / 4 + 1, size);
            }
        }
        lines.retain(|line| !line.words.is_empty());
        Page {
            width,
            height,
            sizes,
            lines,
        }
    }

    fn seen_by(rng: &mut Rng, page: &Page, tile: &Tile) -> OcrOutput {
        let frame = tile.rect;
        let (right, bottom) = (frame.x + frame.width as i32, frame.y + frame.height as i32);
        let borders = vertical_borders(page.width, page.height);
        let mut lines = Vec::new();
        for line in &page.lines {
            let (dx, dy) = (rng.within(-1, 1), rng.within(-2, 2));
            let clip = |top: i32, height: i32| {
                let low = if frame.y == 0 { top } else { top.max(frame.y) };
                let high = if bottom == page.height {
                    top + height
                } else {
                    (top + height).min(bottom)
                };
                (high - low >= 3).then_some((low, high - low))
            };
            let Some((top, height)) = clip(line.top + dy, line.height) else {
                continue;
            };
            let mut words = Vec::new();
            for word in &line.words {
                let start = word.left + dx + rng.within(-1, 1);
                let end = start + word.width;
                let low = if frame.x == 0 {
                    start
                } else {
                    start.max(frame.x)
                };
                let high = if right == page.width {
                    end
                } else {
                    end.min(right)
                };
                if high - low < 3 {
                    continue;
                }
                let Some((word_top, word_height)) = clip(word.top + dy, word.height) else {
                    continue;
                };
                let complete = (low, high, height) == (start, end, line.height);
                let mark = if complete { "" } else { "~" };
                words.push(OcrWord {
                    text: redacted(&format!("{}{mark}", word.text)),
                    bounds: rect(low, word_top, (high - low) as u32, word_height as u32),
                });
            }
            let left = words.iter().map(|w| w.bounds.x).min();
            let end = words
                .iter()
                .map(|w| w.bounds.x + w.bounds.width as i32)
                .max();
            let (Some(left), Some(end)) = (left, end) else {
                continue;
            };
            let text = exposed(&words.iter().map(|w| w.text.clone()).collect::<Vec<_>>()).join(" ");
            let near = borders
                .iter()
                .any(|border| left - 140 < *border && *border < end + 140);
            if !near && rng.within(0, 1) == 0 {
                words.clear();
            }
            rng.shuffle(&mut words);
            lines.push(OcrLine {
                text: redacted(&text),
                bounds: rect(left, top, (end - left) as u32, height as u32),
                words,
            });
        }
        rng.shuffle(&mut lines);
        OcrOutput { lines }
    }

    fn read_page(seed: u64, page: &Page) -> Vec<String> {
        let mut rng = Rng(!seed);
        let tiles = planned(page.width as u32, page.height as u32);
        assert!(tiles.len() > 1, "seed {seed:#x}");
        let parts = tiles
            .iter()
            .map(|tile| (*tile, seen_by(&mut rng, page, tile)))
            .collect();
        merge_lines(parts)
            .into_iter()
            .map(Redacted::into_inner)
            .collect()
    }

    fn assert_same_lines(seed: u64, case: &str, found: &[String], expected: &[String]) {
        let first = found
            .iter()
            .zip(expected)
            .position(|(a, b)| a != b)
            .unwrap_or(found.len().min(expected.len()));
        assert!(
            found == expected,
            "seed {seed:#x}, {case}: {} lines instead of {}, first difference at {first}:\n\
             found    {:?}\nexpected {:?}",
            found.len(),
            expected.len(),
            found.get(first),
            expected.get(first),
        );
    }

    const FIRST_SEED: u64 = 0x6f63_7200_0000_0000;
    const PAGES: u64 = 1_000;
    #[test]
    fn every_line_of_a_generated_page_comes_out_once_complete_and_in_order() {
        for seed in FIRST_SEED..FIRST_SEED + PAGES {
            let page = page(seed);
            let case = format!("{} x {} {:?}", page.width, page.height, page.sizes);
            let found = read_page(seed, &page);
            if page.sizes == Sizes::PerColumn {
                for column in 0..3 {
                    let prefix = format!("c{column}");
                    let of_column: Vec<String> = found
                        .iter()
                        .filter(|line| line.starts_with(&prefix))
                        .cloned()
                        .collect();
                    let expected: Vec<String> = page
                        .lines
                        .iter()
                        .filter(|line| line.column == column)
                        .map(PageLine::text)
                        .collect();
                    assert_same_lines(seed, &format!("{case} {prefix}"), &of_column, &expected);
                }
                assert_eq!(found.len(), page.lines.len(), "seed {seed:#x}, {case}");
            } else {
                let expected: Vec<String> = page.lines.iter().map(PageLine::text).collect();
                assert_same_lines(seed, &case, &found, &expected);
            }
        }
    }

    #[test]
    fn the_generated_pages_reach_every_hard_place() {
        let mut on_vertical = 0;
        let mut on_horizontal = 0;
        let mut on_corner = 0;
        let mut at_edge = 0;
        let mut wide_gaps = 0;
        let mut columns = [0; 3];
        for seed in FIRST_SEED..FIRST_SEED + PAGES {
            let page = page(seed);
            let borders = vertical_borders(page.width, page.height);
            let rows: Vec<i32> = planned(page.width as u32, page.height as u32)
                .iter()
                .map(|tile| tile.owned.y)
                .filter(|y| *y > 0)
                .collect();
            columns[page.lines.iter().map(|line| line.column).max().unwrap()] += 1;
            for line in &page.lines {
                let (first, last) = (&line.words[0], &line.words[line.words.len() - 1]);
                let end = last.left + last.width;
                let vertical = borders.iter().any(|b| first.left <= *b && *b <= end);
                let middle = line.top + line.height / 2;
                let horizontal = rows.iter().any(|b| (middle - b).abs() <= 8);
                on_vertical += usize::from(vertical);
                on_horizontal += usize::from(horizontal);
                on_corner += usize::from(vertical && horizontal);
                at_edge += usize::from(
                    first.left <= 2
                        || line.top <= 2
                        || end >= page.width - 2
                        || line.top + line.height >= page.height - 2,
                );
                wide_gaps += line
                    .words
                    .windows(2)
                    .filter(|w| w[1].left - w[0].left - w[0].width > line.height)
                    .count();
            }
        }
        let reached = [
            on_vertical,
            on_horizontal,
            on_corner,
            at_edge,
            wide_gaps,
            columns[0],
            columns[1],
            columns[2],
        ];
        assert!(reached.iter().all(|count| *count >= 30), "{reached:?}");
    }
}
