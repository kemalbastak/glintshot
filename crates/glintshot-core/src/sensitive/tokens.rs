use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::de::IgnoredAny;

struct KeyFormat {
    prefix: &'static str,
    min_len: usize,
    allows: fn(u8) -> bool,
}

const KEY_FORMATS: [KeyFormat; 13] = [
    KeyFormat {
        prefix: "AKIA",
        min_len: 16,
        allows: |byte| byte.is_ascii_uppercase() || byte.is_ascii_digit(),
    },
    KeyFormat::with_prefix("ghp_", 1),
    KeyFormat::with_prefix("gho_", 1),
    KeyFormat::with_prefix("github_pat_", 1),
    KeyFormat::with_prefix("xoxa-", 1),
    KeyFormat::with_prefix("xoxb-", 1),
    KeyFormat::with_prefix("xoxp-", 1),
    KeyFormat::with_prefix("xoxr-", 1),
    KeyFormat::with_prefix("sk_live_", 1),
    KeyFormat::with_prefix("rk_live_", 1),
    KeyFormat::with_prefix("sk-ant-", 1),
    KeyFormat::with_prefix("sk-", 20),
    KeyFormat::with_prefix("AIza", 35),
];

const JSON_OBJECT_IN_BASE64: char = 'e';

const PEM_BEGIN: &str = "-----BEGIN ";
const PEM_DASHES: &str = "-----";
const PEM_PRIVATE_KEY: &str = "PRIVATE KEY";

const SECRET_MIN_CHARS: usize = 32;
const SECRET_MIN_BITS_PER_CHAR: f64 = 4.2;

impl KeyFormat {
    const fn with_prefix(prefix: &'static str, min_len: usize) -> Self {
        Self {
            prefix,
            min_len,
            allows: is_base64url,
        }
    }

    fn len_at_start(&self, bytes: &[u8]) -> Option<usize> {
        let rest = bytes.strip_prefix(self.prefix.as_bytes())?;
        let len = rest.iter().take_while(|byte| (self.allows)(**byte)).count();
        (len >= self.min_len).then_some(self.prefix.len() + len)
    }
}

fn is_base64url(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

pub(super) fn api_keys(text: &str) -> impl Iterator<Item = &str> {
    let bytes = text.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < bytes.len() {
            let start = at;
            if let Some(len) = api_key_len(bytes, start) {
                at += len;
                return Some(&text[start..at]);
            }
            at += 1;
        }
        None
    })
}

fn api_key_len(bytes: &[u8], at: usize) -> Option<usize> {
    if !bytes[at].is_ascii_alphabetic() || !super::starts_word(bytes, at) {
        return None;
    }
    KEY_FORMATS
        .iter()
        .find_map(|format| format.len_at_start(&bytes[at..]))
}

pub(super) fn jwts(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c == '.' || u8::try_from(c).is_ok_and(is_base64url)))
        .flat_map(jwts_in)
}

fn jwts_in(word: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(word), |rest| Some(rest.split_once('.')?.1)).filter_map(jwt_at_start)
}

fn jwt_at_start(word: &str) -> Option<&str> {
    let (header, after_header) = word.split_once('.')?;
    if !is_json_object(header) {
        return None;
    }
    let (payload, after_payload) = after_header.split_once('.')?;
    let signature = after_payload.split('.').next().unwrap_or_default();
    (!payload.is_empty() && !signature.is_empty())
        .then(|| &word[..header.len() + payload.len() + signature.len() + 2])
}

fn is_json_object(segment: &str) -> bool {
    segment.starts_with(JSON_OBJECT_IN_BASE64)
        && URL_SAFE_NO_PAD.decode(segment).is_ok_and(|json| {
            json.starts_with(b"{") && serde_json::from_slice::<IgnoredAny>(&json).is_ok()
        })
}

pub(super) fn private_keys(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices(PEM_BEGIN).filter_map(|(at, begin)| {
        let (label, body) = text[at + begin.len()..].split_once(PEM_DASHES)?;
        (label.ends_with(PEM_PRIVATE_KEY) && !label.contains(['\r', '\n']))
            .then(|| body.split_once(PEM_DASHES).map_or(body, |(key, _)| key))
    })
}

pub(super) fn secrets(text: &str) -> impl Iterator<Item = &str> {
    text.split(ends_url).flat_map(|part| {
        part.split_once("://")
            .map_or(part, |(before_url, _)| before_url)
            .split(|c: char| !is_secret_char(c))
            .filter(|token| is_secret(token))
    })
}

fn ends_url(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '"' | '\'' | '`' | '<' | '>' | '{' | '}' | '|' | '\\' | '^' | ',' | ';'
        )
}

fn is_secret_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '_' | '=' | '-')
}

fn is_secret(token: &str) -> bool {
    token.len() >= SECRET_MIN_CHARS
        && token.contains(|c: char| c.is_ascii_alphabetic())
        && token.contains(|c: char| c.is_ascii_digit())
        && bits_per_char(token) >= SECRET_MIN_BITS_PER_CHAR
}

fn bits_per_char(token: &str) -> f64 {
    let mut counts = [0_u32; 128];
    for byte in token.bytes() {
        counts[usize::from(byte & 0x7F)] += 1;
    }
    let len = token.len() as f64;
    counts
        .into_iter()
        .filter(|count| *count > 0)
        .map(|count| {
            let share = f64::from(count) / len;
            -share * share.log2()
        })
        .sum()
}
