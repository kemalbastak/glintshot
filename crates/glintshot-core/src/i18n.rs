use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::settings::LanguagePref;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    En,
    Tr,
}

pub const SUPPORTED: [Locale; 2] = [Locale::En, Locale::Tr];

impl Locale {
    pub fn tag(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Tr => "tr",
        }
    }
}

fn supported(tag: &str) -> Option<Locale> {
    SUPPORTED.into_iter().find(|l| l.tag() == tag)
}

fn match_tag(tag: &str) -> Option<Locale> {
    let normalized = tag.trim().replace('_', "-").to_ascii_lowercase();
    supported(&normalized).or_else(|| normalized.split('-').next().and_then(supported))
}

pub fn resolve(pref: &LanguagePref, system: Option<&str>) -> Locale {
    let tag = match pref {
        LanguagePref::System => system,
        LanguagePref::Tag(tag) => Some(tag.as_str()),
    };
    tag.and_then(match_tag).unwrap_or(Locale::En)
}

pub fn native_name(l: Locale) -> &'static str {
    match l {
        Locale::En => "English",
        Locale::Tr => "Türkçe",
    }
}

pub fn plural_index(choices: usize, n: u64) -> usize {
    match (choices, n) {
        (2, 1) => 0,
        (2, _) => 1,
        (0 | 1, _) | (_, 0) => 0,
        (_, 1) => 1,
        _ => 2,
    }
}

fn interpolate(template: &str, params: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        match params.iter().find(|(k, _)| *k == name) {
            Some((_, value)) => out.push_str(value),
            None => out.push_str(&rest[start..start + end + 2]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn flatten(
    prefix: &str,
    map: serde_json::Map<String, serde_json::Value>,
    out: &mut HashMap<String, String>,
) -> Result<(), I18nError> {
    for (k, v) in map {
        let key = if prefix.is_empty() {
            k
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            serde_json::Value::String(s) => {
                out.insert(key, s);
            }
            serde_json::Value::Object(child) => flatten(&key, child, out)?,
            _ => return Err(I18nError::NonStringLeaf { key }),
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum I18nError {
    #[error("catalog is not a JSON object")]
    NotObject,
    #[error("catalog entry {key} is not a string")]
    NonStringLeaf { key: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    entries: HashMap<String, String>,
}

impl Catalog {
    pub fn from_json(json: &str) -> Result<Self, I18nError> {
        let serde_json::Value::Object(map) =
            serde_json::from_str(json).map_err(|_| I18nError::NotObject)?
        else {
            return Err(I18nError::NotObject);
        };
        let mut entries = HashMap::new();
        flatten("", map, &mut entries)?;
        Ok(Self { entries })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }
}

#[derive(Debug, Clone)]
pub struct Translator {
    en: Catalog,
    active: Catalog,
    locale: Locale,
}

impl Translator {
    pub fn new(en: Catalog, active: Catalog, locale: Locale) -> Self {
        Self { en, active, locale }
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    fn message<'a>(&'a self, key: &'a str) -> &'a str {
        self.active
            .get(key)
            .or_else(|| self.en.get(key))
            .unwrap_or(key)
    }

    pub fn t(&self, key: &str) -> String {
        self.message(key).to_owned()
    }

    pub fn t_with(&self, key: &str, params: &[(&str, &str)]) -> String {
        interpolate(self.message(key), params)
    }

    pub fn tn(&self, key: &str, n: u64) -> String {
        let forms: Vec<&str> = self.message(key).split('|').map(str::trim).collect();
        let form = forms
            .get(plural_index(forms.len(), n))
            .copied()
            .unwrap_or(key);
        let count = n.to_string();
        interpolate(form, &[("n", &count), ("count", &count)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = include_str!("../tests/fixtures/i18n/en_min.json");
    const TR: &str = include_str!("../tests/fixtures/i18n/tr_min.json");

    fn catalog(json: &str) -> Catalog {
        Catalog::from_json(json).unwrap()
    }

    #[test]
    fn resolve_table() {
        let system = LanguagePref::System;
        let table = [
            (Some("tr-TR"), Locale::Tr),
            (Some("tr"), Locale::Tr),
            (Some("en-GB"), Locale::En),
            (Some("de-DE"), Locale::En),
            (Some("zz"), Locale::En),
            (None, Locale::En),
            (Some("tr_TR"), Locale::Tr),
            (Some("TR-tr"), Locale::Tr),
            (Some(""), Locale::En),
        ];
        for (os, expected) in table {
            assert_eq!(resolve(&system, os), expected, "{os:?}");
        }
    }

    #[test]
    fn explicit_tag_overrides_system() {
        assert_eq!(
            resolve(&LanguagePref::Tag("tr".to_owned()), Some("en-US")),
            Locale::Tr
        );
        assert_eq!(
            resolve(&LanguagePref::Tag("en".to_owned()), Some("tr-TR")),
            Locale::En
        );
        assert_eq!(
            resolve(&LanguagePref::Tag("de".to_owned()), Some("tr-TR")),
            Locale::En
        );
    }

    #[test]
    fn native_names() {
        assert_eq!(native_name(Locale::En), "English");
        assert_eq!(native_name(Locale::Tr), "Türkçe");
        assert_eq!(SUPPORTED.map(Locale::tag), ["en", "tr"]);
    }

    fn vue_plural_default(choices: usize, n: u64) -> usize {
        if choices == 2 {
            return usize::from(n != 1);
        }
        if n == 0 { 0 } else { n.min(2) as usize }
    }

    #[test]
    fn plural_rule_matches_vue_i18n() {
        for choices in 2..=4 {
            for n in [0, 1, 2, 3, 10, u64::MAX] {
                assert_eq!(
                    plural_index(choices, n),
                    vue_plural_default(choices, n),
                    "choices {choices} n {n}"
                );
            }
        }
        for n in [0, 1, 2, 7] {
            assert_eq!(plural_index(1, n), 0);
            assert_eq!(plural_index(0, n), 0);
        }
        assert_eq!(plural_index(2, 1), 0);
        assert_eq!(plural_index(3, 0), 0);
        assert_eq!(plural_index(3, 1), 1);
        assert_eq!(plural_index(3, 5), 2);
    }

    #[test]
    fn catalog_flattens_nested_objects() {
        let c = catalog(r#"{"a":{"b":{"c":"deep"}},"top":"t","x.y":"dotted"}"#);
        assert_eq!(c.get("a.b.c"), Some("deep"));
        assert_eq!(c.get("top"), Some("t"));
        assert_eq!(c.get("x.y"), Some("dotted"));
        assert_eq!(c.get("a.b"), None);
        let mut keys: Vec<&str> = c.keys().collect();
        keys.sort_unstable();
        assert_eq!(keys, ["a.b.c", "top", "x.y"]);
    }

    #[test]
    fn catalog_rejects_bad_shapes() {
        assert_eq!(Catalog::from_json("[]"), Err(I18nError::NotObject));
        assert_eq!(Catalog::from_json("{"), Err(I18nError::NotObject));
        assert_eq!(
            Catalog::from_json(r#"{"a":{"b":1}}"#),
            Err(I18nError::NonStringLeaf {
                key: "a.b".to_owned()
            })
        );
    }

    #[test]
    fn fixture_catalogs_share_key_set() {
        let mut en: Vec<String> = catalog(EN).keys().map(str::to_owned).collect();
        let mut tr: Vec<String> = catalog(TR).keys().map(str::to_owned).collect();
        en.sort_unstable();
        tr.sort_unstable();
        assert_eq!(en, tr);
        assert_eq!(en.len(), 18);
    }

    #[test]
    fn translator_falls_back_active_then_en_then_key() {
        let t = Translator::new(
            catalog(r#"{"a":"en a","b":"en b"}"#),
            catalog(r#"{"a":"tr a"}"#),
            Locale::Tr,
        );
        assert_eq!(t.locale(), Locale::Tr);
        assert_eq!(t.t("a"), "tr a");
        assert_eq!(t.t("b"), "en b");
        assert_eq!(t.t("missing.key"), "missing.key");
    }

    #[test]
    fn t_with_interpolates_named_params() {
        let t = Translator::new(catalog(EN), catalog(EN), Locale::En);
        assert_eq!(
            t.t_with("tray.header", &[("version", "0.1.0")]),
            "Glintshot 0.1.0"
        );
        assert_eq!(t.t_with("tray.header", &[]), "Glintshot {version}");
        let odd = Translator::new(
            catalog(r#"{"k":"{a}{b} {a"}"#),
            Catalog::default(),
            Locale::En,
        );
        assert_eq!(odd.t_with("k", &[("a", "1"), ("b", "{a}")]), "1{a} {a");
    }

    #[test]
    fn tn_selects_plural_form_and_fills_count() {
        let en = Translator::new(catalog(EN), catalog(EN), Locale::En);
        assert_eq!(en.tn("time.hoursAgo", 1), "1 hour ago");
        assert_eq!(en.tn("time.hoursAgo", 5), "5 hours ago");
        assert_eq!(en.tn("time.daysAgo", 0), "0 days ago");
        let tr = Translator::new(catalog(EN), catalog(TR), Locale::Tr);
        assert_eq!(tr.tn("time.minutesAgo", 1), "1 dk önce");
        assert_eq!(tr.tn("time.minutesAgo", 12), "12 dk önce");
        let count = Translator::new(
            catalog(r#"{"k":"no items | {count} item | {count} items"}"#),
            Catalog::default(),
            Locale::En,
        );
        assert_eq!(count.tn("k", 0), "no items");
        assert_eq!(count.tn("k", 1), "1 item");
        assert_eq!(count.tn("k", 4), "4 items");
    }
}
