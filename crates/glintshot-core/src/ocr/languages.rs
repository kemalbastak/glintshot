use crate::i18n::Locale;

pub const OCR_MAX_LANGUAGES: usize = 5;

pub fn request_languages(app: Locale, system: &[String], supported: &[String]) -> Vec<String> {
    let mut requested: Vec<String> = Vec::new();
    for tag in std::iter::once(app.tag()).chain(system.iter().map(String::as_str)) {
        if requested.len() == OCR_MAX_LANGUAGES {
            break;
        }
        if let Some(language) = supported_match(tag, supported)
            && !requested.contains(language)
        {
            requested.push(language.clone());
        }
    }
    requested
}

fn supported_match<'a>(tag: &str, supported: &'a [String]) -> Option<&'a String> {
    let wanted = normalized(tag);
    let primary = primary_subtag(&wanted);
    if primary.is_empty() {
        return None;
    }
    supported
        .iter()
        .find(|language| normalized(language) == wanted)
        .or_else(|| {
            supported
                .iter()
                .find(|language| primary_subtag(&normalized(language)) == primary)
        })
}

fn normalized(tag: &str) -> String {
    tag.trim().replace('_', "-").to_ascii_lowercase()
}

fn primary_subtag(normalized: &str) -> &str {
    normalized.split('-').next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VISION: [&str; 8] = [
        "en-US", "fr-FR", "it-IT", "de-DE", "es-ES", "pt-BR", "ru-RU", "tr-TR",
    ];

    fn tags(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|tag| (*tag).to_owned()).collect()
    }

    #[test]
    fn language_table() {
        use Locale::{En, Tr};
        type Case<'a> = (&'a str, Locale, &'a [&'a str], &'a [&'a str], &'a [&'a str]);
        let cases: [Case<'_>; 19] = [
            (
                "app language first",
                Tr,
                &["en-US", "de-DE"],
                &["en-US", "de-DE", "tr"],
                &["tr", "en-US", "de-DE"],
            ),
            (
                "app language by its primary subtag",
                Tr,
                &["en-US", "de-DE"],
                &VISION,
                &["tr-TR", "en-US", "de-DE"],
            ),
            ("empty system list", Tr, &[], &VISION, &["tr-TR"]),
            (
                "same language twice",
                En,
                &["en-US", "en-US"],
                &VISION,
                &["en-US"],
            ),
            (
                "region variants collapse",
                En,
                &["en-TR", "en-GB", "tr-TR", "tr-CY"],
                &VISION,
                &["en-US", "tr-TR"],
            ),
            (
                "a supported region keeps its own place",
                En,
                &["en-GB"],
                &["en-US", "en-GB"],
                &["en-US", "en-GB"],
            ),
            (
                "the first match in the order of the engine",
                En,
                &["pt"],
                &["en-GB", "en-US", "pt-PT", "pt-BR"],
                &["en-GB", "pt-PT"],
            ),
            (
                "the whole tag wins over an earlier region",
                Tr,
                &["pt-BR"],
                &["pt-PT", "pt-BR", "tr-TR"],
                &["tr-TR", "pt-BR"],
            ),
            (
                "letter case",
                Tr,
                &["DE-de"],
                &["de-DE", "TR-tr"],
                &["TR-tr", "de-DE"],
            ),
            (
                "underscore tag",
                Tr,
                &["de_DE"],
                &VISION,
                &["tr-TR", "de-DE"],
            ),
            (
                "underscore tag with several regions",
                Tr,
                &["en_GB"],
                &["en-US", "en-GB", "tr-TR"],
                &["tr-TR", "en-GB"],
            ),
            (
                "unsupported languages are skipped",
                Tr,
                &["xx-XX", "sv-SE", "fr-CA"],
                &VISION,
                &["tr-TR", "fr-FR"],
            ),
            (
                "unsupported app language",
                Tr,
                &["de-DE"],
                &["en-US", "de-DE"],
                &["de-DE"],
            ),
            (
                "more than five are cut",
                Tr,
                &["en-US", "de-DE", "fr-FR", "it-IT", "es-ES", "pt-BR"],
                &VISION,
                &["tr-TR", "en-US", "de-DE", "fr-FR", "it-IT"],
            ),
            (
                "duplicates do not use up the five",
                Tr,
                &[
                    "tr-TR", "tr", "en-US", "en-GB", "de-DE", "xx", "fr-FR", "it-IT",
                ],
                &VISION,
                &["tr-TR", "en-US", "de-DE", "fr-FR", "it-IT"],
            ),
            ("nothing supported", Tr, &["en-US"], &[], &[]),
            ("no match", En, &["tr-TR"], &["ja-JP"], &[]),
            (
                "empty tags",
                En,
                &["", "-", " "],
                &["", "-x", "en-US"],
                &["en-US"],
            ),
            (
                "a primary subtag is not a prefix",
                En,
                &["e", "fil-PH"],
                &["eng-XX", "fi-FI"],
                &[],
            ),
        ];
        for (case, app, system, supported, expected) in cases {
            assert_eq!(
                request_languages(app, &tags(system), &tags(supported)),
                expected,
                "{case}"
            );
        }
    }
}
