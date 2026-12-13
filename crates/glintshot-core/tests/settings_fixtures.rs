use std::path::{Path, PathBuf};

use glintshot_core::image_ops::ImageFormat;
use glintshot_core::settings::{
    ExcludedApp, LanguagePref, LoadReport, MosaicMode, Platform, Settings, SettingsError,
    SettingsWarning, WarningReason, decode, encode, migrate,
};
use proptest::prelude::*;
use serde_json::{Value, json};

const PICTURES: &str = "/Users/test/Pictures";
const DEFAULTS: &str = include_str!("fixtures/settings/defaults_v1.json");
const V0: &str = include_str!("fixtures/settings/v0.json");
const UNKNOWN: &str = include_str!("fixtures/settings/unknown_keys.json");
const INVALID: &str = include_str!("fixtures/settings/invalid_values.json");
const TRUNCATED: &str = include_str!("fixtures/settings/truncated.json");
const NEWER: &str = include_str!("fixtures/settings/newer_v2.json");

fn pictures() -> &'static Path {
    Path::new(PICTURES)
}

fn defaults() -> Settings {
    Settings::defaults(Platform::MacOs, pictures())
}

#[cfg(test)]
fn load(raw: &str) -> (Settings, LoadReport) {
    decode(raw, Platform::MacOs, pictures()).unwrap()
}

#[cfg(test)]
fn value(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

#[cfg(test)]
fn encoded(s: &Settings) -> Value {
    serde_json::from_slice(&encode(s).unwrap()).unwrap()
}

fn warning(path: &str, reason: WarningReason) -> SettingsWarning {
    SettingsWarning {
        path: path.to_owned(),
        reason,
    }
}

#[test]
fn defaults_equal_prd_9_2_fixture() {
    let (settings, report) = load(DEFAULTS);
    assert_eq!(settings, defaults());
    assert_eq!(report, LoadReport::default());
    assert_eq!(encoded(&settings), value(DEFAULTS));
}

#[test]
fn unknown_key_preserved() {
    let (settings, report) = load(UNKNOWN);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(settings.general.save.format, ImageFormat::Webp);
    assert_eq!(settings.clipboard.retention_days, None);
    assert!(settings.extras().get("").unwrap().contains_key("x_future"));
    assert_eq!(encoded(&settings), value(UNKNOWN));
}

#[test]
fn invalid_format_defaults_with_warning() {
    let (settings, report) = load(INVALID);
    assert_eq!(settings.general.save.format, ImageFormat::Png);
    let format_warnings: Vec<_> = report
        .warnings
        .iter()
        .filter(|w| w.path == "general.save.format")
        .collect();
    assert_eq!(
        format_warnings,
        [&warning(
            "general.save.format",
            WarningReason::UnknownVariant
        )]
    );
}

#[test]
fn invalid_values_fall_back_per_field() {
    use WarningReason::{DroppedEntry, OutOfRange, UnknownVariant, WrongType};

    let (settings, report) = load(INVALID);

    let mut expected = defaults();
    expected.general.after_capture.copy_to_clipboard = false;
    expected.shortcuts.tools.pen = 'Q';
    expected.editor.mosaic_mode = MosaicMode::Blur;
    expected.clipboard.excluded_apps = vec![ExcludedApp::new(
        "com.example.ok".to_owned(),
        "Ok".to_owned(),
    )];
    assert_eq!(settings, expected);

    let mut warnings = report.warnings;
    warnings.sort_by(|a, b| a.path.cmp(&b.path));
    let mut want = vec![
        warning("general.language", OutOfRange),
        warning("general.launchAtLogin", WrongType),
        warning("general.save.folder", OutOfRange),
        warning("general.save.format", UnknownVariant),
        warning("general.save.filenamePattern", OutOfRange),
        warning("shortcuts.captureWindow.mac", UnknownVariant),
        warning("shortcuts.captureWindow.win", WrongType),
        warning("shortcuts.tools.arrow", OutOfRange),
        warning("shortcuts.tools.rect", OutOfRange),
        warning("editor.defaultColor", OutOfRange),
        warning("editor.strokeWidth", UnknownVariant),
        warning("editor.fontSizePt", OutOfRange),
        warning("editor.mosaic.intensity", OutOfRange),
        warning("clipboard.retentionDays", OutOfRange),
        warning("clipboard.shelf", WrongType),
        warning("clipboard.types.image", WrongType),
        warning("clipboard.excludedApps[1]", DroppedEntry),
        warning("clipboard.excludedApps[2]", DroppedEntry),
        warning("clipboard.excludedApps[3]", DroppedEntry),
        warning("updates", WrongType),
    ];
    want.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(warnings, want);
}

#[test]
fn auto_check_is_on_unless_the_file_turns_it_off() {
    let updates = |stored: Value| {
        let file = json!({"version": 1, "updates": stored});
        let (settings, report) = load(&file.to_string());
        (encoded(&settings)["updates"].clone(), report.warnings)
    };
    assert_eq!(
        updates(json!({"autoDownload": false, "channel": "beta"})),
        (
            json!({"autoCheck": true, "autoDownload": false, "channel": "beta"}),
            vec![]
        )
    );
    assert_eq!(
        updates(json!({"autoCheck": "no"})),
        (
            json!({"autoCheck": true, "autoDownload": true}),
            vec![warning("updates.autoCheck", WarningReason::WrongType)]
        )
    );
}

#[test]
fn migrate_v0_to_v1() {
    let (migrated, from) = migrate(value(V0)).unwrap();
    assert_eq!(from, Some(0));
    assert_eq!(migrated["version"], json!(1));
    assert_eq!(migrated["general"]["save"]["format"], json!("png"));

    let (settings, report) = load(V0);
    assert_eq!(report.migrated_from, Some(0));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(settings.version, 1);
    assert_eq!(settings.general.save.format, ImageFormat::Png);
    assert_eq!(
        settings.general.language,
        LanguagePref::Tag("tr".to_owned())
    );
    assert!(!settings.general.launch_at_login);
    assert_eq!(
        settings.general.save.folder,
        PathBuf::from("/Users/test/Shots")
    );
    assert_eq!(settings.editor.font_size_pt, 24);
    assert_eq!(encoded(&settings)["version"], json!(1));
}

#[test]
fn migrate_leaves_current_version_alone() {
    let (same, from) = migrate(value(DEFAULTS)).unwrap();
    assert_eq!(from, None);
    assert_eq!(same, value(DEFAULTS));
    assert_eq!(migrate(json!([])), Err(SettingsError::Corrupt));
}

#[test]
fn newer_version_written_back_with_own_version() {
    let (settings, report) = load(NEWER);
    assert_eq!(report.migrated_from, None);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(settings.version, 2);
    assert_eq!(settings.general.save.format, ImageFormat::Jpg);

    let out = encoded(&settings);
    assert_eq!(out["version"], json!(2));
    assert_eq!(out["general"]["theme"], json!("dark"));
    assert_eq!(out["editor"]["snapToGrid"], json!(true));
    assert_eq!(out["x_v2"], json!({ "added": "in v2" }));
}

#[test]
fn truncated_json_is_corrupt() {
    assert_eq!(
        decode(TRUNCATED, Platform::MacOs, pictures()),
        Err(SettingsError::Corrupt)
    );
}

#[cfg(feature = "mock")]
#[test]
fn truncated_json_backup_reset_notify_once() {
    use std::sync::Arc;

    use glintshot_core::clock::{LocalDateTime, MockClock};
    use glintshot_core::fs_port::mock::MockFs;
    use glintshot_core::settings::SettingsStore;

    let fs = Arc::new(MockFs::new());
    let settings_path = PathBuf::from("/data/settings.json");
    fs.add_dir(Path::new("/data"));
    fs.add_file(&settings_path, TRUNCATED.as_bytes());
    let local = LocalDateTime {
        year: 2027,
        month: 1,
        day: 15,
        hour: 8,
        minute: 0,
        second: 0,
    };
    let clock = Arc::new(MockClock::new(0, 1_800_000_000_000, local));
    let open = || {
        SettingsStore::load(
            settings_path.clone(),
            fs.clone(),
            clock.clone(),
            Platform::MacOs,
            pictures(),
        )
        .unwrap()
    };

    let (store, first) = open();
    assert!(first.recovered_corrupt);
    assert!(!first.created_default);
    assert_eq!(store.get(), defaults());
    assert_eq!(
        fs.file(Path::new("/data/settings.json.corrupt-1800000000000")),
        Some(TRUNCATED.as_bytes().to_vec())
    );
    let rewritten = String::from_utf8(fs.file(&settings_path).unwrap()).unwrap();
    assert_eq!(load(&rewritten).0, defaults());

    clock.advance(1_000);
    let (again, second) = open();
    assert_eq!(second, LoadReport::default());
    assert_eq!(again.get(), defaults());
    assert_eq!(fs.files_in(Path::new("/data")).len(), 2);
}

const KEYS: &[&str] = &[
    "version",
    "general",
    "language",
    "launchAtLogin",
    "afterCapture",
    "copyToClipboard",
    "save",
    "folder",
    "format",
    "filenamePattern",
    "shortcuts",
    "captureArea",
    "mac",
    "win",
    "tools",
    "arrow",
    "editor",
    "defaultColor",
    "fontSizePt",
    "mosaic",
    "mode",
    "intensity",
    "clipboard",
    "retentionDays",
    "shelf",
    "position",
    "types",
    "excludedApps",
    "id",
    "name",
    "updates",
    "autoCheck",
    "autoDownload",
];

const WORDS: &[&str] = &[
    "system",
    "tr",
    "png",
    "PNG",
    "Cmd+Shift+D",
    "A",
    "#f2b544",
    "thin",
    "blur",
    "left",
    "/abs/path",
    "C:\\x",
    "",
];

fn key() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::sample::select(KEYS).prop_map(str::to_owned),
        "[a-z_]{1,6}",
    ]
}

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        (0u32..4000).prop_map(Value::from),
        (-4000i32..4000).prop_map(|n| Value::from(f64::from(n) / 4.0)),
        prop::sample::select(WORDS).prop_map(Value::from),
        "\\PC{0,8}".prop_map(Value::from),
    ]
}

fn json_value() -> impl Strategy<Value = Value> {
    leaf().prop_recursive(4, 96, 8, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::btree_map(key(), inner, 0..8)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

fn json_object() -> impl Strategy<Value = Value> {
    prop::collection::btree_map(key(), json_value(), 0..10)
        .prop_map(|m| Value::Object(m.into_iter().collect()))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn prop_arbitrary_json_never_panics(doc in json_object()) {
        let (settings, _) = decode(&doc.to_string(), Platform::MacOs, pictures()).unwrap();
        let bytes = encode(&settings).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        let (again, report) = decode(&text, Platform::MacOs, pictures()).unwrap();
        prop_assert_eq!(again, settings);
        prop_assert!(report.warnings.is_empty());
    }

    #[test]
    fn prop_arbitrary_text_never_panics(raw in "\\PC{0,64}") {
        let outcome = decode(&raw, Platform::Windows, Path::new("C:\\Pictures"));
        prop_assert!(outcome.is_ok() || outcome == Err(SettingsError::Corrupt));
    }
}
