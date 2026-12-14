use crate::capture::controller::CaptureMode;
use crate::settings::{Platform, Shortcuts, named_enum};

#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod reserved;
pub mod rules;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Letter(char),
    Digit(u8),
    Function(u8),
    Comma,
    Space,
    Escape,
    Tab,
    Enter,
    Backspace,
    Delete,
    PrintScreen,
    Arrow(ArrowDir),
    Punct(char),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArrowDir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Accelerator {
    pub modifiers: Modifiers,
    pub key: KeyCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutId {
    CaptureArea,
    CaptureWindow,
    CaptureFull,
    RecaptureLast,
    CaptureText,
    ClipboardHistory,
    OpenRecent,
    PasteNextQueued,
}

named_enum!(ShortcutId {
    CaptureArea => "captureArea",
    CaptureWindow => "captureWindow",
    CaptureFull => "captureFull",
    RecaptureLast => "recaptureLast",
    CaptureText => "captureText",
    ClipboardHistory => "clipboardHistory",
    OpenRecent => "openRecent",
    PasteNextQueued => "pasteNextQueued",
});

pub const ALL_SHORTCUTS: [ShortcutId; 8] = [
    ShortcutId::CaptureArea,
    ShortcutId::CaptureWindow,
    ShortcutId::CaptureFull,
    ShortcutId::RecaptureLast,
    ShortcutId::CaptureText,
    ShortcutId::ClipboardHistory,
    ShortcutId::OpenRecent,
    ShortcutId::PasteNextQueued,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ShortcutError {
    #[error("shortcut is empty")]
    Empty,
    #[error("shortcut has an unknown token")]
    UnknownToken,
    #[error("shortcut has no key")]
    NoKey,
    #[error("shortcut has no modifier")]
    NoModifier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnavailableReason {
    RegistrationFailed,
    DuplicateInApp,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HotkeyError {
    #[error("shortcut {shortcut} is unavailable ({reason:?})")]
    Unavailable {
        shortcut: String,
        reason: UnavailableReason,
    },
    #[error("invalid shortcut: {0}")]
    Invalid(#[from] ShortcutError),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HotkeyReport {
    pub registered: Vec<ShortcutId>,
    pub failed: Vec<(ShortcutId, HotkeyError)>,
}

impl HotkeyReport {
    pub fn any_failed(&self) -> bool {
        !self.failed.is_empty()
    }
}

const MAX_FUNCTION_KEY: u8 = 24;

const PUNCTUATION: [(char, &str); 10] = [
    ('-', "Minus"),
    ('=', "Equal"),
    ('[', "BracketLeft"),
    (']', "BracketRight"),
    ('\\', "Backslash"),
    (';', "Semicolon"),
    ('\'', "Quote"),
    ('`', "Backquote"),
    ('.', "Period"),
    ('/', "Slash"),
];

fn key_code(token: &str) -> Option<KeyCode> {
    let mut chars = token.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return match c {
            'a'..='z' | 'A'..='Z' => Some(KeyCode::Letter(c.to_ascii_uppercase())),
            '0'..='9' => Some(KeyCode::Digit(c as u8 - b'0')),
            ',' => Some(KeyCode::Comma),
            _ => PUNCTUATION
                .iter()
                .any(|(known, _)| *known == c)
                .then_some(KeyCode::Punct(c)),
        };
    }
    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "comma" => Some(KeyCode::Comma),
        "space" => Some(KeyCode::Space),
        "esc" | "escape" => Some(KeyCode::Escape),
        "tab" => Some(KeyCode::Tab),
        "enter" | "return" => Some(KeyCode::Enter),
        "backspace" => Some(KeyCode::Backspace),
        "delete" | "del" => Some(KeyCode::Delete),
        "printscreen" => Some(KeyCode::PrintScreen),
        "up" | "arrowup" => Some(KeyCode::Arrow(ArrowDir::Up)),
        "down" | "arrowdown" => Some(KeyCode::Arrow(ArrowDir::Down)),
        "left" | "arrowleft" => Some(KeyCode::Arrow(ArrowDir::Left)),
        "right" | "arrowright" => Some(KeyCode::Arrow(ArrowDir::Right)),
        _ => lower
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .filter(|n| (1..=MAX_FUNCTION_KEY).contains(n))
            .map(KeyCode::Function),
    }
}

pub fn parse(s: &str) -> Result<Accelerator, ShortcutError> {
    let s = s.trim();
    if s.is_empty() {
        return Err(ShortcutError::Empty);
    }
    let mut modifiers = Modifiers::default();
    let mut key = None;
    for token in s.split('+').map(str::trim) {
        match token.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "super" | "meta" | "win" | "cmdorctrl" | "commandorcontrol" => {
                modifiers.cmd = true;
            }
            "ctrl" | "control" => modifiers.ctrl = true,
            "alt" | "option" | "opt" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            _ => match (key, key_code(token)) {
                (None, Some(code)) => key = Some(code),
                _ => return Err(ShortcutError::UnknownToken),
            },
        }
    }
    let key = key.ok_or(ShortcutError::NoKey)?;
    if modifiers == Modifiers::default() {
        return Err(ShortcutError::NoModifier);
    }
    Ok(Accelerator { modifiers, key })
}

fn key_text(key: KeyCode) -> String {
    match key {
        KeyCode::Letter(c) => c.to_string(),
        KeyCode::Digit(d) => d.to_string(),
        KeyCode::Function(n) => format!("F{n}"),
        KeyCode::Comma => ",".to_owned(),
        KeyCode::Space => "Space".to_owned(),
        KeyCode::Escape => "Esc".to_owned(),
        KeyCode::Tab => "Tab".to_owned(),
        KeyCode::Enter => "Enter".to_owned(),
        KeyCode::Backspace => "Backspace".to_owned(),
        KeyCode::Delete => "Delete".to_owned(),
        KeyCode::PrintScreen => "PrintScreen".to_owned(),
        KeyCode::Arrow(ArrowDir::Up) => "Up".to_owned(),
        KeyCode::Arrow(ArrowDir::Down) => "Down".to_owned(),
        KeyCode::Arrow(ArrowDir::Left) => "Left".to_owned(),
        KeyCode::Arrow(ArrowDir::Right) => "Right".to_owned(),
        KeyCode::Punct(c) => c.to_string(),
    }
}

fn plugin_key(key: KeyCode) -> String {
    match key {
        KeyCode::Letter(c) => format!("Key{c}"),
        KeyCode::Digit(d) => format!("Digit{d}"),
        KeyCode::Comma => "Comma".to_owned(),
        KeyCode::Escape => "Escape".to_owned(),
        KeyCode::Arrow(_) => format!("Arrow{}", key_text(key)),
        KeyCode::Punct(c) => PUNCTUATION
            .iter()
            .find(|(known, _)| *known == c)
            .map_or_else(|| c.to_string(), |(_, name)| (*name).to_owned()),
        KeyCode::Function(_)
        | KeyCode::Space
        | KeyCode::Tab
        | KeyCode::Enter
        | KeyCode::Backspace
        | KeyCode::Delete
        | KeyCode::PrintScreen => key_text(key),
    }
}

fn key_label(key: KeyCode) -> String {
    match key {
        KeyCode::Arrow(ArrowDir::Up) => "↑".to_owned(),
        KeyCode::Arrow(ArrowDir::Down) => "↓".to_owned(),
        KeyCode::Arrow(ArrowDir::Left) => "←".to_owned(),
        KeyCode::Arrow(ArrowDir::Right) => "→".to_owned(),
        _ => key_text(key),
    }
}

fn joined(parts: [(bool, &str); 4], key: String, sep: &str) -> String {
    let mut out: Vec<String> = parts
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| (*name).to_owned())
        .collect();
    out.push(key);
    out.join(sep)
}

pub fn plugin_string(a: &Accelerator) -> String {
    let m = a.modifiers;
    joined(
        [
            (m.cmd, "super"),
            (m.ctrl, "ctrl"),
            (m.alt, "alt"),
            (m.shift, "shift"),
        ],
        plugin_key(a.key),
        "+",
    )
}

pub fn menu_accelerator(a: &Accelerator, platform: Platform) -> String {
    let cmd = match platform {
        Platform::MacOs => "CmdOrCtrl",
        Platform::Windows => "Super",
    };
    written_out(a, cmd)
}

pub fn storage_text(a: &Accelerator) -> String {
    written_out(a, "Cmd")
}

fn written_out(a: &Accelerator, cmd: &str) -> String {
    let m = a.modifiers;
    joined(
        [
            (m.cmd, cmd),
            (m.ctrl, "Ctrl"),
            (m.alt, "Alt"),
            (m.shift, "Shift"),
        ],
        key_text(a.key),
        "+",
    )
}

pub fn display_label(a: &Accelerator, platform: Platform) -> String {
    let m = a.modifiers;
    match platform {
        Platform::MacOs => joined(
            [(m.ctrl, "⌃"), (m.alt, "⌥"), (m.cmd, "⌘"), (m.shift, "⇧")],
            key_label(a.key),
            "",
        ),
        Platform::Windows => joined(
            [
                (m.ctrl, "Ctrl"),
                (m.cmd, "Win"),
                (m.alt, "Alt"),
                (m.shift, "Shift"),
            ],
            key_label(a.key),
            "+",
        ),
    }
}

pub trait ShortcutRegistrar: Send + Sync {
    fn register(&self, id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError>;
    fn unregister(&self, id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError>;
    fn unregister_all(&self) -> Result<(), HotkeyError>;
}

pub const REGISTERED_SHORTCUTS: [ShortcutId; 6] = [
    ShortcutId::CaptureArea,
    ShortcutId::CaptureWindow,
    ShortcutId::CaptureFull,
    ShortcutId::RecaptureLast,
    ShortcutId::CaptureText,
    ShortcutId::ClipboardHistory,
];

pub fn is_registered_now(id: ShortcutId) -> bool {
    REGISTERED_SHORTCUTS.contains(&id)
}

pub fn capture_mode(id: ShortcutId) -> Option<CaptureMode> {
    match id {
        ShortcutId::CaptureArea => Some(CaptureMode::Area),
        ShortcutId::CaptureWindow => Some(CaptureMode::Window),
        ShortcutId::CaptureFull => Some(CaptureMode::Full),
        ShortcutId::RecaptureLast => Some(CaptureMode::Recapture),
        ShortcutId::CaptureText => Some(CaptureMode::Text),
        ShortcutId::ClipboardHistory | ShortcutId::OpenRecent | ShortcutId::PasteNextQueued => None,
    }
}

pub fn register_shortcuts(
    reg: &dyn ShortcutRegistrar,
    s: &Shortcuts,
    platform: Platform,
) -> HotkeyReport {
    let mut report = HotkeyReport::default();
    for id in REGISTERED_SHORTCUTS {
        let Some(raw) = s.pair(id).for_platform(platform) else {
            continue;
        };
        let outcome = parse(raw)
            .map_err(HotkeyError::from)
            .and_then(|accel| reg.register(id, &accel));
        match outcome {
            Ok(()) => report.registered.push(id),
            Err(error) => report.failed.push((id, error)),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::mock::MockRegistrar;
    use super::*;
    use crate::settings::Settings;

    fn shortcuts() -> Shortcuts {
        Settings::defaults(Platform::MacOs, Path::new("/Users/t/Pictures")).shortcuts
    }

    #[test]
    fn parse_display_roundtrip() {
        let table = [
            (
                "Cmd+Shift+D",
                "super+shift+KeyD",
                "CmdOrCtrl+Shift+D",
                "⌘⇧D",
                "Win+Shift+D",
            ),
            (
                "Ctrl+Shift+D",
                "ctrl+shift+KeyD",
                "Ctrl+Shift+D",
                "⌃⇧D",
                "Ctrl+Shift+D",
            ),
            (
                "Alt+Shift+2",
                "alt+shift+Digit2",
                "Alt+Shift+2",
                "⌥⇧2",
                "Alt+Shift+2",
            ),
            (
                "Alt+Cmd+V",
                "super+alt+KeyV",
                "CmdOrCtrl+Alt+V",
                "⌥⌘V",
                "Win+Alt+V",
            ),
            ("Cmd+,", "super+Comma", "CmdOrCtrl+,", "⌘,", "Win+,"),
            ("Ctrl+F12", "ctrl+F12", "Ctrl+F12", "⌃F12", "Ctrl+F12"),
            (
                "Ctrl+Space",
                "ctrl+Space",
                "Ctrl+Space",
                "⌃Space",
                "Ctrl+Space",
            ),
            (
                "cmd + shift + d",
                "super+shift+KeyD",
                "CmdOrCtrl+Shift+D",
                "⌘⇧D",
                "Win+Shift+D",
            ),
        ];
        for (input, plugin, menu, mac, win) in table {
            let accel = parse(input).unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(plugin_string(&accel), plugin, "{input}");
            let mac_menu = menu_accelerator(&accel, Platform::MacOs);
            assert_eq!(mac_menu, menu, "{input}");
            assert_eq!(display_label(&accel, Platform::MacOs), mac, "{input}");
            assert_eq!(display_label(&accel, Platform::Windows), win, "{input}");
            for platform in [Platform::MacOs, Platform::Windows] {
                let text = menu_accelerator(&accel, platform);
                assert_eq!(parse(&text), Ok(accel), "{input}");
            }
        }
    }

    #[test]
    fn menu_accelerator_keeps_the_windows_key_on_windows() {
        let table = [
            ("Cmd+Shift+D", "CmdOrCtrl+Shift+D", "Super+Shift+D"),
            ("Ctrl+Shift+D", "Ctrl+Shift+D", "Ctrl+Shift+D"),
            ("Alt+Cmd+V", "CmdOrCtrl+Alt+V", "Super+Alt+V"),
        ];
        for (input, mac, windows) in table {
            let accel = parse(input).unwrap();
            assert_eq!(menu_accelerator(&accel, Platform::MacOs), mac, "{input}");
            assert_eq!(
                menu_accelerator(&accel, Platform::Windows),
                windows,
                "{input}"
            );
        }
    }

    #[test]
    fn named_keys_and_punctuation_round_trip() {
        let table = [
            ("Esc", "Escape", "Esc", "Esc"),
            ("Tab", "Tab", "Tab", "Tab"),
            ("Enter", "Enter", "Enter", "Enter"),
            ("Backspace", "Backspace", "Backspace", "Backspace"),
            ("Delete", "Delete", "Delete", "Delete"),
            ("PrintScreen", "PrintScreen", "PrintScreen", "PrintScreen"),
            ("Up", "ArrowUp", "Up", "↑"),
            ("Down", "ArrowDown", "Down", "↓"),
            ("Left", "ArrowLeft", "Left", "←"),
            ("Right", "ArrowRight", "Right", "→"),
            ("-", "Minus", "-", "-"),
            ("=", "Equal", "=", "="),
            ("[", "BracketLeft", "[", "["),
            ("]", "BracketRight", "]", "]"),
            ("\\", "Backslash", "\\", "\\"),
            (";", "Semicolon", ";", ";"),
            ("'", "Quote", "'", "'"),
            ("`", "Backquote", "`", "`"),
            (".", "Period", ".", "."),
            ("/", "Slash", "/", "/"),
        ];
        for (key, plugin, text, label) in table {
            let accel = parse(&format!("Ctrl+{key}")).unwrap_or_else(|e| panic!("{key}: {e}"));
            assert_eq!(plugin_string(&accel), format!("ctrl+{plugin}"), "{key}");
            assert_eq!(storage_text(&accel), format!("Ctrl+{text}"), "{key}");
            assert_eq!(
                display_label(&accel, Platform::MacOs),
                format!("⌃{label}"),
                "{key}"
            );
            assert_eq!(
                display_label(&accel, Platform::Windows),
                format!("Ctrl+{label}"),
                "{key}"
            );
            for platform in [Platform::MacOs, Platform::Windows] {
                let menu = menu_accelerator(&accel, platform);
                assert_eq!(menu, format!("Ctrl+{text}"), "{key}");
                assert_eq!(parse(&menu), Ok(accel), "{key}");
            }
        }
    }

    #[test]
    fn key_names_are_parsed_in_every_spelling() {
        let table = [
            ("Cmd+Escape", KeyCode::Escape),
            ("Cmd+ESC", KeyCode::Escape),
            ("Cmd+Return", KeyCode::Enter),
            ("Cmd+Del", KeyCode::Delete),
            ("Cmd+ArrowUp", KeyCode::Arrow(ArrowDir::Up)),
            ("Cmd+arrowdown", KeyCode::Arrow(ArrowDir::Down)),
            ("Cmd+ArrowLeft", KeyCode::Arrow(ArrowDir::Left)),
            ("Cmd+ArrowRight", KeyCode::Arrow(ArrowDir::Right)),
            ("Win+E", KeyCode::Letter('E')),
        ];
        for (input, key) in table {
            let accel = parse(input).unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(accel.key, key, "{input}");
            assert!(accel.modifiers.cmd, "{input}");
        }
    }

    #[test]
    fn storage_text_is_one_spelling_per_combination() {
        let table = [
            ("cmd + shift + d", "Cmd+Shift+D"),
            ("Shift+Super+D", "Cmd+Shift+D"),
            ("Alt+Cmd+V", "Cmd+Alt+V"),
            ("option+control+F5", "Ctrl+Alt+F5"),
            ("Cmd+comma", "Cmd+,"),
        ];
        for (input, text) in table {
            let accel = parse(input).unwrap();
            assert_eq!(storage_text(&accel), text, "{input}");
            assert_eq!(parse(text), Ok(accel), "{input}");
        }
    }

    #[test]
    fn every_shortcut_with_a_handler_is_registered_now() {
        use ShortcutId::{OpenRecent, PasteNextQueued};
        for id in ALL_SHORTCUTS {
            let is_planned = matches!(id, OpenRecent | PasteNextQueued);
            assert_eq!(is_registered_now(id), !is_planned, "{id:?}");
        }
        assert_eq!(
            ALL_SHORTCUTS.map(ShortcutId::as_str),
            [
                "captureArea",
                "captureWindow",
                "captureFull",
                "recaptureLast",
                "captureText",
                "clipboardHistory",
                "openRecent",
                "pasteNextQueued",
            ]
        );
    }

    #[test]
    fn mock_unregister_takes_away_one_combination() {
        let reg = MockRegistrar::new();
        register_shortcuts(&reg, &shortcuts(), Platform::MacOs);
        let area = parse("Cmd+Shift+D").unwrap();
        assert_eq!(reg.unregister(ShortcutId::CaptureArea, &area), Ok(()));
        let ids: Vec<ShortcutId> = reg.registered().iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, REGISTERED_SHORTCUTS[1..]);
    }

    #[test]
    fn mock_holds_a_combination_once_whatever_its_id() {
        use ShortcutId::{CaptureArea, CaptureWindow};
        let reg = MockRegistrar::new();
        let accel = parse("Cmd+Shift+D").unwrap();
        assert!(reg.unregister(CaptureArea, &accel).is_err());
        assert_eq!(reg.register(CaptureArea, &accel), Ok(()));
        for id in [CaptureArea, CaptureWindow] {
            assert!(reg.register(id, &accel).is_err(), "{id:?}");
        }
        assert_eq!(reg.registered(), [(CaptureArea, accel)]);
        assert_eq!(reg.unregister(CaptureWindow, &accel), Ok(()));
        assert!(reg.registered().is_empty());
    }

    #[test]
    fn capture_mode_per_shortcut() {
        use ShortcutId::*;
        let table = [
            (CaptureArea, Some(CaptureMode::Area)),
            (CaptureWindow, Some(CaptureMode::Window)),
            (CaptureFull, Some(CaptureMode::Full)),
            (RecaptureLast, Some(CaptureMode::Recapture)),
            (CaptureText, Some(CaptureMode::Text)),
            (ClipboardHistory, None),
            (OpenRecent, None),
            (PasteNextQueued, None),
        ];
        for (id, mode) in table {
            assert_eq!(capture_mode(id), mode, "{id:?}");
        }
    }

    #[test]
    fn parse_rejects_malformed() {
        let table = [
            ("", ShortcutError::Empty),
            ("   ", ShortcutError::Empty),
            ("Cmd+Shift", ShortcutError::NoKey),
            ("D", ShortcutError::NoModifier),
            ("Cmd+Hyper+D", ShortcutError::UnknownToken),
            ("Cmd+D+E", ShortcutError::UnknownToken),
            ("Cmd+F25", ShortcutError::UnknownToken),
            ("Cmd+F0", ShortcutError::UnknownToken),
            ("Cmd++", ShortcutError::UnknownToken),
            ("Cmd+é", ShortcutError::UnknownToken),
        ];
        for (input, expected) in table {
            assert_eq!(parse(input), Err(expected), "{input:?}");
        }
    }

    #[test]
    fn register_shortcuts_takes_the_assigned_shortcuts() {
        let mac = [
            (ShortcutId::CaptureArea, "Cmd+Shift+D"),
            (ShortcutId::CaptureWindow, "Alt+Shift+2"),
            (ShortcutId::CaptureFull, "Alt+Shift+3"),
            (ShortcutId::RecaptureLast, "Alt+Shift+4"),
            (ShortcutId::CaptureText, "Alt+Shift+5"),
            (ShortcutId::ClipboardHistory, "Cmd+Shift+V"),
        ];
        let windows = [
            (ShortcutId::CaptureArea, "Ctrl+Shift+D"),
            (ShortcutId::ClipboardHistory, "Ctrl+Shift+V"),
        ];
        for (platform, expected) in [
            (Platform::MacOs, mac.as_slice()),
            (Platform::Windows, windows.as_slice()),
        ] {
            let reg = MockRegistrar::new();
            let report = register_shortcuts(&reg, &shortcuts(), platform);
            let expected: Vec<(ShortcutId, Accelerator)> = expected
                .iter()
                .map(|(id, raw)| (*id, parse(raw).unwrap()))
                .collect();
            let ids: Vec<ShortcutId> = expected.iter().map(|(id, _)| *id).collect();
            assert_eq!(report.registered, ids);
            assert!(!report.any_failed());
            assert_eq!(reg.registered(), expected);
        }
    }

    #[test]
    fn one_failing_shortcut_leaves_the_others_registered() {
        let reg = MockRegistrar::failing_only(&[ShortcutId::CaptureText]);
        let report = register_shortcuts(&reg, &shortcuts(), Platform::MacOs);
        assert!(report.any_failed());
        assert_eq!(
            report.registered,
            [
                ShortcutId::CaptureArea,
                ShortcutId::CaptureWindow,
                ShortcutId::CaptureFull,
                ShortcutId::RecaptureLast,
                ShortcutId::ClipboardHistory
            ]
        );
        assert_eq!(
            report.failed,
            [(
                ShortcutId::CaptureText,
                HotkeyError::Unavailable {
                    shortcut: "alt+shift+Digit5".to_owned(),
                    reason: UnavailableReason::RegistrationFailed,
                }
            )]
        );
        assert_eq!(reg.registered().len(), 5);
    }

    #[test]
    fn failing_registrar_reports_every_registered_shortcut() {
        let reg = MockRegistrar::failing(UnavailableReason::RegistrationFailed);
        let report = register_shortcuts(&reg, &shortcuts(), Platform::MacOs);
        assert!(report.registered.is_empty());
        let failed: Vec<ShortcutId> = report.failed.iter().map(|(id, _)| *id).collect();
        assert_eq!(failed, REGISTERED_SHORTCUTS);
        assert!(reg.registered().is_empty());
    }

    #[test]
    fn an_invalid_shortcut_reports_a_typed_error_and_keeps_the_others() {
        let mut s = shortcuts();
        s.capture_area.mac = Some("Cmd+Shift".to_owned());
        let reg = MockRegistrar::new();
        let report = register_shortcuts(&reg, &s, Platform::MacOs);
        assert_eq!(
            report.failed,
            vec![(
                ShortcutId::CaptureArea,
                HotkeyError::Invalid(ShortcutError::NoKey)
            )]
        );
        assert_eq!(report.registered, REGISTERED_SHORTCUTS[1..]);
        assert_eq!(reg.registered().len(), 5);
    }

    #[test]
    fn unassigned_shortcuts_register_nothing() {
        let mut s = shortcuts();
        s.capture_area.win = None;
        s.clipboard_history.win = None;
        let reg = MockRegistrar::new();
        let report = register_shortcuts(&reg, &s, Platform::Windows);
        assert_eq!(report, HotkeyReport::default());
        assert!(reg.registered().is_empty());
    }

    #[test]
    fn mock_unregister_all_clears() {
        let reg = MockRegistrar::new();
        register_shortcuts(&reg, &shortcuts(), Platform::MacOs);
        assert_eq!(reg.unregister_all(), Ok(()));
        assert!(reg.registered().is_empty());
        assert_eq!(reg.unregister_calls(), 1);
    }
}
