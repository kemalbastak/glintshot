use glintshot_app::i18n::{RUST_KEYS, catalog, translator};
use glintshot_core::app_state::RecentEntry;
use glintshot_core::i18n::Locale;
use glintshot_core::settings::{Platform, Settings};
use glintshot_core::shots::ShotId;
use glintshot_core::system::PermissionState;
use glintshot_core::tray_model::{MenuEntry, MenuItemId, TrayState, build_menu};

const NOW: u64 = 1_800_000_000_000;
const RUST_PREFIXES: [&str; 6] = ["tray.", "time.", "window.", "dialog.", "pin.", "menu."];

fn full_state() -> TrayState {
    let recent = |id: u64, age_ms: u64| RecentEntry {
        id: ShotId(id),
        created_unix_ms: NOW - age_ms,
        width: 10,
        height: 10,
        scale: 1.0,
        saved: None,
    };
    TrayState {
        version: "0.1.0".to_owned(),
        platform: Platform::MacOs,
        update_ready: true,
        hotkey_failed: true,
        screen_recording: PermissionState::NotGranted,
        recents: vec![
            recent(3, 5_000),
            recent(2, 3_600_000),
            recent(1, 172_800_000),
        ],
    }
}

#[allow(clippy::unwrap_used)]
fn labels(locale: Locale) -> Vec<(MenuItemId, String)> {
    let t = translator(locale).unwrap();
    let shortcuts = Settings::defaults(Platform::MacOs, std::path::Path::new("/p")).shortcuts;
    build_menu(&full_state(), &t, &shortcuts, NOW)
        .into_iter()
        .filter_map(|entry| match entry {
            MenuEntry::Item { id, label, .. } => Some((id, label)),
            MenuEntry::Separator => None,
        })
        .collect()
}

#[test]
#[allow(clippy::unwrap_used)]
fn the_clipboard_row_can_be_pressed_in_both_languages() {
    let shortcuts = Settings::defaults(Platform::MacOs, std::path::Path::new("/p")).shortcuts;
    for (locale, expected) in [
        (Locale::En, "Clipboard history"),
        (Locale::Tr, "Pano geçmişi"),
    ] {
        let menu = build_menu(&full_state(), &translator(locale).unwrap(), &shortcuts, NOW);
        let row = menu.iter().find_map(|entry| match entry {
            MenuEntry::Item {
                id: MenuItemId::ClipboardHistory,
                label,
                enabled,
                ..
            } => Some((label.as_str(), *enabled)),
            _ => None,
        });
        assert_eq!(row, Some((expected, true)));
    }
}

#[test]
fn the_windows_tray_has_windows_shortcuts_and_no_mac_glyphs() {
    let state = TrayState {
        platform: Platform::Windows,
        update_ready: false,
        hotkey_failed: false,
        screen_recording: PermissionState::Granted,
        recents: Vec::new(),
        ..full_state()
    };
    let shortcuts = Settings::defaults(Platform::Windows, std::path::Path::new("C:\\p")).shortcuts;
    for (locale, expected) in [
        (
            Locale::En,
            [
                "Glintshot 0.1.0 -",
                "Capture area Ctrl+Shift+D",
                "Capture window -",
                "Capture full screen -",
                "Recapture last area -",
                "Capture text -",
                "Clipboard history Ctrl+Shift+V",
            ],
        ),
        (
            Locale::Tr,
            [
                "Glintshot 0.1.0 -",
                "Alan yakala Ctrl+Shift+D",
                "Pencere yakala -",
                "Tam ekran yakala -",
                "Son alanı tekrar yakala -",
                "Metni yakala -",
                "Pano geçmişi Ctrl+Shift+V",
            ],
        ),
    ] {
        let menu = build_menu(&state, &translator(locale).unwrap(), &shortcuts, NOW);
        let rows: Vec<String> = menu
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item {
                    label, accelerator, ..
                } => Some(format!("{label} {}", accelerator.as_deref().unwrap_or("-"))),
                MenuEntry::Separator => None,
            })
            .collect();
        assert_eq!(rows[..expected.len()], expected, "{locale:?}");
        for row in &rows {
            assert!(!row.contains(['⌘', '⌥', '⇧', '⌃']), "{row}");
            assert!(!row.contains("Alt+"), "{row}");
        }
    }
}

#[test]
fn every_rust_key_exists_in_both_catalogs() {
    for locale in [Locale::En, Locale::Tr] {
        let catalog = catalog(locale).unwrap();
        for key in RUST_KEYS {
            assert!(catalog.get(key).is_some(), "{locale:?} lacks {key}");
        }
    }
}

#[test]
fn rust_keys_list_every_tray_time_window_dialog_and_pin_key() {
    let en = catalog(Locale::En).unwrap();
    let mut missing: Vec<&str> = en
        .keys()
        .filter(|key| RUST_PREFIXES.iter().any(|p| key.starts_with(p)))
        .filter(|key| !RUST_KEYS.contains(key))
        .collect();
    missing.sort_unstable();
    assert_eq!(missing, Vec::<&str>::new());
}

#[test]
fn tray_labels_resolve_in_en_and_tr() {
    let en = labels(Locale::En);
    let tr = labels(Locale::Tr);
    assert_eq!(en.len(), 17);
    assert_eq!(
        en.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        tr.iter().map(|(id, _)| *id).collect::<Vec<_>>()
    );
    for (_, label) in en.iter().chain(&tr) {
        assert!(!label.is_empty());
        assert!(!label.contains('{'), "placeholder in {label:?}");
        assert!(
            !RUST_PREFIXES.iter().any(|p| label.contains(p)),
            "raw key in {label:?}"
        );
    }
    let find = |rows: &[(MenuItemId, String)], id: MenuItemId| {
        rows.iter()
            .find(|(row, _)| *row == id)
            .map(|(_, label)| label.clone())
            .unwrap()
    };
    assert_eq!(find(&en, MenuItemId::UpdateReady), "Update ready");
    assert_eq!(find(&tr, MenuItemId::UpdateReady), "Güncelleme hazır");
    assert_eq!(find(&en, MenuItemId::CaptureArea), "Capture area");
    assert_eq!(find(&tr, MenuItemId::CaptureArea), "Alan yakala");
    assert_eq!(
        find(&tr, MenuItemId::RecaptureLast),
        "Son alanı tekrar yakala"
    );
    assert_eq!(find(&tr, MenuItemId::RecentHeader), "Son çekimler");
}
