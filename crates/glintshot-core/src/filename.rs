use std::fmt;

use unicode_normalization::UnicodeNormalization;

use crate::clock::LocalDateTime;

mod matcher;

pub use matcher::NameMatcher;

pub const MAX_FILENAME_CHARS: usize = 200;

pub struct FilenameContext<'a> {
    pub now: LocalDateTime,
    pub counter: u64,
    pub app: Option<&'a str>,
}

impl fmt::Debug for FilenameContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilenameContext")
            .field("now", &self.now)
            .field("counter", &self.counter)
            .field("app_len", &self.app.map(str::len))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FilenameError {
    #[error("file name pattern is empty")]
    EmptyPattern,
    #[error("file name pattern has no valid characters")]
    NoValidCharacters,
    #[error("file name pattern has {chars} characters")]
    TooLong { chars: usize },
}

const FALLBACK_STEM: &str = "Glintshot";
const FORBIDDEN: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
const SAMPLE_NOW: LocalDateTime = LocalDateTime {
    year: 2026,
    month: 1,
    day: 1,
    hour: 0,
    minute: 0,
    second: 0,
};

fn strip_forbidden(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !FORBIDDEN.contains(c))
        .collect()
}

fn truncate_chars(s: &mut String, max: usize) {
    if let Some((index, _)) = s.char_indices().nth(max) {
        s.truncate(index);
    }
}

fn trim_trailing_dots_spaces(s: &mut String) {
    let len = s.trim_end_matches(['.', ' ']).len();
    s.truncate(len);
}

fn clean(stem: &str, limit: usize) -> String {
    let mut s: String = strip_forbidden(stem).nfc().collect();
    truncate_chars(&mut s, limit);
    trim_trailing_dots_spaces(&mut s);
    s
}

pub fn validate_pattern(pattern: &str) -> Result<(), FilenameError> {
    if pattern.is_empty() {
        return Err(FilenameError::EmptyPattern);
    }
    let chars = pattern.chars().count();
    if chars > MAX_FILENAME_CHARS {
        return Err(FilenameError::TooLong { chars });
    }
    let sample = FilenameContext {
        now: SAMPLE_NOW,
        counter: 1,
        app: None,
    };
    if clean(&render_pattern(pattern, &sample), MAX_FILENAME_CHARS).is_empty() {
        return Err(FilenameError::NoValidCharacters);
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum PatternPart<'a> {
    Text(&'a str),
    Date,
    Time,
    Counter,
    App,
}

const TOKENS: [(&str, PatternPart<'static>); 4] = [
    ("{date}", PatternPart::Date),
    ("{time}", PatternPart::Time),
    ("{n}", PatternPart::Counter),
    ("{app}", PatternPart::App),
];

fn pattern_parts(pattern: &str) -> Vec<PatternPart<'_>> {
    let mut parts = Vec::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        let (text, tail) = rest.split_at(open);
        let token = TOKENS
            .iter()
            .find_map(|(token, part)| Some((*part, tail.strip_prefix(token)?)));
        let (part, after) = token.unwrap_or((PatternPart::Text("{"), &tail[1..]));
        parts.extend([PatternPart::Text(text), part]);
        rest = after;
    }
    parts.push(PatternPart::Text(rest));
    parts
}

pub fn render_pattern(pattern: &str, ctx: &FilenameContext<'_>) -> String {
    let now = ctx.now;
    let mut out = String::with_capacity(pattern.len() + 16);
    for part in pattern_parts(pattern) {
        match part {
            PatternPart::Text(text) => out.push_str(text),
            PatternPart::Date => {
                out.push_str(&format!("{:04}-{:02}-{:02}", now.year, now.month, now.day));
            }
            PatternPart::Time => {
                out.push_str(&format!(
                    "{:02}.{:02}.{:02}",
                    now.hour, now.minute, now.second
                ));
            }
            PatternPart::Counter => out.push_str(&ctx.counter.to_string()),
            PatternPart::App => out.push_str(&strip_forbidden(ctx.app.unwrap_or_default())),
        }
    }
    out
}

pub fn sanitize_stem(stem: &str, reserve_chars: usize) -> String {
    let limit = MAX_FILENAME_CHARS
        .saturating_sub(reserve_chars)
        .max(FALLBACK_STEM.len());
    let mut s = clean(stem, limit);
    if s.is_empty() {
        return FALLBACK_STEM.to_owned();
    }
    if is_reserved(&s) {
        let base_end = s.find('.').unwrap_or(s.len());
        s.insert(base_end, '_');
        truncate_chars(&mut s, limit);
        trim_trailing_dots_spaces(&mut s);
    }
    s
}

pub fn suffix_reserve(max_suffix: u32, ext: &str) -> usize {
    format!(" ({max_suffix}).{ext}").chars().count()
}

pub fn file_name(stem: &str, suffix: u32, ext: &str) -> String {
    let suffix_part = if suffix >= 2 {
        format!(" ({suffix})")
    } else {
        String::new()
    };
    let ext_part = if ext.is_empty() {
        String::new()
    } else {
        format!(".{ext}")
    };
    let budget =
        MAX_FILENAME_CHARS.saturating_sub(suffix_part.chars().count() + ext_part.chars().count());
    let mut base = stem.to_owned();
    truncate_chars(&mut base, budget);
    trim_trailing_dots_spaces(&mut base);
    if base.is_empty() {
        base.push_str(FALLBACK_STEM);
    }
    format!("{base}{suffix_part}{ext_part}")
}

pub fn is_reserved(stem: &str) -> bool {
    let base = stem
        .split_once('.')
        .map_or(stem, |(base, _)| base)
        .trim_end_matches(' ');
    match base.to_ascii_uppercase().as_bytes() {
        b"CON" | b"PRN" | b"AUX" | b"NUL" => true,
        [b'C', b'O', b'M', digit] | [b'L', b'P', b'T', digit] => (b'1'..=b'9').contains(digit),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{Clock, MockClock};
    use proptest::prelude::*;
    use unicode_normalization::is_nfc;

    const FORBIDDEN: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

    fn local(year: i32, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> LocalDateTime {
        LocalDateTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }

    fn ctx(counter: u64, app: Option<&str>) -> FilenameContext<'_> {
        FilenameContext {
            now: local(2026, 12, 10, 18, 30, 0),
            counter,
            app,
        }
    }

    #[test]
    fn each_forbidden_char() {
        let controls = [
            '\0', '\t', '\n', '\r', '\u{1b}', '\u{7f}', '\u{85}', '\u{9f}',
        ];
        for c in FORBIDDEN.into_iter().chain(controls) {
            assert_eq!(sanitize_stem(&format!("a{c}b"), 0), "ab", "{c:?}");
        }
    }

    #[test]
    fn reserved_names_case_insensitive_with_ext() {
        for name in [
            "CON",
            "con",
            "Prn",
            "aux",
            "NUL",
            "COM1",
            "com9",
            "LPT1",
            "lpt9",
            "Con.txt",
            "nul.tar.gz",
            "LPT5.png",
            "CON .png",
            "nul  .tar.gz",
        ] {
            assert!(is_reserved(name), "{name}");
        }
        for name in [
            "", "CONSOLE", "COM0", "LPT10", "xCON", "AUX_", "com", ".con",
        ] {
            assert!(!is_reserved(name), "{name}");
        }
        assert_eq!(sanitize_stem("con", 0), "con_");
        assert_eq!(sanitize_stem("Aux.report", 0), "Aux_.report");
        assert_eq!(sanitize_stem("COM7...", 0), "COM7_");
        assert_eq!(sanitize_stem("CON .png", 0), "CON _.png");
    }

    #[test]
    fn len_201_to_200() {
        assert_eq!(sanitize_stem(&"a".repeat(201), 0), "a".repeat(200));
        assert_eq!(sanitize_stem(&"\u{e9}".repeat(201), 0).chars().count(), 200);
        assert_eq!(sanitize_stem(&"a".repeat(201), 12).chars().count(), 188);
        let dot_at_cut = format!("{}. b", "a".repeat(199));
        assert_eq!(sanitize_stem(&dot_at_cut, 0), "a".repeat(199));
    }

    #[test]
    fn trailing_dots_spaces_trimmed_and_empty_falls_back() {
        assert_eq!(sanitize_stem("shot. . ", 0), "shot");
        assert_eq!(sanitize_stem(" .shot", 0), " .shot");
        assert_eq!(sanitize_stem("", 0), "Glintshot");
        assert_eq!(sanitize_stem("/:*. ", 0), "Glintshot");
    }

    #[test]
    fn nfc_e_acute() {
        assert_eq!(sanitize_stem("Cafe\u{301}", 0), "Caf\u{e9}");
        assert_eq!(sanitize_stem("e\u{7}\u{301}", 0), "\u{e9}");
    }

    #[test]
    fn date_time_fixed_clock() {
        let clock = MockClock::new(0, 0, local(2026, 3, 7, 9, 5, 3));
        let context = FilenameContext {
            now: clock.local_now().unwrap(),
            counter: 1,
            app: None,
        };
        assert_eq!(
            render_pattern("Glintshot {date} {time}", &context),
            "Glintshot 2026-03-07 09.05.03"
        );
    }

    #[test]
    fn counter_increments() {
        let rendered: Vec<String> = [1, 2, 10]
            .into_iter()
            .map(|n| render_pattern("Shot {n}", &ctx(n, None)))
            .collect();
        assert_eq!(rendered, ["Shot 1", "Shot 2", "Shot 10"]);
        assert_eq!(
            render_pattern("{n}{n} {foo} {", &ctx(7, None)),
            "77 {foo} {"
        );
    }

    #[test]
    fn app_token_sanitized() {
        assert_eq!(
            render_pattern("{app} shot", &ctx(1, Some("A/B:C"))),
            "ABC shot"
        );
        assert_eq!(render_pattern("{app} shot", &ctx(1, None)), " shot");
    }

    #[test]
    fn file_name_suffix_and_length() {
        assert_eq!(file_name("x", 1, "png"), "x.png");
        assert_eq!(file_name("x", 2, "png"), "x (2).png");
        assert_eq!(file_name("x", 9_999, "webp"), "x (9999).webp");
        let long = "b".repeat(200);
        let name = file_name(&long, 3, "png");
        assert_eq!(name.chars().count(), MAX_FILENAME_CHARS);
        assert!(name.ends_with("b (3).png"), "{name}");
        let dotted = format!("{}.{}", "c".repeat(195), "d".repeat(4));
        assert_eq!(
            file_name(&dotted, 1, "png"),
            format!("{}.png", "c".repeat(195))
        );
    }

    #[test]
    fn validate_pattern_rules() {
        assert_eq!(validate_pattern(""), Err(FilenameError::EmptyPattern));
        assert_eq!(
            validate_pattern(&"a".repeat(201)),
            Err(FilenameError::TooLong { chars: 201 })
        );
        assert_eq!(validate_pattern(&"a".repeat(200)), Ok(()));
        for pattern in ["///", "...", " . ", "{app}"] {
            assert_eq!(
                validate_pattern(pattern),
                Err(FilenameError::NoValidCharacters),
                "{pattern}"
            );
        }
        assert_eq!(validate_pattern("Glintshot {date} {time}"), Ok(()));
        assert_eq!(validate_pattern("{n}"), Ok(()));
    }

    fn reserved_like() -> impl Strategy<Value = String> {
        "(con|CON|Aux|nul|com[1-9]|LPT[1-9]) {0,2}(\\.[a-z]{0,3})?[ .]{0,3}"
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1_000))]
        #[test]
        fn prop_sanitize_invariants(
            input in prop_oneof![any::<String>(), reserved_like(), "[a-z\u{300}-\u{36f} ./:]{0,250}"],
            reserve in 0usize..=12,
        ) {
            let out = sanitize_stem(&input, reserve);
            prop_assert!(!out.is_empty());
            prop_assert!(out.chars().count() <= MAX_FILENAME_CHARS - reserve, "{out:?}");
            prop_assert!(!out.chars().any(|c| FORBIDDEN.contains(&c) || c.is_control()), "{out:?}");
            prop_assert!(!is_reserved(&out), "{out:?}");
            prop_assert!(is_nfc(&out), "{out:?}");
            prop_assert!(!out.ends_with(['.', ' ']), "{out:?}");
        }
    }
}
