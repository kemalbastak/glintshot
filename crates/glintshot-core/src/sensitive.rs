use std::fmt;

use crate::settings::named_enum;

mod numbers;
mod tokens;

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

impl fmt::Debug for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Finding")
            .field("kind", &self.kind)
            .field("tail_len", &self.tail.len())
            .finish()
    }
}

type Detector = fn(&str) -> Option<&str>;

const NUMBER_DETECTORS: [(SensitiveKind, Detector); 2] = [
    (SensitiveKind::Card, numbers::card),
    (SensitiveKind::Iban, numbers::iban),
];

const TOKEN_DETECTORS: [(SensitiveKind, Detector); 4] = [
    (SensitiveKind::ApiKey, tokens::api_key),
    (SensitiveKind::Jwt, tokens::jwt),
    (SensitiveKind::PrivateKey, tokens::private_key),
    (SensitiveKind::Secret, tokens::secret),
];

pub fn detect(text: &str) -> Option<Finding> {
    first_finding(&NUMBER_DETECTORS, &numbers::plain(text))
        .or_else(|| first_finding(&TOKEN_DETECTORS, text))
}

fn first_finding(detectors: &[(SensitiveKind, Detector)], text: &str) -> Option<Finding> {
    detectors.iter().find_map(|&(kind, find)| {
        find(text).map(|value| Finding {
            kind,
            tail: tail(kind, value),
        })
    })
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
