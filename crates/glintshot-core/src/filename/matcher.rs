use unicode_normalization::UnicodeNormalization;

use super::{
    FALLBACK_STEM, MAX_FILENAME_CHARS, PatternPart, is_reserved, pattern_parts, strip_forbidden,
    suffix_reserve,
};

const MAX_TRIMMED_AT_CUT: usize = 8;

#[derive(Clone, Copy)]
enum Atom {
    One(char),
    Digit,
    Digits,
    Anything,
}

impl Atom {
    fn can_be_empty(self) -> bool {
        matches!(self, Self::Digits | Self::Anything)
    }

    fn can_be_trimmed(self) -> bool {
        self.can_be_empty() || matches!(self, Self::One('.' | ' '))
    }

    fn accepts(self, c: char) -> bool {
        match self {
            Self::One(wanted) => wanted == c,
            Self::Digit | Self::Digits => c.is_ascii_digit(),
            Self::Anything => true,
        }
    }
}

pub struct NameMatcher {
    atoms: Vec<Atom>,
    max_stem: usize,
    max_suffix: u32,
    ext: String,
}

impl NameMatcher {
    pub fn new(pattern: &str, max_suffix: u32, ext: &str) -> Self {
        let mut atoms = Vec::new();
        for part in pattern_parts(pattern) {
            match part {
                PatternPart::Text(text) => {
                    atoms.extend(strip_forbidden(text).nfd().map(Atom::One));
                }
                PatternPart::Date => push_digits(&mut atoms, &[4, 2, 2], '-'),
                PatternPart::Time => push_digits(&mut atoms, &[2, 2, 2], '.'),
                PatternPart::Counter => atoms.extend([Atom::Digit, Atom::Digits]),
                PatternPart::App => atoms.push(Atom::Anything),
            }
        }
        Self {
            atoms,
            max_stem: MAX_FILENAME_CHARS.saturating_sub(suffix_reserve(max_suffix, ext)),
            max_suffix,
            ext: format!(".{ext}"),
        }
    }

    pub fn matches(&self, name: &str) -> bool {
        let Some(base) = name.strip_suffix(&self.ext) else {
            return false;
        };
        strip_forbidden(base) == base
            && (self.is_stem(base) || self.without_suffix(base).is_some_and(|s| self.is_stem(s)))
    }

    fn without_suffix<'a>(&self, base: &'a str) -> Option<&'a str> {
        let (stem, digits) = base.strip_suffix(')')?.rsplit_once(" (")?;
        let suffix: u32 = digits.parse().ok()?;
        ((2..=self.max_suffix).contains(&suffix) && suffix.to_string() == digits).then_some(stem)
    }

    fn is_stem(&self, stem: &str) -> bool {
        stem == FALLBACK_STEM
            || self.is_rendered(stem)
            || reserved_name_of(stem).is_some_and(|name| self.is_rendered(&name))
    }

    fn is_rendered(&self, stem: &str) -> bool {
        let mut live = vec![false; self.atoms.len() + 1];
        live[0] = true;
        self.skip_empty(&mut live);
        for c in stem.nfd() {
            let mut next = vec![false; live.len()];
            for (at, atom) in self.atoms.iter().enumerate() {
                if live[at] && atom.accepts(c) {
                    next[if atom.can_be_empty() { at } else { at + 1 }] = true;
                }
            }
            self.skip_empty(&mut next);
            live = next;
        }
        let was_cut = stem.nfc().count() + MAX_TRIMMED_AT_CUT >= self.max_stem;
        (0..live.len()).any(|at| {
            live[at] && (was_cut || self.atoms[at..].iter().all(|atom| atom.can_be_trimmed()))
        })
    }

    fn skip_empty(&self, live: &mut [bool]) {
        for (at, atom) in self.atoms.iter().enumerate() {
            if live[at] && atom.can_be_empty() {
                live[at + 1] = true;
            }
        }
    }
}

fn push_digits(atoms: &mut Vec<Atom>, groups: &[usize], separator: char) {
    for (index, digits) in groups.iter().enumerate() {
        if index > 0 {
            atoms.push(Atom::One(separator));
        }
        atoms.extend(std::iter::repeat_n(Atom::Digit, *digits));
    }
}

fn reserved_name_of(stem: &str) -> Option<String> {
    let (base, rest) = stem.split_at(stem.find('.').unwrap_or(stem.len()));
    let name = format!("{}{rest}", base.strip_suffix('_')?);
    is_reserved(&name).then_some(name)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::clock::LocalDateTime;
    use crate::filename::{FilenameContext, file_name, validate_pattern};
    use crate::save::{MAX_COLLISION_SUFFIX, pattern_stem};

    const DEFAULT: &str = "Glintshot {date} {time}";

    fn is_own(pattern: &str, name: &str) -> bool {
        NameMatcher::new(pattern, MAX_COLLISION_SUFFIX, "png").matches(name)
    }

    #[test]
    fn a_name_of_the_default_pattern_is_told_apart_from_others() {
        for name in [
            "Glintshot 2026-12-11 09.30.00.png",
            "Glintshot 2026-12-11 09.30.00 (2).png",
            "Glintshot 2026-12-11 09.30.00 (9999).png",
            "Glintshot.png",
            "Glintshot (2).png",
        ] {
            assert!(is_own(DEFAULT, name), "{name}");
        }
        for name in [
            "holiday.png",
            "Glintshot 2026-12-11.png",
            "Glintshot 2026-12-11 09.30.00",
            "Glintshot 2026-12-11 09.30.00.jpg",
            "Glintshot 2026-12-11 09.30.00.png.png",
            "Glintshot 2026-12-11 09.30.00 (1).png",
            "Glintshot 2026-12-11 09.30.00 (02).png",
            "Glintshot 2026-12-11 09.30.00 (10000).png",
            "Glintshot 2026-12-11 09.30.00 copy.png",
            "My Glintshot 2026-12-11 09.30.00.png",
            "Glintshot 2026-12-1x 09.30.00.png",
            ".png",
            "",
        ] {
            assert!(!is_own(DEFAULT, name), "{name}");
        }
    }

    #[test]
    fn tokens_stand_for_what_they_can_render() {
        for (pattern, own, foreign) in [
            ("{app} {n}", "Find er 12.png", "Finder.png"),
            ("{app} {n}", " 1.png", " x.png"),
            ("Shot {app}", "Shot.png", "Shot\"a.png"),
            ("a/b {foo} {", "ab {foo} {.png", "a b {foo} {.png"),
            ("Caf\u{e9} {n}", "Cafe\u{301} 3.png", "Cafe 3.png"),
            ("com{n}", "com1_.png", "com1x.png"),
            ("con.{n}", "con_.7.png", "con_7.png"),
        ] {
            assert!(is_own(pattern, own), "{pattern} {own}");
            assert!(!is_own(pattern, foreign), "{pattern} {foreign}");
        }
    }

    #[test]
    fn a_long_name_is_recognised_although_it_was_cut() {
        let pattern = format!("{}{{date}}", "a".repeat(185));
        assert!(is_own(&pattern, &format!("{}2026.png", "a".repeat(185))));
        assert!(!is_own(&pattern, &format!("{}.png", "a".repeat(100))));
        assert!(!is_own(&pattern, &format!("{}2026.png", "b".repeat(185))));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1_000))]
        #[test]
        fn prop_every_name_that_is_written_is_recognised(
            pieces in proptest::collection::vec(prop_oneof![
                Just("{date}".to_owned()),
                Just("{time}".to_owned()),
                Just("{n}".to_owned()),
                Just("{app}".to_owned()),
                "[a-zA-Z0-9\u{e9}\u{f6} ._/{}()-]{1,12}",
                "(con|NUL|com1|LPT9)[. ]?",
            ], 1..14),
            app in proptest::option::of("[a-zA-Z0-9\u{e9}\u{f6}/:-]([a-zA-Z0-9\u{e9}\u{f6}/:. -]{0,40}[a-z])?"),
            (year, month, day) in (1970i32..=9999, 1u8..=12, 1u8..=31),
            (hour, minute, second) in (0u8..24, 0u8..60, 0u8..60),
            counter in any::<u64>(),
            suffix in 1..=MAX_COLLISION_SUFFIX,
        ) {
            let pattern = pieces.concat();
            prop_assume!(validate_pattern(&pattern).is_ok());
            let now = LocalDateTime { year, month, day, hour, minute, second };
            let ctx = FilenameContext { now, counter, app: app.as_deref() };
            let name = file_name(&pattern_stem(&pattern, &ctx, "png"), suffix, "png");
            prop_assert!(is_own(&pattern, &name), "{pattern:?} {name:?}");
        }
    }
}
