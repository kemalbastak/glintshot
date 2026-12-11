use glintshot_core::redact::Redacted;

#[derive(Debug)]
struct Holder {
    id: u32,
    secret: Redacted<String>,
}

#[test]
fn redacted_debug_display() {
    let sentinel = "SENTINEL-7f3a";
    let value = Redacted::new(sentinel.to_owned());

    assert_eq!(format!("{value:?}"), "[redacted]");
    assert_eq!(format!("{value:#?}"), "[redacted]");
    assert_eq!(format!("{value}"), "[redacted]");

    let holder = Holder {
        id: 7,
        secret: value,
    };
    let nested = format!("{holder:?} {holder:#?}");
    assert!(!nested.contains(sentinel), "{nested}");
    assert!(nested.contains(&format!("id: {}", holder.id)), "{nested}");

    assert_eq!(holder.secret.expose(), sentinel);
    assert_eq!(holder.secret.into_inner(), sentinel);
}
