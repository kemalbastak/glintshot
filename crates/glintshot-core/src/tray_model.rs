use crate::app_state::RecentEntry;
use crate::capture::controller::CaptureMode;
use crate::i18n::Translator;
use crate::recents::MAX_RECENTS;
use crate::settings::{Platform, ShortcutPair, Shortcuts, named_enum};
use crate::shortcut::{self, menu_accelerator};
use crate::shots::ShotId;
use crate::system::PermissionState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuItemId {
    Header,
    UpdateReady,
    WarnShortcuts,
    WarnPermission,
    CaptureArea,
    CaptureFull,
    RecaptureLast,
    CaptureText,
    ClipboardHistory,
    PasteNextQueued,
    RecentHeader,
    Recent(ShotId),
    ShowAll,
    Settings,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry {
    Item {
        id: MenuItemId,
        label: String,
        enabled: bool,
        accelerator: Option<String>,
    },
    Separator,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayState {
    pub version: String,
    pub platform: Platform,
    pub update_ready: bool,
    pub hotkey_failed: bool,
    pub screen_recording: PermissionState,
    pub recents: Vec<RecentEntry>,
    pub queued: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Shortcuts,
    Editor,
    Clipboard,
    About,
}

named_enum!(SettingsTab {
    General => "general",
    Shortcuts => "shortcuts",
    Editor => "editor",
    Clipboard => "clipboard",
    About => "about",
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Trigger(CaptureMode),
    OpenSettings { tab: SettingsTab },
    OpenOnboarding,
    OpenRecent(ShotId),
    OpenShelf,
    PasteNext,
    Exit,
    None,
}

const SETTINGS_ACCELERATOR: &str = "CmdOrCtrl+,";
const QUIT_ACCELERATOR: &str = "CmdOrCtrl+Q";
const RECENT_PREFIX: &str = "recent-";
const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

fn item(id: MenuItemId, label: String, enabled: bool, accelerator: Option<String>) -> MenuEntry {
    MenuEntry::Item {
        id,
        label,
        enabled,
        accelerator,
    }
}

pub fn build_menu(
    state: &TrayState,
    t: &Translator,
    shortcuts: &Shortcuts,
    now_unix_ms: u64,
) -> Vec<MenuEntry> {
    let accel = |pair: &ShortcutPair| {
        pair.for_platform(state.platform)
            .and_then(|raw| shortcut::parse(raw).ok())
            .map(|a| menu_accelerator(&a, state.platform))
    };
    let mut menu = vec![item(
        MenuItemId::Header,
        t.t_with("tray.header", &[("version", &state.version)]),
        false,
        None,
    )];
    if state.update_ready {
        menu.push(item(
            MenuItemId::UpdateReady,
            t.t("tray.updateReady"),
            true,
            None,
        ));
    }
    if state.hotkey_failed {
        menu.push(item(
            MenuItemId::WarnShortcuts,
            t.t("tray.warn.shortcuts"),
            true,
            None,
        ));
    }
    if state.screen_recording == PermissionState::NotGranted {
        menu.push(item(
            MenuItemId::WarnPermission,
            t.t("tray.warn.permission"),
            true,
            None,
        ));
    }
    let shortcut_rows = [
        (
            MenuItemId::CaptureArea,
            "tray.captureArea",
            &shortcuts.capture_area,
        ),
        (
            MenuItemId::CaptureFull,
            "tray.captureFull",
            &shortcuts.capture_full,
        ),
        (
            MenuItemId::RecaptureLast,
            "tray.recaptureLast",
            &shortcuts.recapture_last,
        ),
        (
            MenuItemId::CaptureText,
            "tray.captureText",
            &shortcuts.capture_text,
        ),
        (
            MenuItemId::ClipboardHistory,
            "tray.clipboardHistory",
            &shortcuts.clipboard_history,
        ),
    ];
    for (id, key, pair) in shortcut_rows {
        menu.push(item(id, t.t(key), true, accel(pair)));
    }
    if state.queued > 0 {
        menu.push(item(
            MenuItemId::PasteNextQueued,
            t.t_with("tray.pasteNextQueued", &[("n", &state.queued.to_string())]),
            true,
            accel(&shortcuts.paste_next_queued),
        ));
    }
    menu.push(MenuEntry::Separator);
    if !state.recents.is_empty() {
        menu.push(item(
            MenuItemId::RecentHeader,
            t.t("tray.recentCaptures"),
            false,
            None,
        ));
        for entry in state.recents.iter().take(MAX_RECENTS) {
            let time = relative_time(t, entry.created_unix_ms, now_unix_ms);
            menu.push(item(
                MenuItemId::Recent(entry.id),
                t.t_with("tray.recentItem", &[("time", &time)]),
                true,
                None,
            ));
        }
        menu.push(item(MenuItemId::ShowAll, t.t("tray.showAll"), false, None));
        menu.push(MenuEntry::Separator);
    }
    menu.push(item(
        MenuItemId::Settings,
        t.t("tray.settings"),
        true,
        Some(SETTINGS_ACCELERATOR.to_owned()),
    ));
    menu.push(item(
        MenuItemId::Quit,
        t.t("tray.quit"),
        true,
        Some(QUIT_ACCELERATOR.to_owned()),
    ));
    menu
}

pub fn menu_action(id: &MenuItemId) -> MenuAction {
    match id {
        MenuItemId::CaptureArea => MenuAction::Trigger(CaptureMode::Area),
        MenuItemId::CaptureFull => MenuAction::Trigger(CaptureMode::Full),
        MenuItemId::RecaptureLast => MenuAction::Trigger(CaptureMode::Recapture),
        MenuItemId::CaptureText => MenuAction::Trigger(CaptureMode::Text),
        MenuItemId::UpdateReady => MenuAction::OpenSettings {
            tab: SettingsTab::About,
        },
        MenuItemId::WarnShortcuts => MenuAction::OpenSettings {
            tab: SettingsTab::Shortcuts,
        },
        MenuItemId::Settings => MenuAction::OpenSettings {
            tab: SettingsTab::General,
        },
        MenuItemId::WarnPermission => MenuAction::OpenOnboarding,
        MenuItemId::Recent(shot) => MenuAction::OpenRecent(*shot),
        MenuItemId::ClipboardHistory => MenuAction::OpenShelf,
        MenuItemId::Quit => MenuAction::Exit,
        MenuItemId::PasteNextQueued => MenuAction::PasteNext,
        MenuItemId::Header | MenuItemId::RecentHeader | MenuItemId::ShowAll => MenuAction::None,
    }
}

pub fn relative_time(t: &Translator, created_unix_ms: u64, now_unix_ms: u64) -> String {
    let elapsed = now_unix_ms.saturating_sub(created_unix_ms);
    if elapsed < MINUTE_MS {
        t.t("time.justNow")
    } else if elapsed < HOUR_MS {
        t.tn("time.minutesAgo", elapsed / MINUTE_MS)
    } else if elapsed < DAY_MS {
        t.tn("time.hoursAgo", elapsed / HOUR_MS)
    } else {
        t.tn("time.daysAgo", elapsed / DAY_MS)
    }
}

pub fn menu_id_string(id: &MenuItemId) -> String {
    let fixed = match id {
        MenuItemId::Recent(shot) => return format!("{RECENT_PREFIX}{}", shot.0),
        MenuItemId::Header => "header",
        MenuItemId::UpdateReady => "update-ready",
        MenuItemId::WarnShortcuts => "warn-shortcuts",
        MenuItemId::WarnPermission => "warn-permission",
        MenuItemId::CaptureArea => "capture-area",
        MenuItemId::CaptureFull => "capture-full",
        MenuItemId::RecaptureLast => "recapture-last",
        MenuItemId::CaptureText => "capture-text",
        MenuItemId::ClipboardHistory => "clipboard-history",
        MenuItemId::PasteNextQueued => "paste-next-queued",
        MenuItemId::RecentHeader => "recent-header",
        MenuItemId::ShowAll => "show-all",
        MenuItemId::Settings => "settings",
        MenuItemId::Quit => "quit",
    };
    fixed.to_owned()
}

pub fn parse_menu_id(s: &str) -> Option<MenuItemId> {
    let id = match s {
        "header" => MenuItemId::Header,
        "update-ready" => MenuItemId::UpdateReady,
        "warn-shortcuts" => MenuItemId::WarnShortcuts,
        "warn-permission" => MenuItemId::WarnPermission,
        "capture-area" => MenuItemId::CaptureArea,
        "capture-full" => MenuItemId::CaptureFull,
        "recapture-last" => MenuItemId::RecaptureLast,
        "capture-text" => MenuItemId::CaptureText,
        "clipboard-history" => MenuItemId::ClipboardHistory,
        "paste-next-queued" => MenuItemId::PasteNextQueued,
        "recent-header" => MenuItemId::RecentHeader,
        "show-all" => MenuItemId::ShowAll,
        "settings" => MenuItemId::Settings,
        "quit" => MenuItemId::Quit,
        other => {
            let digits = other.strip_prefix(RECENT_PREFIX)?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            MenuItemId::Recent(ShotId(digits.parse().ok()?))
        }
    };
    Some(id)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::i18n::{Catalog, Locale, resolve};
    use crate::settings::{LanguagePref, Settings};

    const EN: &str = include_str!("../../../src/locales/en.json");
    const TR: &str = include_str!("../../../src/locales/tr.json");
    const NOW: u64 = 1_800_000_000_000;
    const MINUTE: u64 = 60_000;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    const RUST_KEY_PREFIXES: [&str; 3] = ["tray.", "time.", "window."];

    fn translator(language: &LanguagePref) -> Translator {
        let en = Catalog::from_json(EN).unwrap();
        let locale = resolve(language, Some("en-US"));
        let active = match locale {
            Locale::En => en.clone(),
            Locale::Tr => Catalog::from_json(TR).unwrap(),
        };
        Translator::new(en, active, locale)
    }

    fn en() -> Translator {
        translator(&LanguagePref::Tag("en".to_owned()))
    }

    fn shortcuts() -> Shortcuts {
        Settings::defaults(Platform::MacOs, Path::new("/p")).shortcuts
    }

    fn recent(id: u64, created: u64) -> RecentEntry {
        RecentEntry {
            id: ShotId(id),
            created_unix_ms: created,
            width: 10,
            height: 10,
            scale: 1.0,
            saved: None,
        }
    }

    fn state(platform: Platform) -> TrayState {
        TrayState {
            version: "0.1.0".to_owned(),
            platform,
            update_ready: false,
            hotkey_failed: false,
            screen_recording: PermissionState::Granted,
            recents: vec![recent(2, NOW - 10_000), recent(1, NOW - 5 * MINUTE)],
            queued: 0,
        }
    }

    fn item(id: MenuItemId, label: &str, enabled: bool, accel: Option<&str>) -> MenuEntry {
        MenuEntry::Item {
            id,
            label: label.to_owned(),
            enabled,
            accelerator: accel.map(str::to_owned),
        }
    }

    fn ids(menu: &[MenuEntry]) -> Vec<Option<MenuItemId>> {
        menu.iter()
            .map(|e| match e {
                MenuEntry::Item { id, .. } => Some(*id),
                MenuEntry::Separator => None,
            })
            .collect()
    }

    fn labels(menu: &[MenuEntry]) -> Vec<String> {
        menu.iter()
            .filter_map(|e| match e {
                MenuEntry::Item { label, .. } => Some(label.clone()),
                MenuEntry::Separator => None,
            })
            .collect()
    }

    #[test]
    fn order_ids_enabled_accelerators() {
        use MenuItemId::*;
        let menu = build_menu(&state(Platform::MacOs), &en(), &shortcuts(), NOW);
        assert_eq!(
            menu,
            vec![
                item(Header, "Glintshot 0.1.0", false, None),
                item(CaptureArea, "Capture area", true, Some("CmdOrCtrl+Shift+D")),
                item(
                    CaptureFull,
                    "Capture full screen",
                    true,
                    Some("Alt+Shift+3")
                ),
                item(RecaptureLast, "Recapture last area", true, None),
                item(CaptureText, "Capture text", true, None),
                item(
                    ClipboardHistory,
                    "Clipboard history",
                    true,
                    Some("CmdOrCtrl+Shift+V")
                ),
                MenuEntry::Separator,
                item(RecentHeader, "Recent captures", false, None),
                item(Recent(ShotId(2)), "Screenshot · just now", true, None),
                item(Recent(ShotId(1)), "Screenshot · 5 min ago", true, None),
                item(ShowAll, "Show all", false, None),
                MenuEntry::Separator,
                item(Settings, "Settings…", true, Some("CmdOrCtrl+,")),
                item(Quit, "Quit Glintshot", true, Some("CmdOrCtrl+Q")),
            ]
        );
    }

    #[test]
    fn windows_accelerators_use_win_shortcuts() {
        let menu = build_menu(&state(Platform::Windows), &en(), &shortcuts(), NOW);
        let accel = |want: MenuItemId| {
            menu.iter().find_map(|e| match e {
                MenuEntry::Item {
                    id, accelerator, ..
                } if *id == want => Some(accelerator.clone()),
                _ => None,
            })
        };
        assert_eq!(
            accel(MenuItemId::CaptureArea),
            Some(Some("Ctrl+Shift+D".to_owned()))
        );
        for id in [
            MenuItemId::CaptureFull,
            MenuItemId::RecaptureLast,
            MenuItemId::CaptureText,
        ] {
            assert_eq!(accel(id), Some(None), "{id:?}");
        }
        assert_eq!(
            accel(MenuItemId::ClipboardHistory),
            Some(Some("Ctrl+Shift+V".to_owned()))
        );
    }

    #[test]
    fn every_capture_row_and_the_shelf_row_are_enabled_on_both_platforms() {
        use MenuItemId::*;
        for platform in [Platform::MacOs, Platform::Windows] {
            let menu = build_menu(&state(platform), &en(), &shortcuts(), NOW);
            let rows: Vec<(MenuItemId, bool)> = menu
                .iter()
                .filter_map(|e| match e {
                    MenuEntry::Item { id, enabled, .. } => Some((*id, *enabled)),
                    MenuEntry::Separator => None,
                })
                .filter(|(id, _)| !matches!(id, Header | RecentHeader | Recent(_)))
                .collect();
            assert_eq!(
                rows,
                [
                    (CaptureArea, true),
                    (CaptureFull, true),
                    (RecaptureLast, true),
                    (CaptureText, true),
                    (ClipboardHistory, true),
                    (ShowAll, false),
                    (Settings, true),
                    (Quit, true),
                ]
            );
        }
    }

    #[test]
    fn warning_rows_states() {
        let warn_rows = |hotkey_failed, screen_recording| {
            let s = TrayState {
                hotkey_failed,
                screen_recording,
                ..state(Platform::MacOs)
            };
            let menu = build_menu(&s, &en(), &shortcuts(), NOW);
            assert_eq!(ids(&menu)[0], Some(MenuItemId::Header));
            menu.into_iter()
                .skip(1)
                .take_while(|e| {
                    !matches!(
                        e,
                        MenuEntry::Item {
                            id: MenuItemId::CaptureArea,
                            ..
                        }
                    )
                })
                .collect::<Vec<_>>()
        };
        let shortcuts_row = item(
            MenuItemId::WarnShortcuts,
            "Some shortcuts couldn't be registered",
            true,
            None,
        );
        let permission_row = item(
            MenuItemId::WarnPermission,
            "Screen Recording permission needed",
            true,
            None,
        );
        assert_eq!(
            warn_rows(true, PermissionState::Granted),
            std::slice::from_ref(&shortcuts_row)
        );
        assert_eq!(
            warn_rows(false, PermissionState::NotGranted),
            std::slice::from_ref(&permission_row)
        );
        assert_eq!(
            warn_rows(true, PermissionState::NotGranted),
            [shortcuts_row, permission_row]
        );
        assert_eq!(warn_rows(false, PermissionState::Granted), []);
    }

    #[test]
    fn a_waiting_update_has_a_row_directly_under_the_header() {
        let menu = |update_ready| {
            let s = TrayState {
                update_ready,
                hotkey_failed: true,
                ..state(Platform::MacOs)
            };
            build_menu(&s, &en(), &shortcuts(), NOW)
        };
        let (without, with) = (menu(false), menu(true));
        assert_eq!(with[0], without[0]);
        assert_eq!(
            with[1],
            item(MenuItemId::UpdateReady, "Update ready", true, None)
        );
        assert_eq!(with[2..], without[1..]);
    }

    #[test]
    fn labels_resolve_en_tr() {
        let everything = TrayState {
            update_ready: true,
            hotkey_failed: true,
            screen_recording: PermissionState::NotGranted,
            recents: vec![
                recent(3, NOW - 2 * DAY),
                recent(2, NOW - 3 * HOUR),
                recent(1, NOW - 5 * MINUTE),
            ],
            queued: 3,
            ..state(Platform::MacOs)
        };
        for language in ["en", "tr"] {
            let t = translator(&LanguagePref::Tag(language.to_owned()));
            let all = labels(&build_menu(&everything, &t, &shortcuts(), NOW));
            assert_eq!(all.len(), 17, "{language}");
            for label in all {
                assert!(!label.is_empty());
                assert!(
                    !RUST_KEY_PREFIXES.iter().any(|k| label.contains(k)),
                    "{language}: raw key in {label:?}"
                );
                assert!(!label.contains('{'), "{language}: placeholder in {label:?}");
            }
        }
    }

    #[test]
    fn language_switch_tr_labels_same_order() {
        let s = TrayState {
            hotkey_failed: true,
            ..state(Platform::MacOs)
        };
        let en_menu = build_menu(&s, &en(), &shortcuts(), NOW);
        let tr = translator(&LanguagePref::Tag("tr".to_owned()));
        assert_eq!(tr.locale(), Locale::Tr);
        let tr_menu = build_menu(&s, &tr, &shortcuts(), NOW);

        assert_eq!(ids(&tr_menu), ids(&en_menu));
        assert_eq!(
            labels(&tr_menu),
            [
                "Glintshot 0.1.0",
                "Bazı kısayollar kaydedilemedi",
                "Alan yakala",
                "Tam ekran yakala",
                "Son alanı tekrar yakala",
                "Metni yakala",
                "Pano geçmişi",
                "Son çekimler",
                "Ekran görüntüsü · az önce",
                "Ekran görüntüsü · 5 dk önce",
                "Tümünü göster",
                "Ayarlar…",
                "Glintshot'tan çık",
            ]
        );
    }

    #[test]
    fn empty_recents_hides_whole_section() {
        let s = TrayState {
            recents: Vec::new(),
            ..state(Platform::MacOs)
        };
        let menu = build_menu(&s, &en(), &shortcuts(), NOW);
        use MenuItemId::*;
        assert_eq!(
            ids(&menu),
            [
                Some(Header),
                Some(CaptureArea),
                Some(CaptureFull),
                Some(RecaptureLast),
                Some(CaptureText),
                Some(ClipboardHistory),
                None,
                Some(Settings),
                Some(Quit),
            ]
        );
    }

    #[test]
    fn a_queue_with_items_has_a_row_after_the_clipboard_history() {
        let menu = |queued, shortcuts: &Shortcuts, t: &Translator| {
            let s = TrayState {
                queued,
                ..state(Platform::MacOs)
            };
            build_menu(&s, t, shortcuts, NOW)
        };
        let mut assigned = shortcuts();
        assigned.paste_next_queued.mac = Some("Cmd+Alt+V".to_owned());
        let without = menu(0, &assigned, &en());
        assert!(!ids(&without).contains(&Some(MenuItemId::PasteNextQueued)));
        let after_history = 1 + ids(&without)
            .iter()
            .position(|id| *id == Some(MenuItemId::ClipboardHistory))
            .unwrap();

        let tr = translator(&LanguagePref::Tag("tr".to_owned()));
        let english = "Paste next from queue (3)";
        for (shortcuts, t, label, accelerator) in [
            (&assigned, &en(), english, Some("CmdOrCtrl+Alt+V")),
            (&shortcuts(), &en(), english, None),
            (&shortcuts(), &tr, "Kuyruktakini yapıştır (3)", None),
        ] {
            let mut with = menu(3, shortcuts, t);
            let row = with.remove(after_history);
            let expected = item(MenuItemId::PasteNextQueued, label, true, accelerator);
            assert_eq!(row, expected);
            assert_eq!(with, menu(0, shortcuts, t));
        }
    }

    #[test]
    fn recent_rows_capped_at_three() {
        let s = TrayState {
            recents: (1..=4).map(|id| recent(id, NOW)).collect(),
            ..state(Platform::MacOs)
        };
        let menu = build_menu(&s, &en(), &shortcuts(), NOW);
        let rows: Vec<_> = ids(&menu)
            .into_iter()
            .filter(|id| matches!(id, Some(MenuItemId::Recent(_))))
            .collect();
        assert_eq!(
            rows,
            [1, 2, 3].map(|id| Some(MenuItemId::Recent(ShotId(id))))
        );
    }

    #[test]
    fn menu_action_map() {
        use MenuItemId::*;
        let table = [
            (Header, MenuAction::None),
            (
                UpdateReady,
                MenuAction::OpenSettings {
                    tab: SettingsTab::About,
                },
            ),
            (
                WarnShortcuts,
                MenuAction::OpenSettings {
                    tab: SettingsTab::Shortcuts,
                },
            ),
            (WarnPermission, MenuAction::OpenOnboarding),
            (CaptureArea, MenuAction::Trigger(CaptureMode::Area)),
            (CaptureFull, MenuAction::Trigger(CaptureMode::Full)),
            (RecaptureLast, MenuAction::Trigger(CaptureMode::Recapture)),
            (CaptureText, MenuAction::Trigger(CaptureMode::Text)),
            (ClipboardHistory, MenuAction::OpenShelf),
            (PasteNextQueued, MenuAction::PasteNext),
            (RecentHeader, MenuAction::None),
            (Recent(ShotId(7)), MenuAction::OpenRecent(ShotId(7))),
            (ShowAll, MenuAction::None),
            (
                Settings,
                MenuAction::OpenSettings {
                    tab: SettingsTab::General,
                },
            ),
            (Quit, MenuAction::Exit),
        ];
        for (id, action) in table {
            assert_eq!(menu_action(&id), action, "{id:?}");
        }
    }

    #[test]
    fn a_changed_shortcut_changes_the_accelerator_of_its_row() {
        let mut s = shortcuts();
        s.capture_area.mac = Some("Ctrl+Alt+Up".to_owned());
        s.clipboard_history.mac = None;
        let menu = build_menu(&state(Platform::MacOs), &en(), &s, NOW);
        let accelerator = |wanted: MenuItemId| {
            menu.iter()
                .find_map(|entry| match entry {
                    MenuEntry::Item {
                        id, accelerator, ..
                    } if *id == wanted => Some(accelerator.clone()),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(
            accelerator(MenuItemId::CaptureArea).as_deref(),
            Some("Ctrl+Alt+Up")
        );
        assert_eq!(accelerator(MenuItemId::ClipboardHistory), None);
        assert_eq!(
            accelerator(MenuItemId::CaptureFull).as_deref(),
            Some("Alt+Shift+3")
        );
    }

    #[test]
    fn menu_ids_round_trip() {
        use MenuItemId::*;
        let table = [
            (Header, "header"),
            (UpdateReady, "update-ready"),
            (WarnShortcuts, "warn-shortcuts"),
            (WarnPermission, "warn-permission"),
            (CaptureArea, "capture-area"),
            (CaptureFull, "capture-full"),
            (RecaptureLast, "recapture-last"),
            (CaptureText, "capture-text"),
            (ClipboardHistory, "clipboard-history"),
            (PasteNextQueued, "paste-next-queued"),
            (RecentHeader, "recent-header"),
            (Recent(ShotId(42)), "recent-42"),
            (Recent(ShotId(u64::MAX)), "recent-18446744073709551615"),
            (ShowAll, "show-all"),
            (Settings, "settings"),
            (Quit, "quit"),
        ];
        for (id, text) in table {
            assert_eq!(menu_id_string(&id), text);
            assert_eq!(parse_menu_id(text), Some(id), "{text}");
        }
        for bad in [
            "",
            "nope",
            "capture-window",
            "recent-",
            "recent-x",
            "recent-+5",
            "recent--1",
            "Quit",
        ] {
            assert_eq!(parse_menu_id(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn relative_time_thresholds() {
        let t = en();
        let table = [
            (NOW, "just now"),
            (NOW + MINUTE, "just now"),
            (NOW - (MINUTE - 1), "just now"),
            (NOW - MINUTE, "1 min ago"),
            (NOW - (HOUR - 1), "59 min ago"),
            (NOW - HOUR, "1 hour ago"),
            (NOW - (DAY - 1), "23 hours ago"),
            (NOW - DAY, "1 day ago"),
            (NOW - 30 * DAY, "30 days ago"),
        ];
        for (created, text) in table {
            assert_eq!(relative_time(&t, created, NOW), text, "{created}");
        }
    }
}
