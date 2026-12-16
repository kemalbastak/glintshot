use std::fmt;
use std::ops::Range;

use crate::settings::named_enum;

mod lines;
mod numbers;
mod tokens;

pub use lines::{LineCheck, check_lines};

const TAIL_CHARS: usize = 4;
const SHORT_TAIL_CHARS: usize = 2;
const SHORT_VALUE_CHARS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensitiveKind {
    Card,
    Iban,
    ApiKey,
    Jwt,
    PrivateKey,
    Secret,
}

named_enum!(SensitiveKind {
    Card => "card",
    Iban => "iban",
    ApiKey => "api_key",
    Jwt => "jwt",
    PrivateKey => "private_key",
    Secret => "secret",
});

#[derive(Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: SensitiveKind,
    pub tail: String,
}

impl Finding {
    fn of((kind, value): (SensitiveKind, &str)) -> Self {
        Self {
            kind,
            tail: tail(kind, value),
        }
    }
}

impl fmt::Debug for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Finding")
            .field("kind", &self.kind)
            .field("tail_len", &self.tail.len())
            .finish()
    }
}

pub fn detect(text: &str) -> Option<Finding> {
    number_values(&numbers::plain(text))
        .next()
        .map(Finding::of)
        .or_else(|| token_values(text).next().map(Finding::of))
}

pub(crate) fn holds_private_key(text: &str) -> bool {
    tokens::private_keys(text).next().is_some()
}

pub(crate) fn findings(text: &str) -> impl Iterator<Item = (SensitiveKind, Range<usize>)> {
    let plain = numbers::plain(text);
    let in_plain: Vec<_> = number_values(&plain)
        .map(|(kind, value)| (kind, place_in(&plain, value)))
        .collect();
    let numbers = numbers::places_in_source(text, in_plain);
    numbers
        .into_iter()
        .chain(token_values(text).map(|(kind, value)| (kind, place_in(text, value))))
}

fn number_values(plain: &str) -> impl Iterator<Item = (SensitiveKind, &str)> {
    let cards = numbers::cards(plain).map(|value| (SensitiveKind::Card, value));
    cards.chain(numbers::ibans(plain).map(|value| (SensitiveKind::Iban, value)))
}

fn token_values(text: &str) -> impl Iterator<Item = (SensitiveKind, &str)> {
    let api_keys = tokens::api_keys(text).map(|value| (SensitiveKind::ApiKey, value));
    api_keys
        .chain(tokens::jwts(text).map(|value| (SensitiveKind::Jwt, value)))
        .chain(tokens::private_keys(text).map(|value| (SensitiveKind::PrivateKey, value)))
        .chain(tokens::secrets(text).map(|value| (SensitiveKind::Secret, value)))
}

fn place_in(text: &str, part: &str) -> Range<usize> {
    let start = part.as_ptr().addr() - text.as_ptr().addr();
    start..start + part.len()
}

fn starts_word(bytes: &[u8], at: usize) -> bool {
    at == 0 || !bytes[at - 1].is_ascii_alphanumeric()
}

fn tail(kind: SensitiveKind, value: &str) -> String {
    let counts = |c: &char| match kind {
        SensitiveKind::Card | SensitiveKind::Iban => c.is_ascii_alphanumeric(),
        _ => !c.is_whitespace(),
    };
    let is_short = value.chars().filter(counts).take(SHORT_VALUE_CHARS).count() < SHORT_VALUE_CHARS;
    let kept = if is_short {
        SHORT_TAIL_CHARS
    } else {
        TAIL_CHARS
    };
    let last: Vec<char> = value.chars().rev().filter(counts).take(kept).collect();
    last.into_iter().rev().collect()
}

#[cfg(test)]
mod tests;
