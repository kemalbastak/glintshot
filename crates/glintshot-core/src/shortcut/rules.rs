use super::reserved::is_reserved;
use super::{ALL_SHORTCUTS, Accelerator, ShortcutId, parse};
use crate::settings::{Platform, Shortcuts, ToolKeys, named_enum};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutVerdict {
    Ok,
    NeedsModifier,
    Duplicate(ShortcutId),
    Reserved,
}

pub fn check_shortcut(
    id: ShortcutId,
    a: &Accelerator,
    all: &Shortcuts,
    p: Platform,
) -> ShortcutVerdict {
    let m = a.modifiers;
    if !(m.cmd || m.ctrl || m.alt) {
        return ShortcutVerdict::NeedsModifier;
    }
    let taken_by = ALL_SHORTCUTS.into_iter().find(|other| {
        *other != id
            && all
                .pair(*other)
                .for_platform(p)
                .is_some_and(|raw| parse(raw).as_ref() == Ok(a))
    });
    if let Some(other) = taken_by {
        return ShortcutVerdict::Duplicate(other);
    }
    if is_reserved(a, p) {
        return ShortcutVerdict::Reserved;
    }
    ShortcutVerdict::Ok
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKey {
    Arrow,
    Rect,
    Ellipse,
    Line,
    Pen,
    Text,
    Mosaic,
    Highlight,
    Step,
    Crop,
    Select,
    Image,
}

named_enum!(ToolKey {
    Arrow => "arrow",
    Rect => "rect",
    Ellipse => "ellipse",
    Line => "line",
    Pen => "pen",
    Text => "text",
    Mosaic => "mosaic",
    Highlight => "highlight",
    Step => "step",
    Crop => "crop",
    Select => "select",
    Image => "image",
});

pub const ALL_TOOL_KEYS: [ToolKey; 12] = [
    ToolKey::Arrow,
    ToolKey::Rect,
    ToolKey::Ellipse,
    ToolKey::Line,
    ToolKey::Pen,
    ToolKey::Text,
    ToolKey::Mosaic,
    ToolKey::Highlight,
    ToolKey::Step,
    ToolKey::Crop,
    ToolKey::Select,
    ToolKey::Image,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKeyVerdict {
    Ok(char),
    Invalid,
    Duplicate(ToolKey),
}

pub fn check_tool_key(tool: ToolKey, key: &str, all: &ToolKeys) -> ToolKeyVerdict {
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return ToolKeyVerdict::Invalid;
    };
    if !c.is_ascii_alphanumeric() {
        return ToolKeyVerdict::Invalid;
    }
    let c = c.to_ascii_uppercase();
    ALL_TOOL_KEYS
        .into_iter()
        .find(|other| *other != tool && all.get(*other) == c)
        .map_or(ToolKeyVerdict::Ok(c), ToolKeyVerdict::Duplicate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcut::{KeyCode, Modifiers};
    use ShortcutVerdict::{Duplicate, NeedsModifier, Ok as Accepted, Reserved};

    fn verdict(id: ShortcutId, combo: &str, p: Platform) -> ShortcutVerdict {
        let accel = parse(combo).unwrap_or_else(|e| panic!("{combo}: {e}"));
        check_shortcut(id, &accel, &Shortcuts::defaults(), p)
    }

    #[test]
    fn macos_rule_table() {
        let table = [
            ("Cmd+Shift+3", Reserved),
            ("Cmd+Shift+4", Reserved),
            ("Cmd+Shift+5", Reserved),
            ("Cmd+Shift+6", Reserved),
            ("Cmd+Space", Reserved),
            ("Cmd+Tab", Reserved),
            ("Cmd+Shift+2", Accepted),
            ("Cmd+Shift+7", Accepted),
            ("Cmd+3", Accepted),
            ("Cmd+Alt+Shift+4", Accepted),
            ("Ctrl+Shift+4", Accepted),
            ("Ctrl+Space", Accepted),
            ("Alt+Space", Accepted),
            ("Cmd+Shift+Space", Accepted),
            ("Ctrl+Tab", Accepted),
            ("Alt+Tab", Accepted),
            ("Cmd+Shift+F4", Accepted),
            ("Alt+F4", Accepted),
            ("Ctrl+Esc", Accepted),
            ("Ctrl+Alt+Delete", Accepted),
            ("Ctrl+PrintScreen", Accepted),
            ("Cmd+E", Accepted),
            ("Ctrl+Shift+D", Accepted),
            ("Cmd+Shift+D", Accepted),
            ("Alt+Shift+2", Duplicate(ShortcutId::CaptureWindow)),
            ("Alt+Shift+3", Duplicate(ShortcutId::CaptureFull)),
            ("Alt+Shift+4", Duplicate(ShortcutId::RecaptureLast)),
            ("Alt+Shift+5", Duplicate(ShortcutId::CaptureText)),
            ("Cmd+Shift+V", Duplicate(ShortcutId::ClipboardHistory)),
            ("Cmd+Alt+V", Duplicate(ShortcutId::PasteNextQueued)),
            ("Shift+D", NeedsModifier),
            ("Shift+F5", NeedsModifier),
            ("Shift+Tab", NeedsModifier),
            ("Cmd+-", Accepted),
        ];
        assert!(table.len() >= 30);
        for (combo, expected) in table {
            assert_eq!(
                verdict(ShortcutId::CaptureArea, combo, Platform::MacOs),
                expected,
                "{combo}"
            );
        }
    }

    #[test]
    fn windows_rule_table() {
        let table = [
            ("Win+E", Reserved),
            ("Win+Shift+S", Reserved),
            ("Win+L", Reserved),
            ("Win+Ctrl+D", Reserved),
            ("Win+Alt+R", Reserved),
            ("Win+Shift+D", Reserved),
            ("Ctrl+Alt+Delete", Reserved),
            ("Alt+Tab", Reserved),
            ("Alt+F4", Reserved),
            ("Ctrl+Esc", Reserved),
            ("Ctrl+PrintScreen", Reserved),
            ("Alt+PrintScreen", Reserved),
            ("Ctrl+Delete", Accepted),
            ("Alt+Delete", Accepted),
            ("Ctrl+Alt+Shift+Delete", Accepted),
            ("Ctrl+Tab", Accepted),
            ("Ctrl+F4", Accepted),
            ("Alt+F5", Accepted),
            ("Alt+Esc", Accepted),
            ("Ctrl+Shift+4", Accepted),
            ("Ctrl+Space", Accepted),
            ("Alt+Shift+2", Accepted),
            ("Alt+Shift+3", Accepted),
            ("Ctrl+Alt+D", Accepted),
            ("Ctrl+Shift+D", Accepted),
            ("Ctrl+Shift+Up", Accepted),
            ("Ctrl+'", Accepted),
            ("Ctrl+Shift+V", Duplicate(ShortcutId::ClipboardHistory)),
            ("Shift+PrintScreen", NeedsModifier),
            ("Shift+D", NeedsModifier),
            ("Shift+F10", NeedsModifier),
            ("Shift+Delete", NeedsModifier),
        ];
        assert!(table.len() >= 30);
        for (combo, expected) in table {
            assert_eq!(
                verdict(ShortcutId::CaptureArea, combo, Platform::Windows),
                expected,
                "{combo}"
            );
        }
    }

    #[test]
    fn the_modifier_rule_comes_first_and_the_duplicate_before_the_reserved_one() {
        let bare = |key| Accelerator {
            modifiers: Modifiers::default(),
            key,
        };
        let mut all = Shortcuts::defaults();
        all.capture_window.mac = Some("Cmd+Shift+4".to_owned());
        all.capture_window.win = Some("Win+E".to_owned());
        for (key, platform) in [
            (KeyCode::PrintScreen, Platform::Windows),
            (KeyCode::Letter('D'), Platform::MacOs),
        ] {
            assert_eq!(
                check_shortcut(ShortcutId::CaptureArea, &bare(key), &all, platform),
                NeedsModifier
            );
        }
        for (combo, platform) in [
            ("Cmd+Shift+4", Platform::MacOs),
            ("Win+E", Platform::Windows),
        ] {
            let accel = parse(combo).unwrap();
            assert_eq!(
                check_shortcut(ShortcutId::CaptureArea, &accel, &all, platform),
                Duplicate(ShortcutId::CaptureWindow)
            );
            assert_eq!(
                check_shortcut(ShortcutId::CaptureWindow, &accel, &all, platform),
                Reserved
            );
        }
    }

    #[test]
    fn a_duplicate_is_found_for_another_spelling() {
        let mut all = Shortcuts::defaults();
        all.open_recent.mac = Some("shift + command + x".to_owned());
        let accel = parse("Cmd+Shift+X").unwrap();
        assert_eq!(
            check_shortcut(ShortcutId::CaptureArea, &accel, &all, Platform::MacOs),
            Duplicate(ShortcutId::OpenRecent)
        );
    }

    #[test]
    fn tool_key_table() {
        use ToolKeyVerdict::{Duplicate, Invalid, Ok};
        let keys = Shortcuts::defaults().tools;
        let table = [
            ("Q", Ok('Q')),
            ("q", Ok('Q')),
            ("r", Ok('R')),
            ("0", Ok('0')),
            ("9", Ok('9')),
            ("Z", Ok('Z')),
            ("A", Duplicate(ToolKey::Arrow)),
            ("a", Duplicate(ToolKey::Arrow)),
            ("E", Duplicate(ToolKey::Ellipse)),
            ("L", Duplicate(ToolKey::Line)),
            ("P", Duplicate(ToolKey::Pen)),
            ("T", Duplicate(ToolKey::Text)),
            ("M", Duplicate(ToolKey::Mosaic)),
            ("H", Duplicate(ToolKey::Highlight)),
            ("N", Duplicate(ToolKey::Step)),
            ("C", Duplicate(ToolKey::Crop)),
            ("V", Duplicate(ToolKey::Select)),
            ("I", Duplicate(ToolKey::Image)),
            ("", Invalid),
            ("QQ", Invalid),
            ("Cmd+Q", Invalid),
            (" ", Invalid),
            ("Space", Invalid),
            ("Esc", Invalid),
            ("Backspace", Invalid),
            ("ArrowUp", Invalid),
            (",", Invalid),
            ("ş", Invalid),
            ("ı", Invalid),
            ("٣", Invalid),
        ];
        for (key, expected) in table {
            assert_eq!(
                check_tool_key(ToolKey::Rect, key, &keys),
                expected,
                "{key:?}"
            );
        }
    }

    #[test]
    fn every_tool_key_has_its_own_name_and_field() {
        let mut keys = Shortcuts::defaults().tools;
        for (index, tool) in ALL_TOOL_KEYS.into_iter().enumerate() {
            assert_eq!(ToolKey::from_name(tool.as_str()), Some(tool));
            let key = char::from_digit(u32::try_from(index % 10).unwrap(), 10).unwrap();
            let before = keys;
            keys.set(tool, key);
            assert_eq!(keys.get(tool), key, "{tool:?}");
            for other in ALL_TOOL_KEYS.into_iter().filter(|other| *other != tool) {
                assert_eq!(keys.get(other), before.get(other), "{tool:?} {other:?}");
            }
        }
    }
}
