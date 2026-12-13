use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};
use std::ops::Range;

use super::{OCR_MAX_TILES, OcrLine, OcrOutput, Tile};
use crate::geometry::PhysRect;
use crate::redact::Redacted;

pub const OCR_MAX_BOXES_PER_TILE: usize = 20_000;
pub const OCR_MAX_TEXT_BYTES: usize = 8 * 1_024 * 1_024;

const BORDER_SLACK: i64 = 8;
const WORD_ZONE: i64 = 128;
const COPY_DRIFT: i64 = 4;
const NARROWEST_STRIP: i64 = 128;
const WIDEST_STRIP: i64 = 1 << 17;
const MOST_SHARED_WORDS: usize = 64;

struct Limits {
    tiles: usize,
    boxes_per_tile: usize,
    checks: usize,
}

const LIMITS: Limits = Limits {
    tiles: OCR_MAX_TILES,
    boxes_per_tile: OCR_MAX_BOXES_PER_TILE,
    checks: 300_000_000,
};

pub fn merge_lines(parts: Vec<(Tile, OcrOutput)>) -> Vec<Redacted<String>> {
    merge_within(parts, &LIMITS)
}

fn merge_within(parts: Vec<(Tile, OcrOutput)>, limits: &Limits) -> Vec<Redacted<String>> {
    let mut checks = limits.checks;
    let (pieces, fragments) = pieces_of(parts, limits);
    let sheet = Sheet::new(pieces, fragments);
    let keepers = sheet.keepers(&mut checks);
    let runs = sheet.runs(&keepers, &mut checks);
    if checks == 0 {
        tracing::warn!(code = "ocr_checks_spent", pieces = sheet.pieces.len());
    }
    rows_to_text(runs)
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

    fn is_almost_level_with(self, other: Self) -> bool {
        let distance = (self.doubled_middle() - other.doubled_middle()).abs();
        5 * distance < 6 * self.len().min(other.len())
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

#[derive(Clone, Copy)]
struct InnerBorder {
    tile_edge: i64,
    line: i64,
}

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
    letters: i64,
    area: Area,
    tile: usize,
    seat: Option<Seat>,
    is_owned: bool,
    room: i64,
    cut_before: bool,
    cut_after: bool,
    is_cut_through: bool,
}

#[derive(Clone, Copy)]
struct Seat {
    fragment: usize,
    position: usize,
}

impl Piece {
    fn letter(&self) -> i64 {
        COPY_DRIFT.max(self.area.y.len() / 2)
    }

    fn can_be_copy_of(&self, other: &Self) -> bool {
        let (one, two) = (self.area.y, other.area.y);
        self.tile != other.tile
            && (one.is_level_with(two) || (!self.is_owned && one.is_almost_level_with(two)))
    }

    fn remnant_shared_with(&self, other: &Self) -> i64 {
        let is_sliver = self.area.y.len() <= 2 * COPY_DRIFT;
        let touch = if is_sliver { -COPY_DRIFT } else { COPY_DRIFT };
        if self.tile == other.tile || self.area.y.overlap(other.area.y) <= touch {
            return 0;
        }
        self.area.x.overlap(other.area.x.widened(COPY_DRIFT)).max(0)
    }

    fn keeper_among<'a>(
        &self,
        copies: impl Iterator<Item = (usize, &'a Self, bool)>,
    ) -> Option<usize> {
        let x = self.area.x;
        let mut around: Option<(i64, usize)> = None;
        let mut covers: Vec<(Span, usize, &Self)> = Vec::new();
        for (index, copy, is_read_beside) in copies {
            if x.is_within(copy.area.x, COPY_DRIFT) {
                if self.is_mostly_within(copy) {
                    return Some(index);
                }
                around = around.max(Some((x.overlap(copy.area.x), index)));
            }
            let reaches = !self.is_owned && !is_read_beside;
            let span = copy.area.x.widened(if reaches { self.letter() } else { 0 });
            if x.overlap(span) > 0 {
                covers.push((span, index, copy));
            }
        }
        if let Some((_, index)) = around {
            return Some(index);
        }
        covers.sort_by_key(|(span, ..)| span.start);
        let mut end = covers.first()?.0.start.max(x.start);
        let mut uncovered = end - x.start;
        let mut widest_hole = 0;
        for (span, ..) in &covers {
            widest_hole = widest_hole.max(span.start - end);
            end = end.max(span.end);
        }
        uncovered += (x.end - end).max(0);
        let nearest = covers
            .iter()
            .max_by_key(|(.., copy)| x.overlap(copy.area.x))
            .map(|(_, index, copy)| (*index, *copy))?;
        if nearest.1.is_counterpart_of(self) && !self.goes_on_where_it_is_cut(nearest.1) {
            return Some(nearest.0);
        }
        let outermost = [
            covers.iter().min_by_key(|(.., copy)| copy.area.x.start)?.2,
            covers.iter().max_by_key(|(.., copy)| copy.area.x.end)?.2,
        ];
        if self.starts_before_the_cut_of(outermost[0]) || self.ends_after_the_cut_of(outermost[1]) {
            return None;
        }
        if uncovered > self.letter() || 2 * uncovered >= x.len() {
            return None;
        }
        if widest_hole > self.widest_space() {
            let read: i64 = covers
                .iter()
                .map(|(.., copy)| copy.letters_shared_with(self))
                .sum();
            if read < self.letters {
                return None;
            }
        }
        Some(nearest.0)
    }

    fn is_counterpart_of(&self, other: &Self) -> bool {
        let (one, two) = (self.area.x, other.area.x);
        2 * one.overlap(two) > one.len().max(two.len()) && self.letters >= other.letters
    }

    fn is_mostly_within(&self, copy: &Self) -> bool {
        let (x, copy) = (self.area.x, copy.area.x);
        x.is_within(copy, COPY_DRIFT) && 2 * x.overlap(copy) > x.len()
    }

    fn widest_space(&self) -> i64 {
        if self.text.expose().trim().contains(char::is_whitespace) {
            self.area.y.len()
        } else {
            self.letter()
        }
    }

    fn letters_shared_with(&self, other: &Self) -> i64 {
        let shared = self.area.x.overlap(other.area.x);
        if self.area.x.is_within(other.area.x, COPY_DRIFT) {
            self.letters
        } else if shared <= COPY_DRIFT {
            0
        } else {
            let here = self.letters * shared / self.area.x.len();
            let there = other.letters * shared / other.area.x.len().max(1);
            let in_words = self
                .letters_continued_by(other)
                .max(other.letters_continued_by(self));
            self.letters.min(in_words.max(here.max(there) + 1))
        }
    }

    fn uncut_letters(&self) -> i64 {
        let cuts = i64::from(self.cut_before) + i64::from(self.cut_after);
        if cuts == 0 {
            return self.letters;
        }
        let mut words = self.text.expose().split_whitespace().map(letters_in);
        let ends = [words.next(), words.next_back()];
        let cut_word = match ends {
            [Some(first), Some(last)] => first.max(last),
            _ => 1,
        };
        self.letters - cuts * cut_word
    }

    fn letters_continued_by(&self, next: &Self) -> i64 {
        let words: Vec<&str> = self.text.expose().split_whitespace().collect();
        let next: Vec<&str> = next.text.expose().split_whitespace().collect();
        (1..=words.len().min(next.len()).min(MOST_SHARED_WORDS))
            .find(|count| words[words.len() - count..] == next[..*count])
            .map_or(0, |count| {
                next[..count].iter().copied().map(letters_in).sum()
            })
    }

    fn starts_before_the_cut_of(&self, other: &Self) -> bool {
        other.cut_before && self.area.x.start + COPY_DRIFT < other.area.x.start
    }

    fn ends_after_the_cut_of(&self, other: &Self) -> bool {
        other.cut_after && self.area.x.end > other.area.x.end + COPY_DRIFT
    }

    fn goes_on_where_it_is_cut(&self, other: &Self) -> bool {
        self.starts_before_the_cut_of(other) || self.ends_after_the_cut_of(other)
    }

    fn completes(&self, cut: &Self) -> bool {
        self.can_be_copy_of(cut)
            && cut.area.x.is_within(self.area.x, COPY_DRIFT)
            && self.goes_on_where_it_is_cut(cut)
    }

    fn shares_text_with(&self, other: &Self) -> bool {
        let (one, two) = (self.area.x, other.area.x);
        let are_single_letters = self.letters.max(other.letters) == 1;
        one.overlap(two) > if are_single_letters { COPY_DRIFT } else { 0 }
            || one.is_within(two, COPY_DRIFT)
            || two.is_within(one, COPY_DRIFT)
    }
}

struct Fragment {
    area: Area,
    text: Redacted<String>,
    gaps: Vec<Range<usize>>,
}

impl Fragment {
    fn gap(&self, index: usize) -> &str {
        self.gaps
            .get(index)
            .and_then(|gap| self.text.expose().get(gap.clone()))
            .unwrap_or_default()
    }

    fn inner_gap(&self, index: usize) -> Option<&str> {
        (index > 0 && index + 1 < self.gaps.len()).then(|| self.gap(index))
    }

    fn has_spaces(&self) -> Option<bool> {
        let mut gaps = (1..self.gaps.len()).filter_map(|index| self.inner_gap(index));
        let is_space = |gap: &str| gap.contains(char::is_whitespace);
        gaps.next()
            .map(|first| is_space(first) || gaps.any(is_space))
    }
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

    fn piece(&self, text: Redacted<String>, area: Area, seat: Option<Seat>) -> Piece {
        let letter_and_space = area.y.len() * 3 / 2 + COPY_DRIFT;
        Piece {
            letters: letters_in(text.expose()),
            text,
            area,
            tile: self.index,
            seat,
            is_owned: self.columns.owns(area.x, BORDER_SLACK)
                && self.rows.owns(area.y, BORDER_SLACK),
            room: self.columns.room(area.x).min(self.rows.room(area.y)),
            cut_before: self.columns.room_before(area.x) < letter_and_space,
            cut_after: self.columns.room_after(area.x) < letter_and_space,
            is_cut_through: self.cuts_through(area),
        }
    }

    fn keeps_whole(&self, area: Area, has_words: bool) -> bool {
        let slack = if has_words {
            -BORDER_SLACK
        } else {
            BORDER_SLACK
        };
        self.rows.owns(area.y, slack)
            && !self.columns.is_near_border(area.x)
            && self.columns.owns(area.x, 0)
    }

    fn cuts_through(&self, area: Area) -> bool {
        !self.rows.owns(area.y, BORDER_SLACK) && self.rows.room(area.y) <= COPY_DRIFT
    }
}

fn letters_in(text: &str) -> i64 {
    let letters = text.chars().filter(|c| !c.is_whitespace()).count();
    i64::try_from(letters).unwrap_or(i64::MAX)
}

fn pieces_of(parts: Vec<(Tile, OcrOutput)>, limits: &Limits) -> (Vec<Piece>, Vec<Fragment>) {
    let mut pieces = Vec::new();
    let mut fragments = Vec::new();
    for (index, (tile, output)) in within_limits(parts, limits).into_iter().enumerate() {
        let frame = Frame::new(index, &tile);
        for line in output.lines {
            let area = Area::from(line.bounds);
            if frame.keeps_whole(area, !line.words.is_empty()) {
                if !is_blank(&line.text) {
                    pieces.push(frame.piece(line.text, area, None));
                }
                continue;
            }
            let fragment = fragments.len();
            let line = SpelledLine::new(line);
            pieces.extend(line.words.into_iter().enumerate().map(|(position, word)| {
                let seat = Seat { fragment, position };
                frame.piece(
                    word.text,
                    Area {
                        x: word.x,
                        y: area.y,
                    },
                    Some(seat),
                )
            }));
            fragments.push(Fragment {
                area,
                text: line.text,
                gaps: line.gaps,
            });
        }
    }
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

struct Word {
    text: Redacted<String>,
    x: Span,
}

struct SpelledLine {
    words: Vec<Word>,
    text: Redacted<String>,
    gaps: Vec<Range<usize>>,
}

impl SpelledLine {
    fn new(line: OcrLine) -> Self {
        let mut words: Vec<Word> = line
            .words
            .into_iter()
            .filter(|word| !is_blank(&word.text))
            .map(|word| Word {
                text: word.text,
                x: Area::from(word.bounds).x,
            })
            .collect();
        if words.is_empty() {
            let word = Word {
                text: line.text,
                x: Area::from(line.bounds).x,
            };
            return Self {
                words: if is_blank(&word.text) {
                    Vec::new()
                } else {
                    vec![word]
                },
                text: Redacted::new(String::new()),
                gaps: vec![0..0, 0..0],
            };
        }
        let mut gaps = gaps_around(&words, line.text.expose());
        if gaps.is_none() {
            words.sort_by_key(|word| word.x.start);
            gaps = gaps_around(&words, line.text.expose());
        }
        if gaps.is_none() {
            words.reverse();
            gaps = gaps_around(&words, line.text.expose());
        }
        if let Some(gaps) = gaps {
            return Self {
                words,
                text: line.text,
                gaps,
            };
        }
        if !leans_right_to_left(words.iter().map(|word| &word.text)) {
            words.reverse();
        }
        let text = line.text.expose().trim();
        let is_spaced = text.is_empty() || text.contains(char::is_whitespace);
        let space = if is_spaced { " " } else { "" };
        let gaps = (0..=words.len())
            .map(|index| {
                let is_inner = (1..words.len()).contains(&index);
                0..if is_inner { space.len() } else { 0 }
            })
            .collect();
        Self {
            words,
            text: Redacted::new(space.to_owned()),
            gaps,
        }
    }
}

fn gaps_around(words: &[Word], text: &str) -> Option<Vec<Range<usize>>> {
    let mut gaps = Vec::with_capacity(words.len() + 1);
    let mut end = 0;
    for word in words {
        let word = word.text.expose().trim();
        let start = end + text.get(end..)?.find(word)?;
        gaps.push(end..start);
        end = start + word.len();
    }
    gaps.push(end..text.len());
    Some(gaps)
}

fn leans_right_to_left<'a>(texts: impl Iterator<Item = &'a Redacted<String>>) -> bool {
    let letters = texts.flat_map(|text| text.expose().chars());
    let lean = letters
        .filter(|c| c.is_alphabetic())
        .map(|c| if is_right_to_left(c) { 1 } else { -1 })
        .sum::<i64>();
    lean > 0
}

fn is_right_to_left(letter: char) -> bool {
    matches!(
        letter,
        '\u{590}'..='\u{8ff}'
            | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{feff}'
            | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}'
    )
}

fn is_blank(text: &Redacted<String>) -> bool {
    text.expose().trim().is_empty()
}

struct Candidate<'a> {
    index: usize,
    place: &'a [usize],
    turn: (bool, bool, usize, bool),
}

const BEST_READING_OF_ITS_OWNER: (bool, bool, usize, bool) = (false, false, 0, false);

struct Sheet {
    pieces: Vec<Piece>,
    fragments: Vec<Fragment>,
    seats: Vec<Vec<usize>>,
    tallest: i64,
}

impl Sheet {
    fn new(mut pieces: Vec<Piece>, fragments: Vec<Fragment>) -> Self {
        pieces.sort_by_key(|piece| piece.area.y.doubled_middle());
        let mut seated: Vec<(usize, usize, usize)> = pieces
            .iter()
            .enumerate()
            .filter_map(|(index, piece)| {
                let seat = piece.seat?;
                Some((seat.fragment, seat.position, index))
            })
            .collect();
        seated.sort_unstable();
        let mut seats: Vec<Vec<usize>> = fragments.iter().map(|_| Vec::new()).collect();
        for (fragment, _, index) in seated {
            seats[fragment].push(index);
        }
        let tallest = pieces.iter().map(|piece| piece.area.y.len()).max();
        Self {
            tallest: tallest.unwrap_or(0),
            pieces,
            fragments,
            seats,
        }
    }

    fn keepers(&self, checks: &mut usize) -> Vec<Option<usize>> {
        let pieces = &self.pieces;
        let mut keepers = vec![None; pieces.len()];
        let places = self.places(checks);
        for Candidate { index, place, turn } in self.by_best_reading(&places) {
            if turn == BEST_READING_OF_ITS_OWNER {
                keepers[index] = Some(index);
                continue;
            }
            let piece = &pieces[index];
            if piece.is_cut_through {
                let mut shared = 0;
                let complete = self
                    .near(index, checks)
                    .filter(|other| keepers[*other] == Some(*other))
                    .find(|other| {
                        shared += piece.remnant_shared_with(&pieces[*other]);
                        2 * shared > piece.area.x.len()
                    });
                keepers[index] = complete.or(Some(index));
                continue;
            }
            let is_kept_copy = |other: &usize| {
                keepers[*other] == Some(*other) && piece.can_be_copy_of(&pieces[*other])
            };
            let twin = place
                .iter()
                .copied()
                .take_while(|_| spend(checks))
                .find(|other| is_kept_copy(other) && piece.is_mostly_within(&pieces[*other]));
            let keeper = twin.or_else(|| {
                let copies = self.near(index, checks).filter(is_kept_copy).map(|other| {
                    let copy = &pieces[other];
                    (other, copy, self.is_read_beside(piece, copy))
                });
                piece.keeper_among(copies)
            });
            keepers[index] = keeper.or(Some(index));
        }
        for index in 0..pieces.len() {
            let piece = &pieces[index];
            if keepers[index] == Some(index) && (piece.cut_before || piece.cut_after) {
                let complete = self.near(index, checks).find(|other| {
                    keepers[*other] == Some(*other) && pieces[*other].completes(piece)
                });
                keepers[index] = complete.or(Some(index));
            }
        }
        for index in 0..pieces.len() {
            while let Some(keeper) =
                keepers[index].filter(|keeper| keepers[*keeper] != Some(*keeper))
            {
                keepers[index] = keepers[keeper];
            }
        }
        keepers
    }

    fn near<'a>(&'a self, index: usize, checks: &'a mut usize) -> impl Iterator<Item = usize> + 'a {
        let piece = &self.pieces[index];
        let y = piece.area.y;
        let farthest = match (piece.is_cut_through, piece.is_owned) {
            (true, _) => y.len() + self.tallest + 2 * COPY_DRIFT,
            (false, true) => y.len(),
            (false, false) => 2 * y.len(),
        };
        let is_near = move |other: &usize| {
            let other = self.pieces[*other].area.y.doubled_middle();
            (y.doubled_middle() - other).abs() < farthest
        };
        let above = (0..index).rev().take_while(is_near);
        let below = (index + 1..self.pieces.len()).take_while(is_near);
        above.chain(below).take_while(|_| spend(checks))
    }

    fn is_read_beside(&self, piece: &Piece, copy: &Piece) -> bool {
        let (x, copied) = (piece.area.x, copy.area.x);
        let distance = |other: Span| {
            if x.doubled_middle() < copied.doubled_middle() {
                (other.start - copied.start).abs()
            } else {
                (other.end - copied.end).abs()
            }
        };
        self.beside(piece).any(|other| {
            let other = other.area.x;
            let are_narrow = other.len().max(copied.len()) <= 2 * COPY_DRIFT;
            let shared = other.overlap(copied);
            let is_same_text = if are_narrow {
                shared > 0 && other.is_within(copied, COPY_DRIFT)
            } else {
                2 * shared > other.len().min(copied.len())
            };
            is_same_text && distance(other) < distance(x)
        })
    }

    fn beside(&self, piece: &Piece) -> impl Iterator<Item = &Piece> {
        let seats = piece.seat.map(|seat| {
            let line = &self.seats[seat.fragment];
            let before = seat.position.checked_sub(1);
            [before, Some(seat.position + 1)].map(|at| at.and_then(|at| line.get(at)))
        });
        seats
            .into_iter()
            .flatten()
            .flatten()
            .map(|index| &self.pieces[*index])
    }

    fn places(&self, checks: &mut usize) -> Vec<Vec<usize>> {
        let pieces = &self.pieces;
        let areas: Vec<Area> = pieces.iter().map(|piece| piece.area).collect();
        let places = connected(&areas, checks, |one, other| {
            pieces[one].shares_text_with(&pieces[other])
        });
        let mut order: Vec<usize> = (0..pieces.len()).collect();
        order.sort_by_key(|index| {
            let piece = &pieces[*index];
            (places[*index], piece.tile, piece.area.x.start)
        });
        order
            .chunk_by(|a, b| places[*a] == places[*b])
            .map(<[usize]>::to_vec)
            .collect()
    }

    fn by_best_reading<'a>(&self, places: &'a [Vec<usize>]) -> Vec<Candidate<'a>> {
        let mut candidates = Vec::with_capacity(self.pieces.len());
        for place in places {
            let is_unclaimed = !place.iter().any(|index| self.pieces[*index].is_owned);
            for (rank, reading) in self.ranked_readings(place).iter().enumerate() {
                candidates.extend(reading.iter().map(|index| {
                    let piece = &self.pieces[*index];
                    Candidate {
                        index: *index,
                        place,
                        turn: (piece.is_cut_through, is_unclaimed, rank, !piece.is_owned),
                    }
                }));
            }
        }
        candidates.sort_by_key(|candidate| candidate.turn);
        candidates
    }

    fn ranked_readings<'a>(&self, place: &'a [usize]) -> Vec<&'a [usize]> {
        let pieces_of = |reading: &'a [usize]| reading.iter().map(|index| &self.pieces[*index]);
        let mut readings: Vec<(i64, i64, &[usize])> = place
            .chunk_by(|a, b| self.pieces[*a].tile == self.pieces[*b].tile)
            .map(|reading| {
                let width = pieces_of(reading)
                    .map(|piece| piece.area.x)
                    .reduce(Span::hull)
                    .map_or(0, Span::len);
                let letters = pieces_of(reading).map(|piece| piece.letters).sum();
                (width, letters, reading)
            })
            .collect();
        let widest = readings.iter().map(|(width, ..)| *width).max();
        let height = pieces_of(place).map(|piece| piece.area.y.len()).max();
        let wide_enough = widest.zip(height).map(|(width, height)| width - height);
        let letters_enough = readings
            .iter()
            .map(|(.., reading)| pieces_of(reading).map(Piece::uncut_letters).sum::<i64>())
            .max();
        readings.sort_by_cached_key(|(width, letters, reading)| {
            let room = pieces_of(reading).map(|piece| piece.room).min();
            (
                !self.is_alone_with_its_text(reading, place),
                Some(*width) < wide_enough || Some(*letters) < letters_enough,
                !pieces_of(reading).any(|piece| piece.is_owned),
                Reverse(room),
            )
        });
        readings.into_iter().map(|(.., reading)| reading).collect()
    }

    fn is_alone_with_its_text(&self, reading: &[usize], place: &[usize]) -> bool {
        let [index] = reading else {
            return false;
        };
        let piece = &self.pieces[*index];
        let others = place
            .iter()
            .map(|other| (*other, &self.pieces[*other]))
            .filter(|(_, other)| piece.can_be_copy_of(other))
            .map(|(index, other)| (index, other, self.is_read_beside(piece, other)));
        piece.is_owned && piece.keeper_among(others).is_none()
    }

    fn runs(&self, keepers: &[Option<usize>], checks: &mut usize) -> Vec<Run> {
        let is_kept = |index: &usize| keepers[*index] == Some(*index);
        let used: Vec<usize> = (0..self.fragments.len())
            .filter(|fragment| self.seats[*fragment].iter().any(is_kept))
            .collect();
        let areas: Vec<Area> = used
            .iter()
            .map(|index| {
                let Area { x, y } = self.fragments[*index].area;
                Area {
                    x,
                    y: y.widened(1 + y.len() / 10),
                }
            })
            .collect();
        let groups = connected(&areas, checks, |one, other| {
            areas[one].x.overlap(areas[other].x) > 0
        });
        let mut members: Vec<Vec<usize>> = vec![Vec::new(); used.len()];
        for (fragment, group) in used.iter().zip(groups) {
            members[group].push(*fragment);
        }
        let mut runs: Vec<Run> = self
            .pieces
            .iter()
            .zip(0..)
            .filter(|(piece, index)| piece.seat.is_none() && is_kept(index))
            .map(|(piece, _)| Run {
                text: piece.text.expose().clone(),
                x: piece.area.x,
                y: piece.area.y,
                joins: false,
                is_right_to_left: false,
                has_spaces: None,
            })
            .collect();
        let joined = members
            .iter()
            .filter_map(|fragments| self.joined_run(fragments, keepers, checks));
        runs.extend(joined);
        runs
    }

    fn joined_run(
        &self,
        fragments: &[usize],
        keepers: &[Option<usize>],
        checks: &mut usize,
    ) -> Option<Run> {
        let is_right_to_left = self.is_right_to_left(fragments);
        let seated = || fragments.iter().flat_map(|fragment| &self.seats[*fragment]);
        let mut kept: Vec<usize> = seated()
            .copied()
            .filter(|index| keepers[*index] == Some(*index))
            .collect();
        let start = |index: &usize| (self.pieces[*index].area.x.start, self.pieces[*index].tile);
        let y = self.pieces[kept.iter().copied().min_by_key(start)?].area.y;
        let x = kept
            .iter()
            .map(|index| self.pieces[*index].area.x)
            .reduce(Span::hull)?;
        if is_right_to_left {
            kept.sort_by_key(|index| {
                let piece = &self.pieces[*index];
                (Reverse(piece.area.x.end), piece.tile)
            });
        } else {
            kept.sort_by_key(start);
        }
        let ranks: HashMap<usize, usize> = kept.iter().copied().zip(0..).collect();
        let spoken = fragments.iter().map(|fragment| {
            self.seats[*fragment]
                .iter()
                .filter_map(|index| {
                    let keeper = keepers[*index]?;
                    let x = self.pieces[*index].area.x;
                    let shared = x.overlap(self.pieces[keeper].area.x);
                    (2 * shared > x.len() || keeper == *index)
                        .then(|| ranks.get(&keeper).copied())?
                })
                .collect()
        });
        let order: Vec<usize> = in_spoken_order(kept.len(), spoken)
            .into_iter()
            .map(|rank| kept[rank])
            .collect();
        Some(Run {
            text: self.text_of(&order, checks),
            x,
            y,
            joins: true,
            is_right_to_left,
            has_spaces: fragments
                .iter()
                .filter_map(|fragment| self.fragments[*fragment].has_spaces())
                .reduce(|one, other| one || other),
        })
    }

    fn is_right_to_left(&self, fragments: &[usize]) -> bool {
        let middle = |index: &usize| self.pieces[*index].area.x.doubled_middle();
        let advance: i64 = fragments
            .iter()
            .filter_map(|fragment| {
                let line = &self.seats[*fragment];
                Some(middle(line.last()?) - middle(line.first()?))
            })
            .sum();
        match advance.cmp(&0) {
            Ordering::Less => true,
            Ordering::Greater => false,
            Ordering::Equal => leans_right_to_left(
                fragments
                    .iter()
                    .flat_map(|fragment| &self.seats[*fragment])
                    .map(|index| &self.pieces[*index].text),
            ),
        }
    }

    fn text_of(&self, order: &[usize], checks: &mut usize) -> String {
        let mut text = String::new();
        let mut previous: Option<(&Piece, Seat)> = None;
        for piece in order.iter().map(|index| &self.pieces[*index]) {
            let Some(seat) = piece.seat else {
                continue;
            };
            let word = piece.text.expose().trim();
            match previous {
                None if seat.position == 0 => {
                    text.push_str(self.fragments[seat.fragment].gap(0).trim_start());
                    text.push_str(word);
                }
                None => text.push_str(word),
                Some((before, before_seat)) => match Splice::of(before, piece, checks) {
                    Some(splice) => {
                        if splice.drops_last {
                            text.pop();
                        }
                        text.extend(word.chars().skip(splice.shared));
                    }
                    None => {
                        text.push_str(self.separator(before_seat, seat));
                        text.push_str(word);
                    }
                },
            }
            previous = Some((piece, seat));
        }
        if let Some((_, seat)) = previous {
            let fragment = &self.fragments[seat.fragment];
            if seat.position + 2 == fragment.gaps.len() {
                text.push_str(fragment.gap(seat.position + 1).trim_end());
            }
        }
        text
    }

    fn separator(&self, before: Seat, after: Seat) -> &str {
        let (one, two) = (
            &self.fragments[before.fragment],
            &self.fragments[after.fragment],
        );
        let behind = one.inner_gap(before.position + 1);
        let ahead = two.inner_gap(after.position);
        match (behind, ahead) {
            (Some(behind), Some(ahead)) if ahead.len() > behind.len() => ahead,
            (Some(gap), _) | (None, Some(gap)) => gap,
            (None, None) => separator_by(one.has_spaces(), two.has_spaces()),
        }
    }
}

fn separator_by(one: Option<bool>, other: Option<bool>) -> &'static str {
    let is_spaceless = (one, other) != (None, None) && one != Some(true) && other != Some(true);
    if is_spaceless { "" } else { " " }
}

fn in_spoken_order(count: usize, lines: impl Iterator<Item = Vec<usize>>) -> Vec<usize> {
    let mut waits_for = vec![0_usize; count];
    let mut followers: Vec<Vec<usize>> = vec![Vec::new(); count];
    for line in lines {
        for pair in line.windows(2) {
            if pair[0] != pair[1] {
                followers[pair[0]].push(pair[1]);
                waits_for[pair[1]] += 1;
            }
        }
    }
    let mut ready: BinaryHeap<Reverse<usize>> = (0..count)
        .filter(|rank| waits_for[*rank] == 0)
        .map(Reverse)
        .collect();
    let mut is_placed = vec![false; count];
    let mut unplaced = 0..count;
    let mut order = Vec::with_capacity(count);
    while let Some(rank) = ready.pop().map(|rank| rank.0).or_else(|| unplaced.next()) {
        if is_placed[rank] {
            continue;
        }
        is_placed[rank] = true;
        order.push(rank);
        for follower in &followers[rank] {
            waits_for[*follower] -= 1;
            if waits_for[*follower] == 0 {
                ready.push(Reverse(*follower));
            }
        }
    }
    order
}

struct Splice {
    drops_last: bool,
    shared: usize,
}

impl Splice {
    fn of(before: &Piece, after: &Piece, checks: &mut usize) -> Option<Self> {
        let is_ahead = before.area.x.start <= after.area.x.start;
        let (is_before_cut, is_after_cut) = if is_ahead {
            (before.cut_after, after.cut_before)
        } else {
            (before.cut_before, after.cut_after)
        };
        let overlap = before.area.x.overlap(after.area.x);
        if before.tile == after.tile
            || !(is_before_cut || is_after_cut)
            || overlap <= before.letter().min(after.letter())
        {
            return None;
        }
        let one: Vec<char> = before.text.expose().trim().chars().collect();
        let two: Vec<char> = after.text.expose().trim().chars().collect();
        let within_overlap = |text: &[char], x: Span| {
            let chars = i64::try_from(text.len()).unwrap_or(i64::MAX);
            chars.saturating_mul(overlap) / x.len().max(1)
        };
        let guesses = [
            within_overlap(&one, before.area.x),
            within_overlap(&two, after.area.x),
        ];
        let fewest = guesses[0].min(guesses[1]) * 3 / 4;
        let most = guesses[0].max(guesses[1]) * 5 / 4 + 1;
        let (fewest, most) = (
            usize::try_from(fewest).ok()?.max(1),
            usize::try_from(most).ok()?,
        );
        let ways = [(false, false), (true, false), (false, true), (true, true)];
        ways.into_iter()
            .filter(|(last, first)| (!last || is_before_cut) && (!first || is_after_cut))
            .find_map(|(drops_last, skips_first)| {
                let is_exact = !drops_last && !skips_first;
                let one = &one[..one.len() - usize::from(drops_last)];
                let two = &two[usize::from(skips_first)..];
                let longest = most
                    .min(one.len() - usize::from(skips_first).min(one.len()))
                    .min(two.len() - usize::from(drops_last).min(two.len()));
                let shortest = if is_exact { fewest } else { fewest.max(2) };
                (shortest..=longest)
                    .take_while(|shared| spend_some(checks, *shared))
                    .find(|shared| one[one.len() - shared..] == two[..*shared])
                    .map(|shared| Self {
                        drops_last,
                        shared: shared + usize::from(skips_first),
                    })
            })
    }
}

fn spend(checks: &mut usize) -> bool {
    spend_some(checks, 1)
}

fn spend_some(checks: &mut usize, count: usize) -> bool {
    let is_left = *checks > 0;
    *checks = checks.saturating_sub(count);
    is_left
}

fn connected(
    areas: &[Area],
    checks: &mut usize,
    is_linked: impl Fn(usize, usize) -> bool,
) -> Vec<usize> {
    let mut parents: Vec<usize> = (0..areas.len()).collect();
    let sorted = by_strip_and_height(areas);
    for strip in sorted.chunk_by(|a, b| a.0 == b.0) {
        for (position, (_, middle, height, first)) in strip.iter().enumerate() {
            for (_, other_middle, other_height, second) in &strip[position + 1..] {
                let distance = other_middle - middle;
                if distance >= *height || !spend(checks) {
                    break;
                }
                if distance < *other_height && is_linked(*first, *second) {
                    let (a, b) = (root(&mut parents, *first), root(&mut parents, *second));
                    parents[a.max(b)] = a.min(b);
                }
            }
        }
    }
    (0..areas.len())
        .map(|index| root(&mut parents, index))
        .collect()
}

fn by_strip_and_height(areas: &[Area]) -> Vec<(i64, i64, i64, usize)> {
    let strips = |area: &Area, width: i64| {
        let strip = |x: i64| x.clamp(0, WIDEST_STRIP - 1) / width;
        let x = area.x.widened(COPY_DRIFT);
        strip(x.start)..=strip(x.end)
    };
    let entries = |width: i64| areas.iter().map(move |area| strips(area, width).count());
    let width = std::iter::successors(Some(NARROWEST_STRIP), |width| Some(2 * width))
        .find(|width| *width >= WIDEST_STRIP || entries(*width).sum::<usize>() <= 2 * areas.len())
        .unwrap_or(WIDEST_STRIP);
    let mut sorted: Vec<(i64, i64, i64, usize)> = areas
        .iter()
        .enumerate()
        .flat_map(|(index, area)| {
            let (middle, height) = (area.y.doubled_middle(), area.y.len());
            strips(area, width).map(move |strip| (strip, middle, height, index))
        })
        .collect();
    sorted.sort_unstable();
    sorted
}

fn root(parents: &mut [usize], mut index: usize) -> usize {
    while parents[index] != index {
        parents[index] = parents[parents[index]];
        index = parents[index];
    }
    index
}

struct Run {
    text: String,
    x: Span,
    y: Span,
    joins: bool,
    is_right_to_left: bool,
    has_spaces: Option<bool>,
}

impl Run {
    fn continues(&self, before: &Self) -> bool {
        let gap = self.x.start - before.x.end;
        self.joins && before.joins && gap < self.y.len().min(before.y.len())
    }
}

fn rows_to_text(mut runs: Vec<Run>) -> Vec<Redacted<String>> {
    runs.sort_by_key(|run| (run.y.doubled_middle(), run.x.start));
    let mut lines = Vec::new();
    let mut rest = runs.as_mut_slice();
    while let Some(anchor) = rest.first().map(|run| run.y) {
        let level = rest
            .iter()
            .take_while(|run| run.y.is_level_with(anchor))
            .count();
        let (row, below) = rest.split_at_mut(level.max(1));
        row.sort_by_key(|run| run.x.start);
        let joined = row.chunk_by_mut(|before, run| run.continues(before));
        lines.extend(joined.map(|runs| Redacted::new(joined_text(runs))));
        rest = below;
    }
    lines
}

fn joined_text(runs: &mut [Run]) -> String {
    let from_the_right: i64 = runs
        .iter()
        .map(|run| {
            if run.is_right_to_left {
                run.x.len()
            } else {
                -run.x.len()
            }
        })
        .sum();
    if from_the_right > 0 {
        runs.reverse();
    }
    let mut text = String::new();
    let mut before: Option<&Run> = None;
    for run in runs.iter() {
        if let Some(before) = before {
            text.push_str(separator_by(before.has_spaces, run.has_spaces));
        }
        text.push_str(&run.text);
        before = Some(run);
    }
    text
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

    fn spelled(text: &str, y: i32, words: &[(&str, i32, u32)]) -> OcrLine {
        OcrLine {
            text: redacted(text),
            ..worded(y, 26, words)
        }
    }

    fn characters(text: &str, left: i32) -> Vec<(&str, i32, u32)> {
        text.char_indices()
            .zip(0..)
            .map(|((at, c), index)| (&text[at..at + c.len_utf8()], left + 26 * index, 26))
            .collect()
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
        let seen_below = vec![whole("stray", rect(100, 1_270, 400, 26)), below.clone()];
        let seen_above = vec![above.clone(), whole("stray", rect(100, 1_304, 400, 26))];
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
        assert_eq!(merged(2_880, 700, in_one_tile), ["left mid right"]);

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
        let middle = whole("the middle", rect(10, 1_289, 160, 26));
        let near = whole("near", rect(80, 1_288, 100, 26));
        let mut pages = parts(2_880, 2_600, vec![vec![], vec![], vec![], vec![]]);
        pages[0].1.lines = vec![near, far];
        pages[2].1.lines = vec![middle];
        assert_eq!(exposed(&merge_lines(pages.clone())), ["the middle"]);

        pages[2].1.lines = vec![whole("middle", rect(40, 1_289, 100, 26))];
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
        assert_eq!(merged(2_880, 700, vec![wordless, words]), ["one two three"]);

        let words = vec![worded(
            100,
            26,
            &[("one", 820, 100), ("two", 930, 600), ("thr", 1_540, 508)],
        )];
        let wordless = vec![whole("ne two three", rect(832, 100, 1_548, 26))];
        assert_eq!(merged(2_880, 700, vec![words, wordless]), ["one two three"]);
    }

    #[test]
    fn a_half_covered_word_keeps_its_letters() {
        let left = vec![worded(100, 26, &[("foobar", 1_300, 135), ("x", 1_440, 30)])];
        let right = vec![worded(100, 26, &[("barx", 1_390, 110), ("y", 1_520, 30)])];
        assert_eq!(merged(2_880, 700, vec![left, right]), ["foobar barx y"]);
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
                ["a Incomprehensible b"],
                "{short_left} {short_right}"
            );
        }
    }

    #[test]
    fn characters_of_a_script_without_spaces_are_joined_without_spaces() {
        let text = "漢字学習漢字学習";
        for left in (1_300..=1_500).step_by(7) {
            let line = |dx: i32| vec![spelled(text, 100, &characters(text, left + dx))];
            for dx in [0, 3, -3] {
                assert_eq!(
                    merged(2_880, 700, vec![line(0), line(dx)]),
                    [text],
                    "{left} {dx}"
                );
            }
        }
    }

    #[test]
    fn a_line_of_two_scripts_keeps_its_spaces() {
        let text = "東京 Tokyo 2026年に　3 回, ok";
        let words = [
            ("東", 1_300, 26),
            ("京", 1_326, 26),
            ("Tokyo", 1_360, 70),
            ("2026", 1_438, 56),
            ("年", 1_494, 26),
            ("に", 1_520, 26),
            ("3", 1_572, 14),
            ("回", 1_594, 26),
            ("ok", 1_640, 28),
        ];
        let part = |from: usize, to: usize| {
            let seen = words.get(from..to)?;
            let (first, last) = (seen.first()?.0, seen.last()?.0);
            let end = text.rfind(last)? + last.len();
            Some(spelled(&text[text.find(first)?..end], 100, seen))
        };
        for (left, right) in [(9, 9), (0, 0), (9, 0), (5, 3), (5, 4)] {
            let seen = vec![
                part(0, left).into_iter().collect(),
                part(right, 9).into_iter().collect(),
            ];
            assert_eq!(merged(2_880, 700, seen), [text], "{left} {right}");
        }
    }

    #[test]
    fn words_that_the_line_text_does_not_contain_follow_its_spacing() {
        let words = [("漢", 1_400, 26), ("字", 1_426, 26)];
        for (text, expected) in [("漠宇", "漢字"), ("漠 宇", "漢 字"), (" ", "漢 字")] {
            let line = || vec![spelled(text, 100, &words)];
            assert_eq!(merged(2_880, 700, vec![line(), line()]), [expected]);
        }
    }

    #[test]
    fn a_run_without_spaces_that_is_split_near_the_border_comes_out_once() {
        let text: String = ('\u{4e00}'..'\u{4e64}').collect();
        let at = |index: usize| text.char_indices().nth(index).map_or(text.len(), |c| c.0);
        let tile = |from: usize, split: usize, joined: usize, to: usize| {
            let head = &text[at(from)..at(split)];
            let tail = &text[at(joined)..at(to)];
            let x = |index: usize| 100 + 26 * index as i32;
            let mut words = vec![(head, x(from), 26 * (split - from) as u32)];
            words.extend(characters(&text[at(split)..at(joined)], x(split)));
            words.push((tail, x(joined), 26 * (to - joined) as u32));
            words.retain(|word| !word.0.is_empty());
            vec![spelled(&text[at(from)..at(to)], 100, &words)]
        };
        assert_eq!(
            merged(2_880, 700, vec![tile(0, 46, 57, 74), tile(29, 46, 57, 100)]),
            [text.as_str()]
        );
    }

    #[test]
    fn a_run_without_spaces_that_is_one_word_loses_nothing() {
        let text: String = ('\u{4e00}'..'\u{4e64}').collect();
        let part = |from: usize, to: usize, x: i32, width: u32| {
            let part: String = text.chars().skip(from).take(to - from).collect();
            let words = [(part.as_str(), x, width)];
            vec![spelled(&part, 100, &words)]
        };
        assert_eq!(
            merged(
                2_880,
                700,
                vec![part(0, 75, 98, 1_950), part(28, 100, 832, 1_868)]
            ),
            [text.as_str()]
        );

        let misread = {
            let mut line = part(28, 100, 832, 1_868);
            let other = "x".repeat(72);
            line[0].text = redacted(&other);
            line[0].words[0].text = redacted(&other);
            line
        };
        let lines = merged(2_880, 700, vec![part(0, 75, 98, 1_950), misread]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].chars().filter(|c| *c == 'x').count(), 72);
        assert!(lines[0].starts_with(&text[..75 * 3]));
    }

    #[test]
    fn halves_of_a_number_that_repeats_a_digit_lose_no_digit() {
        let number = "7000000000000000000000000000000000000001";
        let digits = |from: usize, to: usize| {
            let x = 1_700 + 14 * from as i32;
            let words = [(&number[from..to], x, 14 * (to - from) as u32)];
            vec![spelled(&number[from..to], 100, &words)]
        };
        let lines = merged(3_840, 700, vec![digits(0, 24), digits(7, 40)]);
        assert_eq!(lines.len(), 1);
        let zeros = lines[0].chars().filter(|c| *c == '0').count();
        assert!((38..=44).contains(&zeros), "{zeros}");
        assert!(lines[0].starts_with('7') && lines[0].ends_with('1'));
    }

    #[test]
    fn a_character_or_a_narrow_word_that_one_tile_missed_is_not_lost() {
        let text = "漢字学習日本語文";
        for missing in 0..8 {
            let line = |skip: Option<usize>, dx: i32| {
                let mut words = characters(text, 1_336 + dx);
                let mut read = text.to_owned();
                if let Some(skip) = skip {
                    words.remove(skip);
                    read.replace_range(skip * 3..skip * 3 + 3, "");
                }
                vec![spelled(&read, 100, &words)]
            };
            for (left, right) in [(Some(missing), None), (None, Some(missing))] {
                let lines = merged(2_880, 700, vec![line(left, 0), line(right, 2)]);
                assert_eq!(lines, [text], "{left:?} {right:?}");
            }
        }

        let words = [
            ("am", 1_380, 30),
            ("I", 1_417, 5),
            ("so", 1_429, 28),
            ("1", 1_464, 8),
            ("a", 1_479, 12),
        ];
        for missing in 0..5 {
            let mut gap = words.to_vec();
            gap.remove(missing);
            for sides in [[&words[..], &gap], [&gap, &words[..]]] {
                let lines = sides.map(|words| vec![worded(100, 26, words)]);
                assert_eq!(
                    merged(2_880, 700, lines.to_vec()),
                    ["am I so 1 a"],
                    "{missing}"
                );
            }
        }
    }

    #[test]
    fn a_line_that_only_the_neighbour_of_its_owner_read_is_kept() {
        let across = [
            ("one", 900, 200),
            ("two", 1_120, 260),
            ("three", 1_400, 200),
        ];
        let cases = [
            ("below the border", whole("x", rect(100, 1_500, 400, 26)), 0),
            ("above the border", whole("x", rect(100, 1_000, 400, 26)), 2),
            ("right of it", whole("x", rect(1_700, 300, 200, 26)), 0),
            ("left of it", whole("x", rect(900, 300, 200, 26)), 1),
            ("diagonal", whole("x", rect(1_700, 1_500, 200, 26)), 0),
            ("across both", worded(1_500, 26, &across), 1),
        ];
        for (case, line, reader) in cases {
            let expected = line.text.expose().clone();
            let mut lines = vec![vec![]; 4];
            lines[reader] = vec![line.clone()];
            assert_eq!(merged(2_880, 2_600, lines), [expected.as_str()], "{case}");
            let drift = |by: i32| {
                let mut copy = line.clone();
                copy.bounds.y += by;
                vec![copy]
            };
            let everywhere = (0..4).map(|tile| drift(tile - 1)).collect();
            assert_eq!(
                merged(2_880, 2_600, everywhere),
                [expected.as_str()],
                "{case}"
            );
        }
    }

    #[test]
    fn a_line_cut_by_the_edge_of_a_tile_stays_out() {
        let seen_in_full = [
            whole("above", rect(100, 552, 400, 26)),
            whole("above", rect(100, 530, 400, 40)),
            whole("below", rect(100, 2_030, 400, 26)),
            whole("below", rect(100, 2_034, 400, 26)),
        ];
        for (above, below) in [(0, 2), (0, 3), (1, 2)] {
            let upper = vec![
                seen_in_full[above].clone(),
                whole("below cut", rect(100, 2_030, 400, 18)),
                whole("~", rect(100, 2_045, 400, 3)),
            ];
            let lower = vec![
                whole("above cut", rect(100, 552, 400, 18)),
                whole("~", rect(100, 552, 400, 3)),
                seen_in_full[below].clone(),
            ];
            let text = merged(2_880, 2_600, vec![upper, vec![], lower, vec![]]);
            assert_eq!(text, ["above", "below"], "{above} {below}");
        }
    }

    #[test]
    fn a_line_at_the_edge_of_a_tile_that_nobody_else_read_is_kept() {
        let below = vec![
            whole("next", rect(100, 2_050, 400, 18)),
            whole("edge", rect(100, 552, 400, 18)),
        ];
        let above = vec![whole("last", rect(100, 2_030, 400, 18))];
        assert_eq!(
            merged(2_880, 2_600, vec![above, vec![], below, vec![]]),
            ["edge", "last", "next"]
        );
    }

    #[test]
    fn equal_rows_of_a_table_are_not_taken_for_copies() {
        let cell = |row: i32| whole("0.00", rect(100, 1_400 + 13 * row, 30, 14));
        for missing in 0..5 {
            let complete: Vec<OcrLine> = (0..5).map(cell).collect();
            let mut gap = complete.clone();
            gap.remove(missing);
            for drift in -3..=3 {
                let mut upper = complete.clone();
                for line in &mut upper {
                    line.bounds.y += drift;
                }
                assert_eq!(
                    merged(2_880, 2_600, vec![upper, vec![], gap.clone(), vec![]]),
                    ["0.00"; 5],
                    "{missing} {drift}"
                );
            }
        }
    }

    #[test]
    fn cells_that_two_tiles_group_into_different_lines_come_out_once() {
        let row = |y: i32, cells: &[&[(&str, i32, u32)]]| -> Vec<OcrLine> {
            cells.iter().map(|cells| worded(y, 26, cells)).collect()
        };
        for top in 1_276..=1_298 {
            let upper = row(
                top,
                &[
                    &[("10", 100, 30), ("1", 200, 2)],
                    &[("1", 300, 4), ("30", 400, 30)],
                ],
            );
            let lower = row(
                top + 1,
                &[
                    &[("10", 101, 30)],
                    &[("1", 203, 2), ("1", 301, 4)],
                    &[("30", 401, 30)],
                ],
            );
            let lines = merged(2_880, 2_600, vec![upper, vec![], lower, vec![]]);
            assert_eq!(lines.join(" "), "10 1 1 30", "{top}");
        }
    }

    #[test]
    fn a_line_without_words_that_ends_one_letter_before_the_edge_of_a_tile_goes_on() {
        for room in 0..=42 {
            let left = whole("one two three four five", rect(400, 100, 1_648 - room, 26));
            let right = whole("two three four five six", rect(860, 100, 1_440, 26));
            assert_eq!(
                merged(2_880, 700, vec![vec![left], vec![right]]),
                ["one two three four five six"],
                "{room}"
            );
        }
    }

    #[test]
    fn a_word_in_a_hole_between_two_lines_of_the_other_tile_is_not_lost() {
        let upper = vec![
            whole("zero one", rect(0, 1_288, 200, 26)),
            whole("three four", rect(400, 1_288, 300, 26)),
        ];
        let lower = vec![whole("one two three", rect(100, 1_289, 400, 26))];
        let lines = merged(2_880, 2_600, vec![upper, vec![], lower, vec![]]);
        for word in ["zero", "one", "two", "three", "four"] {
            assert!(lines.iter().any(|line| line.contains(word)), "{word}");
        }
    }

    #[test]
    fn two_tiles_that_read_the_words_in_opposite_order_lose_none() {
        let words = [("one", 1_400, 60), ("two", 1_470, 60)];
        let left = spelled("one two", 100, &words);
        let right = spelled("two one", 100, &[words[1], words[0]]);
        assert_eq!(
            merged(2_880, 700, vec![vec![left], vec![right]]),
            ["one two"]
        );
    }

    #[test]
    fn characters_around_the_words_of_a_line_are_kept() {
        let line = || {
            let words = [("one", 1_400, 60), ("two", 1_480, 60)];
            vec![spelled("(one, two).", 100, &words)]
        };
        assert_eq!(merged(2_880, 700, vec![line(), line()]), ["(one, two)."]);
    }

    #[test]
    fn a_copy_of_a_whole_line_with_more_text_wins() {
        let short = || vec![whole("one three", rect(100, 1_287, 400, 26))];
        let long = || vec![whole("one two three", rect(101, 1_288, 400, 26))];
        for (upper, lower) in [(short(), long()), (long(), short())] {
            assert_eq!(
                merged(2_880, 2_600, vec![upper, vec![], lower, vec![]]),
                ["one two three"]
            );
        }
    }

    #[test]
    fn a_line_without_words_and_the_words_of_its_neighbour_share_no_text() {
        let wordless = |text: &str, x: i32, width: u32| vec![whole(text, rect(x, 100, width, 26))];
        let words: Vec<String> = (10..70).map(|n| format!("w{n}")).collect();
        let all = words.join(" ");
        let placed = |from: usize, to: usize| {
            let words: Vec<(&str, i32, u32)> = words[from..to]
                .iter()
                .zip(from as i32..)
                .map(|(word, index)| (word.as_str(), 100 + 40 * index, 30))
                .collect();
            vec![worded(100, 26, &words)]
        };
        let left = wordless(&words[..48].join(" "), 100, 1_910);
        let right = wordless(&words[19..].join(" "), 860, 1_630);
        assert_eq!(
            merged(2_880, 700, vec![left.clone(), placed(19, 60)]),
            [all.as_str()]
        );
        assert_eq!(
            merged(2_880, 700, vec![placed(0, 48), right.clone()]),
            [all.as_str()]
        );
        let cut = wordless(&format!("{} w", words[..48].join(" ")), 100, 1_948);
        assert_eq!(merged(2_880, 700, vec![cut, right]), [all.as_str()]);
    }

    #[test]
    fn right_to_left_words_keep_their_reading_order_near_a_border() {
        let line = |dx: i32| {
            let words = [
                ("first", 1_600 + dx, 100),
                ("second", 1_450 + dx, 120),
                ("third", 1_300 + dx, 120),
            ];
            vec![worded(100, 26, &words)]
        };
        for lines in [
            vec![line(0), line(3)],
            vec![line(0), vec![]],
            vec![vec![], line(0)],
        ] {
            assert_eq!(merged(2_880, 700, lines), ["first second third"]);
        }
    }

    #[test]
    fn a_right_to_left_line_with_numbers_and_latin_words_keeps_its_order() {
        let text = "שלום 2026 New York City עולם, טוב";
        let words = [
            ("שלום", 1_760, 60),
            ("2026", 1_690, 60),
            ("New", 1_440, 50),
            ("York", 1_500, 60),
            ("City", 1_570, 60),
            ("עולם", 1_340, 60),
            ("טוב", 1_270, 60),
        ];
        for shift in (-400..=400).step_by(10) {
            let line = |dx: i32, left: i32, right: i32| {
                let seen: Vec<(&str, i32, u32)> = words
                    .iter()
                    .map(|(word, x, width)| (*word, x + shift + dx, *width))
                    .filter(|(_, x, width)| *x >= left && x + *width as i32 <= right)
                    .collect();
                let text = match seen.len() {
                    7 => text.to_owned(),
                    _ => worded(100, 26, &seen).text.into_inner(),
                };
                vec![spelled(&text, 100, &seen)]
            };
            let lines = vec![line(0, 0, 2_048), line(2, 832, 2_880)];
            let lines = merged(2_880, 700, lines);
            let plain: Vec<String> = lines.iter().map(|l| l.replace(',', "")).collect();
            assert_eq!(plain, [text.replace(',', "")], "{shift}");
        }
    }

    #[test]
    fn halves_of_a_right_to_left_line_without_words_come_out_from_the_right() {
        let left = vec![whole("שני", rect(1_300, 100, 100, 26))];
        let right = vec![whole("ראשון", rect(1_410, 100, 200, 26))];
        assert_eq!(merged(2_880, 700, vec![left, right]), ["ראשון שני"]);
    }

    #[test]
    fn blank_lines_and_blank_words_leave_no_trace() {
        let left = vec![
            whole(" \t", rect(10, 20, 100, 26)),
            spelled(
                "one two",
                100,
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
        assert_eq!(exposed(&merge_within(copies(), &limits(6))), ["upper"]);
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

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Script {
        Spaced,
        Spaceless,
        RightToLeft,
    }

    impl Script {
        fn line_of<'a>(self, words: impl Iterator<Item = (usize, &'a str)>) -> String {
            let mut words: Vec<(usize, &str)> = words.collect();
            words.sort_unstable();
            let words: Vec<&str> = words.into_iter().map(|(_, word)| word).collect();
            words.join(if self == Self::Spaceless { "" } else { " " })
        }

        fn spoken_places(self, count: usize) -> Vec<usize> {
            let mut places: Vec<usize> = (0..count).collect();
            if self == Self::RightToLeft {
                places.reverse();
                for phrase in places.chunks_mut(7) {
                    if let [.., two, three, _] = phrase {
                        std::mem::swap(two, three);
                    }
                }
            }
            places
        }
    }

    struct PageWord {
        text: String,
        spoken: usize,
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
        fn is_across(&self, x: i32) -> bool {
            let (first, last) = (&self.words[0], &self.words[self.words.len() - 1]);
            first.left <= x && x <= last.left + last.width
        }
    }

    struct Page {
        width: i32,
        height: i32,
        sizes: Sizes,
        script: Script,
        lines: Vec<PageLine>,
    }

    impl Page {
        fn written_in(mut self, script: Script) -> Self {
            self.script = script;
            for line in &mut self.lines {
                let places = script.spoken_places(line.words.len());
                for (word, place) in line.words.iter_mut().zip(places) {
                    word.spoken = place;
                }
            }
            self
        }

        fn text_of(&self, line: &PageLine) -> String {
            let words = line.words.iter().map(|w| (w.spoken, w.text.as_str()));
            self.script.line_of(words)
        }

        fn texts(&self) -> Vec<String> {
            self.lines.iter().map(|line| self.text_of(line)).collect()
        }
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
                spoken: words.len(),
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
            script: Script::Spaced,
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
            let mut words: Vec<(usize, OcrWord)> = Vec::new();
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
                let seen_letters = word.text.len() * (high - low) as usize / word.width as usize;
                let text = match (complete, low == start) {
                    (true, _) => word.text.clone(),
                    (false, true) => format!("{}~", &word.text[..seen_letters]),
                    (false, false) => {
                        format!("~{}", &word.text[word.text.len() - seen_letters..])
                    }
                };
                let seen = OcrWord {
                    text: redacted(&text),
                    bounds: rect(low, word_top, (high - low) as u32, word_height as u32),
                };
                words.push((word.spoken, seen));
            }
            let left = words.iter().map(|(_, w)| w.bounds.x).min();
            let end = words
                .iter()
                .map(|(_, w)| w.bounds.x + w.bounds.width as i32)
                .max();
            let (Some(left), Some(end)) = (left, end) else {
                continue;
            };
            let texts = words
                .iter()
                .map(|(spoken, word)| (*spoken, word.text.expose().as_str()));
            let text = page.script.line_of(texts);
            let near = borders
                .iter()
                .any(|border| left - 140 < *border && *border < end + 140);
            if !near && rng.within(0, 1) == 0 {
                words.clear();
            }
            rng.shuffle(&mut words);
            if page.script == Script::RightToLeft {
                words.sort_by_key(|(spoken, _)| *spoken);
            }
            lines.push(OcrLine {
                text: redacted(&text),
                bounds: rect(left, top, (end - left) as u32, height as u32),
                words: words.into_iter().map(|(_, word)| word).collect(),
            });
        }
        rng.shuffle(&mut lines);
        OcrOutput { lines }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Fault {
        MissedLine,
        MissedWord,
        NoWords,
    }

    fn damage(rng: &mut Rng, page: &Page, parts: &mut [(Tile, OcrOutput)], fault: Fault) {
        for line in &page.lines {
            let complete = page.text_of(line);
            let name = line.words[0].text.trim_end_matches('0');
            let readers: Vec<usize> = (0..parts.len())
                .filter(|part| position_of(&parts[*part].1, name).is_some())
                .collect();
            if readers.len() < 2 || rng.within(0, 1) == 0 {
                continue;
            }
            let victim = rng.pick(&readers);
            let word = line.words[rng.next() as usize % line.words.len()]
                .text
                .as_str();
            let row = parts[victim].0.rect.y;
            let is_across = vertical_borders(page.width, page.height)
                .iter()
                .any(|border| line.is_across(*border));
            let has_witness = readers.iter().any(|reader| {
                let (tile, output) = &parts[*reader];
                let edges = [tile.rect.y, tile.rect.y + tile.rect.height as i32];
                let is_clear_of_edges = |y: i32, height: u32| {
                    (edges[0] == 0 || y > edges[0] + 4)
                        && (edges[1] == page.height || y + (height as i32) < edges[1] - 4)
                };
                let reads = |seen: &OcrLine| match fault {
                    Fault::MissedLine => {
                        *seen.text.expose() == complete
                            && is_clear_of_edges(seen.bounds.y, seen.bounds.height)
                    }
                    Fault::MissedWord => {
                        tile.rect.y == row
                            && is_across
                            && seen.text.expose().split(' ').any(|seen| seen == word)
                    }
                    Fault::NoWords => true,
                };
                *reader != victim
                    && position_of(output, name).is_some_and(|index| reads(&output.lines[index]))
            });
            let output = &mut parts[victim].1;
            let Some(index) = position_of(output, name).filter(|_| has_witness) else {
                continue;
            };
            let seen = &mut output.lines[index];
            match fault {
                Fault::MissedLine => {
                    output.lines.remove(index);
                }
                Fault::MissedWord => {
                    seen.words.retain(|seen| seen.text.expose() != word);
                    let text = seen.text.expose().split(' ');
                    let rest: Vec<&str> = text.filter(|seen| *seen != word).collect();
                    seen.text = redacted(&rest.join(" "));
                }
                Fault::NoWords => seen.words.clear(),
            }
        }
    }

    fn position_of(output: &OcrOutput, name: &str) -> Option<usize> {
        let mut lines = output.lines.iter();
        lines.position(|line| line.text.expose().contains(name))
    }

    fn read_page(seed: u64, page: &Page, fault: Option<Fault>) -> Vec<String> {
        let mut rng = Rng(!seed);
        let tiles = planned(page.width as u32, page.height as u32);
        assert!(tiles.len() > 1, "seed {seed:#x}");
        let mut parts: Vec<(Tile, OcrOutput)> = tiles
            .iter()
            .map(|tile| (*tile, seen_by(&mut rng, page, tile)))
            .collect();
        if let Some(fault) = fault {
            damage(&mut rng, page, &mut parts, fault);
        }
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
    const PAGES: u64 = 400;
    const HARDER_PAGES: u64 = 60;

    fn assert_every_line_once(seed: u64, page: &Page, fault: Option<Fault>) {
        let (sizes, script) = (page.sizes, page.script);
        let case = format!(
            "{} x {} {sizes:?} {script:?} {fault:?}",
            page.width, page.height
        );
        let found = read_page(seed, page, fault);
        if sizes == Sizes::PerColumn {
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
                    .map(|line| page.text_of(line))
                    .collect();
                assert_same_lines(seed, &format!("{case} {prefix}"), &of_column, &expected);
            }
            assert_eq!(found.len(), page.lines.len(), "seed {seed:#x}, {case}");
        } else {
            assert_same_lines(seed, &case, &found, &page.texts());
        }
    }

    #[test]
    fn every_line_of_a_generated_page_comes_out_once_complete_and_in_order() {
        for seed in FIRST_SEED..FIRST_SEED + PAGES {
            assert_every_line_once(seed, &page(seed), None);
        }
    }

    #[test]
    fn lines_without_spaces_and_right_to_left_lines_come_out_once_and_in_order() {
        for script in [Script::Spaceless, Script::RightToLeft] {
            for seed in FIRST_SEED..FIRST_SEED + HARDER_PAGES {
                assert_every_line_once(seed, &page(seed).written_in(script), None);
            }
        }
    }

    #[test]
    fn what_one_tile_missed_comes_from_its_neighbour() {
        for (script, fault) in [
            (Script::Spaced, Fault::MissedLine),
            (Script::Spaced, Fault::MissedWord),
            (Script::RightToLeft, Fault::MissedLine),
        ] {
            for seed in FIRST_SEED..FIRST_SEED + HARDER_PAGES {
                assert_every_line_once(seed, &page(seed).written_in(script), Some(fault));
            }
        }
    }

    #[test]
    fn lines_without_words_lose_no_word_and_double_few() {
        let mut words = 0;
        let mut doubled = 0;
        for seed in FIRST_SEED..FIRST_SEED + HARDER_PAGES {
            let page = page(seed);
            let found = read_page(seed, &page, Some(Fault::NoWords)).join(" ");
            let mut counts: HashMap<&str, usize> = HashMap::new();
            for word in found.split(' ') {
                *counts.entry(word).or_default() += 1;
            }
            let edges: Vec<i32> = planned(page.width as u32, page.height as u32)
                .iter()
                .flat_map(|tile| [tile.rect.x, tile.rect.x + tile.rect.width as i32])
                .collect();
            for word in page.lines.iter().flat_map(|line| &line.words) {
                let count = counts.get(word.text.as_str()).copied().unwrap_or(0);
                let is_cut_by_drift = edges.iter().any(|edge| {
                    (word.left - edge).abs() <= 6 || (word.left + word.width - edge).abs() <= 6
                });
                assert!(
                    count > 0 || is_cut_by_drift,
                    "seed {seed:#x}: {} is lost",
                    word.text
                );
                words += 1;
                doubled += count.saturating_sub(1);
            }
        }
        assert!(1_000 * doubled < words, "{doubled} of {words}");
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
                let vertical = borders.iter().any(|b| line.is_across(*b));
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
