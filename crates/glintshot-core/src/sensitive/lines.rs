use std::fmt;
use std::ops::Range;

use super::{SensitiveKind, findings, numbers};

const MAX_LINES_JOINED_TIGHT: usize = 4;
const MAX_DIGITS_AROUND_CARD: usize = 24;

#[derive(Clone, PartialEq, Eq)]
pub enum LineCheck {
    Clean,
    Drop(Vec<usize>),
    Spans,
}

impl fmt::Debug for LineCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clean => f.write_str("Clean"),
            Self::Drop(lines) => f.debug_struct("Drop").field("lines", &lines.len()).finish(),
            Self::Spans => f.write_str("Spans"),
        }
    }
}

pub fn check_lines(lines: &[&str]) -> LineCheck {
    let lines: Vec<&str> = lines.iter().map(|line| trimmed(line)).collect();
    let mut has_finding = vec![false; lines.len()];
    let mut is_dropped = vec![false; lines.len()];
    for (at, line) in lines.iter().enumerate() {
        let before = at.checked_sub(1).map_or("", |before| lines[before]);
        let after = lines.get(at + 1).copied().unwrap_or_default();
        for (_, place) in findings(line) {
            has_finding[at] = true;
            is_dropped[at] = true;
            if place.start == 0 && may_hold_head(before) {
                return LineCheck::Spans;
            }
            if place.end == line.len() && !after.is_empty() {
                if may_be_only_tail(after) {
                    return LineCheck::Spans;
                }
                is_dropped[at + 1] = true;
            }
        }
    }

    let open: Vec<usize> = (0..lines.len())
        .filter(|at| !has_finding[*at] && !lines[*at].is_empty())
        .collect();
    let digits_across = digits_across_line_ends(&lines);
    let is_split = open.chunk_by(|at, next| at + 1 == *next).any(|block| {
        let place = block[0]..block[0] + block.len();
        holds_split_secret(&lines[place.clone()], &digits_across[place])
    });
    if is_split {
        return LineCheck::Spans;
    }

    let dropped: Vec<usize> = (0..lines.len()).filter(|at| is_dropped[*at]).collect();
    if dropped.is_empty() {
        LineCheck::Clean
    } else {
        LineCheck::Drop(dropped)
    }
}

fn trimmed(line: &str) -> &str {
    line.trim_matches(|c: char| c.is_whitespace() || numbers::is_invisible(c))
}

fn is_one_token(line: &str) -> bool {
    !line.is_empty() && !line.contains(char::is_whitespace)
}

fn may_be_only_tail(line: &str) -> bool {
    is_one_token(line) || numbers::plain(line).bytes().all(is_in_number)
}

fn may_hold_head(line: &str) -> bool {
    is_one_token(line)
        || line
            .split_whitespace()
            .next_back()
            .is_some_and(|token| numbers::plain(token).contains(|c: char| c.is_ascii_digit()))
}

fn has_letter_and_digit(piece: &str) -> bool {
    piece.contains(|c: char| c.is_ascii_alphabetic())
        && piece.contains(|c: char| c.is_ascii_digit())
}

fn is_in_number(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b' ' | b'-')
}

fn digits_across_line_ends(lines: &[&str]) -> Vec<usize> {
    let numbers: Vec<NumberEdges> = lines.iter().map(|line| NumberEdges::of(line)).collect();
    let mut across = Vec::with_capacity(lines.len());
    let mut before = 0;
    for line in &numbers {
        before = line.trailing + if line.is_whole { before } else { 0 };
        across.push(before);
    }
    let mut after = 0;
    for (line, across) in numbers.iter().zip(&mut across).rev() {
        *across += after;
        after = line.leading + if line.is_whole { after } else { 0 };
    }
    across
}

struct NumberEdges {
    leading: usize,
    trailing: usize,
    is_whole: bool,
}

impl NumberEdges {
    fn of(line: &str) -> Self {
        let plain = numbers::plain(line);
        let digits = |bytes: &mut dyn Iterator<Item = u8>| {
            bytes
                .take_while(|byte| is_in_number(*byte))
                .filter(u8::is_ascii_digit)
                .count()
        };
        Self {
            leading: digits(&mut plain.bytes()),
            trailing: digits(&mut plain.bytes().rev()),
            is_whole: !plain.is_empty() && plain.bytes().all(is_in_number),
        }
    }
}

fn holds_split_secret(block: &[&str], digits_across: &[usize]) -> bool {
    if block.len() < 2 {
        return false;
    }
    let tight = (0..block.len()).flat_map(|first| {
        (2..=MAX_LINES_JOINED_TIGHT)
            .filter_map(move |count| block.get(first..first + count))
            .map(move |lines| Joined::new(lines, "", &digits_across[first..]))
    });
    std::iter::once(Joined::new(block, " ", digits_across))
        .chain(tight)
        .any(|joined| joined.holds_secret())
}

struct Joined<'a> {
    text: String,
    line_starts: Vec<usize>,
    digits_across: &'a [usize],
}

impl<'a> Joined<'a> {
    fn new(lines: &[&str], separator: &str, digits_across: &'a [usize]) -> Self {
        let mut text = String::new();
        let mut line_starts = Vec::with_capacity(lines.len());
        for (at, line) in lines.iter().enumerate() {
            if at > 0 {
                text.push_str(separator);
            }
            line_starts.push(text.len());
            text.push_str(line);
        }
        Self {
            text,
            line_starts,
            digits_across,
        }
    }

    fn holds_secret(&self) -> bool {
        findings(&self.text).any(|(kind, place)| self.counts(kind, &place))
    }

    fn counts(&self, kind: SensitiveKind, place: &Range<usize>) -> bool {
        let next_line = self.line_starts.partition_point(|at| *at <= place.start);
        match kind {
            SensitiveKind::Card => self.digits_across[next_line - 1] <= MAX_DIGITS_AROUND_CARD,
            SensitiveKind::Secret => {
                let mut piece_start = place.start;
                self.line_starts[next_line..]
                    .iter()
                    .take_while(|at| **at < place.end)
                    .all(|at| {
                        let piece = &self.text[piece_start..*at];
                        piece_start = *at;
                        has_letter_and_digit(piece)
                    })
            }
            _ => true,
        }
    }
}
