use proptest::prelude::*;

use super::*;
use crate::history::{fold, match_query};

const ENTROPY_OK: &str = "aA1bB2cC3dD4eE5fF6gGaA1bB2cC3dD4";
const ENTROPY_LOW: &str = "aA1bB2cC3dD4eE5fF6gaA1bB2cC3dD4e";

fn key(parts: &[&str]) -> String {
    parts.concat()
}

fn kind_of(text: &str) -> Option<SensitiveKind> {
    detect(text).map(|finding| finding.kind)
}

fn pem(label: &str) -> String {
    key(&[
        "-----BEG",
        "IN ",
        label,
        "-----\nMIIBOgIBAAJBAKj3\n4GkxFhD9\n-----E",
        "ND ",
        label,
        "-----",
    ])
}

fn jwt_parts() -> [String; 2] {
    [
        key(&[
            "eyJhbGci",
            "OiJIUzI1NiIsInR5cCI6IkpXVCJ9",
            ".eyJzdWIi",
            "OiIxIn0",
            ".c2lnbmF0dXJl",
        ]),
        key(&["eyJhbGci", "OiJSUzI1NiJ9", ".e30", ".c2ln-_8"]),
    ]
}

#[test]
fn detect_positive() {
    use SensitiveKind::*;
    let [jwt, short_jwt] = jwt_parts();
    for (kind, value) in [
        (Card, "4222222222222".to_owned()),
        (Card, "4111111111111111".to_owned()),
        (Card, "4111 1111 1111 1111".to_owned()),
        (Card, "5500-0000-0000-0004".to_owned()),
        (Card, "3782 822463 10005".to_owned()),
        (Card, "37828 22463 10005".to_owned()),
        (Card, "6222021234567890128".to_owned()),
        (Card, "4111\u{a0}1111\u{a0}1111\u{a0}1111".to_owned()),
        (Card, "4111\u{2009}1111\u{2009}1111\u{2009}1111".to_owned()),
        (Card, "4111\u{2011}1111\u{2011}1111\u{2011}1111".to_owned()),
        (Card, "4111\u{2013}1111\u{2013}1111\u{2013}1111".to_owned()),
        (Card, "4111\u{2212}1111\u{2212}1111\u{2212}1111".to_owned()),
        (Card, "4111\u{200b}1111\u{200b}1111\u{200b}1111".to_owned()),
        (Card, "4111\u{200b} 1111 \u{2060}1111 1111".to_owned()),
        (Card, "4111111111111111\u{200b}123".to_owned()),
        (
            Card,
            "４１１１\u{3000}１１１１\u{3000}１１１１\u{3000}１１１１".to_owned(),
        ),
        (Card, "4111 1111 1111 1111 12/29 123".to_owned()),
        (Card, "3782 8224 6310 005 12/29".to_owned()),
        (Card, "4111111111111111 123".to_owned()),
        (Card, "+4111111111111111".to_owned()),
        (Card, "+4111 1111 1111 1111".to_owned()),
        (Iban, "TR33 0006 1005 1978 6457 8413 26".to_owned()),
        (Iban, "DE89370400440532013000".to_owned()),
        (Iban, "gb29 nwbk 6016 1331 9268 19".to_owned()),
        (Iban, "NO3986011117949".to_owned()),
        (
            Iban,
            "TR33\u{2009}0006\u{2009}1005\u{2009}1978\u{2009}6457\u{2009}8413\u{2009}26".to_owned(),
        ),
        (
            Iban,
            "ＤＥ８９３７０４００４４０５３２０１３０００".to_owned(),
        ),
        (ApiKey, key(&["AK", "IA", "IOSFODNN7EXAMPLE"])),
        (ApiKey, key(&["gh", "p_", "a1B2c3D4"])),
        (ApiKey, key(&["gh", "o_", "a1B2c3D4"])),
        (ApiKey, key(&["github", "_pat_", "11A_b2"])),
        (ApiKey, key(&["xo", "xa-", "2-12"])),
        (ApiKey, key(&["xo", "xb-", "12-ab"])),
        (ApiKey, key(&["xo", "xp-", "12-ab"])),
        (ApiKey, key(&["xo", "xr-", "12-ab"])),
        (ApiKey, key(&["sk", "_live_", "4eC39H"])),
        (ApiKey, key(&["rk", "_live_", "4eC39H"])),
        (ApiKey, key(&["sk", "-ant-", "api03-x_Y"])),
        (ApiKey, key(&["sk", "-", "abcdefghij0123456789"])),
        (ApiKey, key(&["sk", "-proj-", "a_b-cdefghij01234"])),
        (
            ApiKey,
            key(&["AI", "za", "abcdefghijklmnopqrstuvwxyz012345-_6"]),
        ),
        (Jwt, jwt),
        (Jwt, short_jwt),
        (PrivateKey, pem("PRIVATE KEY")),
        (PrivateKey, pem("RSA PRIVATE KEY")),
        (Secret, ENTROPY_OK.to_owned()),
        (Secret, format!("TOKEN={ENTROPY_OK}/+==")),
    ] {
        for text in [
            value.clone(),
            format!("şifre: {value}, not et."),
            format!("\r\n{value}\n\n"),
        ] {
            assert_eq!(kind_of(&text), Some(kind), "{text:?}");
        }
    }
}

#[test]
fn detect_negative() {
    let aiza_34 = key(&["AI", "za", &"a1".repeat(17)]);
    let akia_15 = key(&["AK", "IA", "IOSFODNN7EXAMPL"]);
    let sk_19 = key(&["sk", "-", "abcdefghij012345678"]);
    let public_pem = pem("PUBLIC KEY");
    for text in [
        "",
        "+90 532 123 45 67",
        "0532 123 45 67",
        "+1 (415) 555-2671",
        "+86 138 1234 5678",
        "0090 532 123 45 69",
        "+378282246310005",
        "+\u{200e}378282246310005",
        "\u{ff0b}378282246310005",
        "+90 532 123 45 67 1224",
        "order 1234567890",
        "ORD-20261214-0042",
        "411111111117",
        "4111111111111112",
        "4111 1111 1111 1112",
        "41111111111111111230",
        "99994111111111111111",
        "DE88370400440532013000",
        "TR33 0006 1005 1978 6457 8413 2",
        "TR330006100519786457841327",
        "DE893704004405320130001",
        "XDE89370400440532013000",
        "ZZ89370400440532013000",
        "sk-navbar",
        "task-abcdefghij0123456789",
        "sk_live_",
        &sk_19,
        &akia_15,
        &aiza_34,
        "a.b.c",
        "www.example.com",
        "eyJhbGciOi.e30.c2ln",
        "MTIz.e30.c2ln",
        "e30.e30",
        &public_pem,
        "da39a3ee5e6b4b0d3255bfef95601890afd80709",
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        "123e4567-e89b-12d3-a456-426614174000",
        "https://example.com/aB3dE6gH9jK2mN5pQ8sT1vW4yZ7/list?page=2&ref=Q1w2E3r4T5y6U7i8O9p0AsDfGhJkLzXc#top",
        "muvaffakiyetsizlestiricilestiriveremeyebileceklerimizdenmissinizcesine",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz",
    ] {
        assert_eq!(kind_of(text), None, "{text:?}");
    }
}

#[test]
fn detect_order() {
    let api_key = key(&["AK", "IA", "IOSFODNN7EXAMPLE"]);
    let [jwt, _] = jwt_parts();
    let pem = pem("PRIVATE KEY");
    let in_reverse = format!(
        "{ENTROPY_OK} {pem} {jwt} {api_key} DE89370400440532013000 and 4111 1111 1111 1111"
    );
    let mut text = in_reverse.as_str();
    for (kind, value) in [
        (SensitiveKind::Card, " and 4111 1111 1111 1111"),
        (SensitiveKind::Iban, " DE89370400440532013000"),
        (SensitiveKind::ApiKey, api_key.as_str()),
        (SensitiveKind::Jwt, jwt.as_str()),
        (SensitiveKind::PrivateKey, pem.as_str()),
        (SensitiveKind::Secret, ENTROPY_OK),
    ] {
        assert_eq!(kind_of(text), Some(kind));
        text = text.trim_end().strip_suffix(value).unwrap();
    }
}

#[test]
fn a_card_like_number_inside_an_iban_is_an_iban() {
    for text in ["NO3986011117949", "TR39 0006 1005 1978 6058 4132 60"] {
        assert_eq!(kind_of(text), Some(SensitiveKind::Iban), "{text}");
    }
    assert_eq!(
        kind_of("NO3986011117949 4111111111111111"),
        Some(SensitiveKind::Card)
    );
}

#[test]
fn tail_length() {
    let [jwt, _] = jwt_parts();
    for (text, tail) in [
        ("card 5500-0000-0000-0004.".to_owned(), "0004"),
        ("3782 822463 1000 5".to_owned(), "0005"),
        ("５５０００００００００００００４".to_owned(), "0004"),
        ("TR33 0006 1005 1978 6457 8413 26".to_owned(), "1326"),
        (key(&["gh", "p_", "a1B2c3D"]), "3D"),
        (key(&["gh", "p_", "a1B2c3D4"]), "c3D4"),
        (jwt, "dXJl"),
        (pem("PRIVATE KEY"), "FhD9"),
        (pem("PRIVATE KEY").replace('\n', "\r\n"), "FhD9"),
    ] {
        assert_eq!(detect(&text).unwrap().tail, tail, "{text:?}");
    }
}

#[test]
fn detect_debug() {
    let finding = detect("4111 1111 1111 1111").unwrap();
    assert_eq!(
        format!("{finding:?}"),
        "Finding { kind: Card, tail_len: 4 }"
    );
}

#[test]
fn entropy_edges() {
    let secret = Some(SensitiveKind::Secret);
    for (text, kind) in [
        (ENTROPY_OK[..31].to_owned(), None),
        (ENTROPY_OK.to_owned(), secret),
        (ENTROPY_LOW.to_owned(), None),
        (format!("https://example.com/{ENTROPY_OK}"), None),
        (format!("https://example.com/?a=1&t={ENTROPY_OK}"), None),
        (format!("https://example.com {ENTROPY_OK}"), secret),
        (
            format!(r#"{{"url":"https://example.com","key":"{ENTROPY_OK}"}}"#),
            secret,
        ),
        (format!("https://example.com,{ENTROPY_OK}"), secret),
    ] {
        assert_eq!(kind_of(&text), kind, "{text}");
    }
}

proptest! {
    #[test]
    fn proptest_never_panics(
        text in prop_oneof![
            "\\PC{0,2500}",
            "[ \\-+0-9A-Za-z_./:=\"\u{a0}\u{202f}\u{2011}\u{200b}\u{ff11}\u{130}\u{307}\\x00\n]{0,5000}",
            "((TR|DE|sk-|eyJ|-----BEGIN |PRIVATE KEY-----|://|[0-9]{4}|[ .-]|ş|\")){0,600}",
        ],
    ) {
        detect(&text);
        fold(&text);
        if let Some(query) = match_query(&text) {
            prop_assert_eq!(query.matches('"').count() % 2, 0);
            prop_assert!(query.starts_with('"') && query.ends_with("\"*"));
            prop_assert!(!query.contains('\0'));
        }
    }
}
