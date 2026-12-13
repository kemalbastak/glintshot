#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Identifier<'a> {
    Numeric { digits: usize, text: &'a str },
    Text(&'a str),
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Precedence<'a> {
    numbers: [u64; 3],
    is_release: bool,
    pre_release: Vec<Identifier<'a>>,
}

fn identifier(text: &str) -> Identifier<'_> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        Identifier::Numeric {
            digits: text.len(),
            text,
        }
    } else {
        Identifier::Text(text)
    }
}

fn precedence(version: &str) -> Option<Precedence<'_>> {
    let without_build = version.split('+').next()?;
    let (core, pre_release) = match without_build.split_once('-') {
        Some((core, pre_release)) => (core, Some(pre_release)),
        None => (without_build, None),
    };
    let numbers: Vec<u64> = core
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    Some(Precedence {
        numbers: numbers.try_into().ok()?,
        is_release: pre_release.is_none(),
        pre_release: pre_release
            .map(|text| text.split('.').map(identifier).collect())
            .unwrap_or_default(),
    })
}

pub(super) fn is_higher(candidate: &str, current: &str) -> bool {
    match (precedence(candidate), precedence(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        (None, _) | (_, None) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_follow_the_semver_order() {
        let ascending = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.9",
            "1.0.10",
            "1.2.0",
            "2.0.0-x-y",
            "2.0.0",
        ];
        for pair in ascending.windows(2) {
            assert!(is_higher(pair[1], pair[0]), "{pair:?}");
            assert!(!is_higher(pair[0], pair[1]), "{pair:?}");
        }
    }

    #[test]
    fn a_version_that_is_equal_or_cannot_be_read_is_not_higher() {
        for (candidate, current) in [
            ("1.2.0", "1.2.0"),
            ("1.2.0+build.9", "1.2.0+build.1"),
            ("2.0", "1.0.0"),
            ("2.0.0.0", "1.0.0"),
            ("latest", "1.0.0"),
            ("", "1.0.0"),
            ("2.0.0", "unknown"),
        ] {
            assert!(!is_higher(candidate, current), "{candidate} > {current}");
        }
    }
}
