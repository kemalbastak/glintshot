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

pub(super) fn api_key(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    (0..bytes.len())
        .filter(|at| bytes[*at].is_ascii_alphabetic() && super::starts_word(bytes, *at))
        .find_map(|at| {
            KEY_FORMATS
                .iter()
                .find_map(|format| format.len_at_start(&bytes[at..]))
                .map(|len| &text[at..at + len])
        })
}

pub(super) fn jwt(text: &str) -> Option<&str> {
    text.split(|c: char| !(c == '.' || u8::try_from(c).is_ok_and(is_base64url)))
        .find_map(jwt_in)
}

fn jwt_in(word: &str) -> Option<&str> {
    let mut rest = word;
    while let Some((header, after_header)) = rest.split_once('.') {
        if is_json_object(header)
            && let Some((payload, after_payload)) = after_header.split_once('.')
        {
            let signature = after_payload.split('.').next().unwrap_or_default();
            if !payload.is_empty() && !signature.is_empty() {
                return Some(&rest[..header.len() + payload.len() + signature.len() + 2]);
            }
        }
        rest = after_header;
    }
    None
}

fn is_json_object(segment: &str) -> bool {
    segment.starts_with(JSON_OBJECT_IN_BASE64)
        && URL_SAFE_NO_PAD.decode(segment).is_ok_and(|json| {
            json.starts_with(b"{") && serde_json::from_slice::<IgnoredAny>(&json).is_ok()
        })
}

pub(super) fn private_key(text: &str) -> Option<&str> {
    text.match_indices(PEM_BEGIN).find_map(|(at, begin)| {
        let (label, body) = text[at + begin.len()..].split_once(PEM_DASHES)?;
        (label.ends_with(PEM_PRIVATE_KEY) && !label.contains(['\r', '\n']))
            .then(|| body.split_once(PEM_DASHES).map_or(body, |(key, _)| key))
    })
}

pub(super) fn secret(text: &str) -> Option<&str> {
    text.split(ends_url).find_map(|part| {
        part.split_once("://")
            .map_or(part, |(before_url, _)| before_url)
            .split(|c: char| !is_secret_char(c))
            .find(|token| is_secret(token))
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
