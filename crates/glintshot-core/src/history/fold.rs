use unicode_normalization::UnicodeNormalization;

pub fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for c in text.nfkc() {
        match c {
            'İ' | 'I' | 'ı' => folded.push('i'),
            _ => folded.extend(c.to_lowercase()),
        }
    }
    folded
}

pub fn match_query(text: &str) -> Option<String> {
    let words: Vec<String> = fold(text)
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| word.contains(char::is_alphanumeric))
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_turkish() {
        for (folded, spellings) in [
            (
                "istanbul",
                &[
                    "İstanbul",
                    "I\u{307}stanbul",
                    "istanbul",
                    "ISTANBUL",
                    "ıstanbul",
                ][..],
            ),
            ("isparta", &["ısparta", "Isparta", "ISPARTA", "İsparta"]),
            ("şişli çiğ", &["ŞİŞLİ ÇIĞ", "Şişli Çığ"]),
            ("caf\u{e9}", &["caf\u{e9}", "cafe\u{301}", "CAFE\u{301}"]),
            ("fi", &["\u{fb01}"]),
        ] {
            for spelling in spellings {
                assert_eq!(fold(spelling), folded, "{spelling}");
            }
        }
    }

    #[test]
    fn match_query_safe() {
        for (typed, query) in [
            ("alp", Some(r#""alp"*"#)),
            ("  a \n b ", Some(r#""a"* "b"*"#)),
            ("Isparta", Some(r#""isparta"*"#)),
            (r#"a"b"#, Some(r#""a""b"*"#)),
            ("a\u{ff02}b", Some(r#""a""b"*"#)),
            ("alp*", Some(r#""alp*"*"#)),
            ("(alp", Some(r#""(alp"*"#)),
            ("a NEAR b", Some(r#""a"* "near"* "b"*"#)),
            ("a AND", Some(r#""a"* "and"*"#)),
            ("col:x", Some(r#""col:x"*"#)),
            ("-x", Some(r#""-x"*"#)),
            ("a - b", Some(r#""a"* "b"*"#)),
            ("a\0b", Some(r#""a"* "b"*"#)),
            (r#" "*( - "#, None),
            ("", None),
        ] {
            assert_eq!(match_query(typed).as_deref(), query, "{typed:?}");
        }
    }
}
