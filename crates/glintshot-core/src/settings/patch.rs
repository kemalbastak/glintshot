use std::ops::RangeInclusive;

use super::decode::{
    MAX_APP_ID_CHARS, MAX_APP_NAME_CHARS, MAX_EXCLUDED_APPS, RETENTION_DAYS, fits,
};
use super::schema::is_language_tag;
use super::{
    ArrowStyle, ClipboardTypeKey, ExcludedApp, HexColor, LanguagePref, MosaicMode, Platform,
    Settings, SettingsError, ShelfPosition, Shortcuts, StrokeWidth,
};
use crate::filename::validate_pattern;
use crate::image_ops::ImageFormat;
use crate::shortcut::rules::{
    ALL_TOOL_KEYS, ShortcutVerdict, ToolKey, ToolKeyVerdict, check_shortcut, check_tool_key,
};
use crate::shortcut::{ALL_SHORTCUTS, Accelerator, ShortcutError, ShortcutId, parse, storage_text};
use crate::system::AppRef;

pub const FONT_SIZES_PT: [u8; 4] = [14, 18, 24, 32];
pub const SHELF_HEIGHT: RangeInclusive<u32> = 220..=2000;
pub const SHELF_WIDTH: RangeInclusive<u32> = 300..=2000;
const MOSAIC_INTENSITY: RangeInclusive<u8> = 1..=10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsPatch {
    SetCopyToClipboard(bool),
    SetShowQuickCard(bool),
    SetPlaySound(bool),
    SetShutterEffect(bool),
    SetFormat(ImageFormat),
    SetFilenamePattern(String),
    SetLanguage(LanguagePref),
    SetLaunchAtLogin(bool),
    SetShortcut {
        id: ShortcutId,
        accelerator: Option<String>,
        accept_reserved: bool,
    },
    SetToolKey {
        tool: ToolKey,
        key: String,
    },
    ResetShortcuts,
    RestoreShortcuts(Box<Shortcuts>),
    SetDefaultColor(String),
    SetStrokeWidth(StrokeWidth),
    SetFontSize(u8),
    SetArrowStyle(ArrowStyle),
    SetMosaicMode(MosaicMode),
    SetMosaicIntensity(u8),
    SetRememberLastTool(bool),
    SetCloseAfterSave(bool),
    SetSaveRetina2x(bool),
    SetAutoCheck(bool),
    SetAutoDownload(bool),
    SetShelfPosition(ShelfPosition),
    SetShelfHeight(u32),
    SetShelfWidth(u32),
    SetClipboardEnabled(bool),
    SetRetentionDays(Option<u32>),
    SetClipboardType {
        kind: ClipboardTypeKey,
        on: bool,
    },
    SetOcrImages(bool),
    SetCopySound(bool),
    SetMaskSensitive(bool),
    SetSkipPasswordManagers(bool),
    AddExcludedApp {
        id: String,
        name: String,
    },
    RemoveExcludedApp {
        id: String,
    },
}

pub fn offered_app(app: AppRef) -> Option<AppRef> {
    fits(&app.id, MAX_APP_ID_CHARS).then(|| AppRef {
        name: app.name.chars().take(MAX_APP_NAME_CHARS).collect(),
        ..app
    })
}

fn invalid(field: &'static str, reason: &'static str) -> SettingsError {
    SettingsError::Invalid { field, reason }
}

fn accelerator(raw: &str) -> Result<Accelerator, SettingsError> {
    parse(raw).map_err(|error| match error {
        ShortcutError::NoModifier => SettingsError::ShortcutNeedsModifier,
        ShortcutError::Empty | ShortcutError::UnknownToken | ShortcutError::NoKey => {
            invalid("shortcuts", "not a key combination")
        }
    })
}

fn checked_shortcut(
    id: ShortcutId,
    raw: &str,
    accept_reserved: bool,
    all: &Shortcuts,
    platform: Platform,
) -> Result<String, SettingsError> {
    let accel = accelerator(raw)?;
    match check_shortcut(id, &accel, all, platform) {
        ShortcutVerdict::NeedsModifier => Err(SettingsError::ShortcutNeedsModifier),
        ShortcutVerdict::Duplicate(other) => Err(SettingsError::ShortcutDuplicate(other)),
        ShortcutVerdict::Reserved if !accept_reserved => Err(SettingsError::ShortcutReserved),
        ShortcutVerdict::Reserved | ShortcutVerdict::Ok => Ok(storage_text(&accel)),
    }
}

fn checked_tool_key(
    tool: ToolKey,
    key: &str,
    all: &super::ToolKeys,
) -> Result<char, SettingsError> {
    match check_tool_key(tool, key, all) {
        ToolKeyVerdict::Ok(c) => Ok(c),
        ToolKeyVerdict::Invalid => Err(SettingsError::ToolKeyInvalid),
        ToolKeyVerdict::Duplicate(other) => Err(SettingsError::ToolKeyDuplicate(other)),
    }
}

fn checked_shortcuts(all: &Shortcuts) -> Result<Shortcuts, SettingsError> {
    for platform in [Platform::MacOs, Platform::Windows] {
        for id in ALL_SHORTCUTS {
            if let Some(raw) = all.pair(id).for_platform(platform) {
                checked_shortcut(id, raw, true, all, platform)?;
            }
        }
    }
    let mut checked = all.clone();
    for tool in ALL_TOOL_KEYS {
        let key = checked_tool_key(tool, &all.tools.get(tool).to_string(), &checked.tools)?;
        checked.tools.set(tool, key);
    }
    Ok(checked)
}

impl SettingsPatch {
    pub(super) fn apply_to(
        self,
        s: &mut Settings,
        platform: Platform,
    ) -> Result<(), SettingsError> {
        let general = &mut s.general;
        let editor = &mut s.editor;
        let clipboard = &mut s.clipboard;
        let updates = &mut s.updates;
        match self {
            Self::SetCopyToClipboard(on) => general.after_capture.copy_to_clipboard = on,
            Self::SetShowQuickCard(on) => general.after_capture.show_quick_card = on,
            Self::SetPlaySound(on) => general.after_capture.play_sound = on,
            Self::SetShutterEffect(on) => general.after_capture.shutter_effect = on,
            Self::SetFormat(format) => general.save.format = format,
            Self::SetFilenamePattern(pattern) => {
                validate_pattern(&pattern)
                    .map_err(|_| invalid("general.save.filenamePattern", "invalid pattern"))?;
                general.save.filename_pattern = pattern;
            }
            Self::SetLanguage(language) => {
                if let LanguagePref::Tag(tag) = &language
                    && !is_language_tag(tag)
                {
                    return Err(invalid("general.language", "invalid language tag"));
                }
                general.language = language;
            }
            Self::SetLaunchAtLogin(on) => general.launch_at_login = on,
            Self::SetShortcut {
                id,
                accelerator,
                accept_reserved,
            } => {
                let text = accelerator
                    .map(|raw| checked_shortcut(id, &raw, accept_reserved, &s.shortcuts, platform))
                    .transpose()?;
                s.shortcuts.pair_mut(id).set(platform, text);
            }
            Self::SetToolKey { tool, key } => {
                let key = checked_tool_key(tool, &key, &s.shortcuts.tools)?;
                s.shortcuts.tools.set(tool, key);
            }
            Self::ResetShortcuts => s.shortcuts = Shortcuts::defaults(),
            Self::RestoreShortcuts(shortcuts) => s.shortcuts = checked_shortcuts(&shortcuts)?,
            Self::SetDefaultColor(color) => {
                editor.default_color = HexColor::parse(&color)
                    .ok_or_else(|| invalid("editor.defaultColor", "invalid color"))?;
            }
            Self::SetStrokeWidth(width) => editor.stroke_width = width,
            Self::SetFontSize(points) => {
                if !FONT_SIZES_PT.contains(&points) {
                    return Err(invalid("editor.fontSizePt", "not an offered size"));
                }
                editor.font_size_pt = points;
            }
            Self::SetArrowStyle(style) => editor.arrow_style = style,
            Self::SetMosaicMode(mode) => editor.mosaic_mode = mode,
            Self::SetMosaicIntensity(intensity) => {
                if !MOSAIC_INTENSITY.contains(&intensity) {
                    return Err(invalid("editor.mosaic.intensity", "out of range"));
                }
                editor.mosaic_intensity = intensity;
            }
            Self::SetRememberLastTool(on) => editor.remember_last_tool = on,
            Self::SetCloseAfterSave(on) => editor.close_after_save = on,
            Self::SetSaveRetina2x(on) => editor.save_retina_2x = on,
            Self::SetAutoCheck(on) => updates.auto_check = on,
            Self::SetAutoDownload(on) => updates.auto_download = on,
            Self::SetShelfPosition(position) => clipboard.shelf_position = position,
            Self::SetShelfHeight(height) => {
                if !SHELF_HEIGHT.contains(&height) {
                    return Err(invalid("clipboard.shelf.horizontalHeight", "out of range"));
                }
                clipboard.horizontal_height = height;
            }
            Self::SetShelfWidth(width) => {
                if !SHELF_WIDTH.contains(&width) {
                    return Err(invalid("clipboard.shelf.verticalWidth", "out of range"));
                }
                clipboard.vertical_width = width;
            }
            Self::SetClipboardEnabled(on) => clipboard.enabled = on,
            Self::SetRetentionDays(days) => {
                if days.is_some_and(|days| !RETENTION_DAYS.contains(&days)) {
                    return Err(invalid("clipboard.retentionDays", "out of range"));
                }
                clipboard.retention_days = days;
            }
            Self::SetClipboardType { kind, on } => clipboard.types.set(kind, on),
            Self::SetOcrImages(on) => clipboard.ocr_images = on,
            Self::SetCopySound(on) => clipboard.copy_sound = on,
            Self::SetMaskSensitive(on) => clipboard.mask_sensitive = on,
            Self::SetSkipPasswordManagers(on) => clipboard.skip_password_managers = on,
            Self::AddExcludedApp { id, name } => {
                if !(fits(&id, MAX_APP_ID_CHARS) && fits(&name, MAX_APP_NAME_CHARS)) {
                    return Err(invalid("clipboard.excludedApps", "not an app"));
                }
                let apps = &mut clipboard.excluded_apps;
                if apps.iter().any(|app| app.id == id) {
                    return Ok(());
                }
                if apps.len() >= MAX_EXCLUDED_APPS {
                    return Err(SettingsError::ExcludedAppsFull);
                }
                apps.push(ExcludedApp::new(id, name));
            }
            Self::RemoveExcludedApp { id } => clipboard.excluded_apps.retain(|app| app.id != id),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::{Value, json};

    use super::*;
    use crate::settings::{ToolKeys, decode, encode};

    const UNKNOWN: &str = include_str!("../../tests/fixtures/settings/unknown_keys.json");

    fn stored(raw: &str) -> Settings {
        decode(raw, Platform::MacOs, Path::new("/p")).unwrap().0
    }

    fn encoded(s: &Settings) -> Value {
        serde_json::from_slice(&encode(s).unwrap()).unwrap()
    }

    fn apply(patch: SettingsPatch, platform: Platform) -> Result<Value, SettingsError> {
        let mut settings = stored(UNKNOWN);
        patch.apply_to(&mut settings, platform).map(|()| {
            let text = String::from_utf8(encode(&settings).unwrap()).unwrap();
            let (reloaded, report) = decode(&text, Platform::MacOs, Path::new("/p")).unwrap();
            assert_eq!(report.warnings, [], "the stored value survives a reload");
            assert_eq!(encoded(&reloaded), encoded(&settings));
            encoded(&settings)
        })
    }

    fn with(path: &str, value: Value) -> Value {
        let mut expected: Value = serde_json::from_str(UNKNOWN).unwrap();
        *expected.pointer_mut(path).unwrap() = value;
        expected
    }

    fn shortcut(id: ShortcutId, accelerator: Option<&str>, accept_reserved: bool) -> SettingsPatch {
        SettingsPatch::SetShortcut {
            id,
            accelerator: accelerator.map(str::to_owned),
            accept_reserved,
        }
    }

    fn tool_key(tool: ToolKey, key: &str) -> SettingsPatch {
        SettingsPatch::SetToolKey {
            tool,
            key: key.to_owned(),
        }
    }

    fn clipboard_type(kind: ClipboardTypeKey, on: bool) -> SettingsPatch {
        SettingsPatch::SetClipboardType { kind, on }
    }

    fn add_app(id: &str, name: &str) -> SettingsPatch {
        SettingsPatch::AddExcludedApp {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }

    fn remove_app(id: &str) -> SettingsPatch {
        SettingsPatch::RemoveExcludedApp { id: id.to_owned() }
    }

    #[test]
    fn every_patch_but_the_general_ones_changes_its_own_key_only() {
        use Platform::{MacOs, Windows};
        use SettingsPatch::*;
        let table = [
            (
                shortcut(ShortcutId::CaptureArea, Some("shift+cmd+x"), false),
                MacOs,
                "/shortcuts/captureArea/mac",
                json!("Cmd+Shift+X"),
            ),
            (
                shortcut(ShortcutId::CaptureFull, None, false),
                MacOs,
                "/shortcuts/captureFull/mac",
                Value::Null,
            ),
            (
                shortcut(ShortcutId::RecaptureLast, Some("Cmd+Shift+4"), true),
                MacOs,
                "/shortcuts/recaptureLast/mac",
                json!("Cmd+Shift+4"),
            ),
            (
                shortcut(ShortcutId::CaptureText, Some("Ctrl+'"), false),
                MacOs,
                "/shortcuts/captureText/mac",
                json!("Ctrl+'"),
            ),
            (
                shortcut(ShortcutId::ClipboardHistory, Some("Cmd+E"), true),
                Windows,
                "/shortcuts/clipboardHistory/win",
                json!("Cmd+E"),
            ),
            (
                shortcut(ShortcutId::OpenRecent, Some("Alt+Up"), false),
                MacOs,
                "/shortcuts/openRecent/mac",
                json!("Alt+Up"),
            ),
            (
                shortcut(ShortcutId::PasteNextQueued, Some("Ctrl+F13"), false),
                MacOs,
                "/shortcuts/pasteNextQueued/mac",
                json!("Ctrl+F13"),
            ),
            (
                tool_key(ToolKey::Rect, "q"),
                MacOs,
                "/shortcuts/tools/rect",
                json!("Q"),
            ),
            (
                tool_key(ToolKey::Image, "7"),
                MacOs,
                "/shortcuts/tools/image",
                json!("7"),
            ),
            (
                SetDefaultColor("#a1b2c3".to_owned()),
                MacOs,
                "/editor/defaultColor",
                json!("#A1B2C3"),
            ),
            (
                SetStrokeWidth(StrokeWidth::Thin),
                MacOs,
                "/editor/strokeWidth",
                json!("thin"),
            ),
            (SetFontSize(14), MacOs, "/editor/fontSizePt", json!(14)),
            (
                SetArrowStyle(ArrowStyle::Straight),
                MacOs,
                "/editor/arrowStyle",
                json!("straight"),
            ),
            (
                SetMosaicMode(MosaicMode::Pixelate),
                MacOs,
                "/editor/mosaic/mode",
                json!("pixelate"),
            ),
            (
                SetMosaicIntensity(10),
                MacOs,
                "/editor/mosaic/intensity",
                json!(10),
            ),
            (
                SetRememberLastTool(true),
                MacOs,
                "/editor/rememberLastTool",
                json!(true),
            ),
            (
                SetCloseAfterSave(false),
                MacOs,
                "/editor/closeAfterSave",
                json!(false),
            ),
            (
                SetSaveRetina2x(true),
                MacOs,
                "/editor/saveRetina2x",
                json!(true),
            ),
            (SetAutoCheck(true), MacOs, "/updates/autoCheck", json!(true)),
            (
                SetAutoDownload(true),
                MacOs,
                "/updates/autoDownload",
                json!(true),
            ),
            (
                SetShelfPosition(ShelfPosition::Right),
                MacOs,
                "/clipboard/shelf/position",
                json!("right"),
            ),
            (
                SetShelfHeight(220),
                MacOs,
                "/clipboard/shelf/horizontalHeight",
                json!(220),
            ),
            (
                SetShelfWidth(2000),
                MacOs,
                "/clipboard/shelf/verticalWidth",
                json!(2000),
            ),
            (
                SetClipboardEnabled(false),
                MacOs,
                "/clipboard/enabled",
                json!(false),
            ),
            (
                SetRetentionDays(Some(1)),
                MacOs,
                "/clipboard/retentionDays",
                json!(1),
            ),
            (
                SetRetentionDays(Some(3650)),
                MacOs,
                "/clipboard/retentionDays",
                json!(3650),
            ),
            (
                clipboard_type(ClipboardTypeKey::Text, false),
                MacOs,
                "/clipboard/types/text",
                json!(false),
            ),
            (
                clipboard_type(ClipboardTypeKey::Image, true),
                MacOs,
                "/clipboard/types/image",
                json!(true),
            ),
            (
                clipboard_type(ClipboardTypeKey::Link, false),
                MacOs,
                "/clipboard/types/link",
                json!(false),
            ),
            (
                clipboard_type(ClipboardTypeKey::File, false),
                MacOs,
                "/clipboard/types/file",
                json!(false),
            ),
            (
                clipboard_type(ClipboardTypeKey::Color, false),
                MacOs,
                "/clipboard/types/color",
                json!(false),
            ),
            (
                SetShutterEffect(true),
                MacOs,
                "/general/afterCapture/shutterEffect",
                json!(true),
            ),
            (
                SetOcrImages(false),
                MacOs,
                "/clipboard/ocrImages",
                json!(false),
            ),
            (
                SetCopySound(false),
                MacOs,
                "/clipboard/copySound",
                json!(false),
            ),
            (
                SetMaskSensitive(false),
                MacOs,
                "/clipboard/maskSensitive",
                json!(false),
            ),
            (
                SetSkipPasswordManagers(false),
                MacOs,
                "/clipboard/skipPasswordManagers",
                json!(false),
            ),
            (
                add_app("org.notes", "Notes"),
                MacOs,
                "/clipboard/excludedApps",
                json!([
                    {"id": "com.example.vault", "name": "Vault", "x_app": "kept"},
                    {"id": "org.notes", "name": "Notes"},
                ]),
            ),
            (
                remove_app("com.example.vault"),
                MacOs,
                "/clipboard/excludedApps",
                json!([]),
            ),
        ];
        for (patch, platform, path, value) in table {
            let expected = with(path, value);
            assert_ne!(expected, encoded(&stored(UNKNOWN)), "{path}");
            assert_eq!(apply(patch, platform), Ok(expected), "{path}");
        }
    }

    #[test]
    fn invalid_values_give_a_typed_error_and_change_nothing() {
        use SettingsError::*;
        let table = [
            (
                shortcut(ShortcutId::CaptureArea, Some("D"), true),
                ShortcutNeedsModifier,
            ),
            (
                shortcut(ShortcutId::CaptureArea, Some("Shift+D"), true),
                ShortcutNeedsModifier,
            ),
            (
                shortcut(ShortcutId::CaptureArea, Some("Alt+Shift+3"), true),
                ShortcutDuplicate(ShortcutId::CaptureFull),
            ),
            (
                shortcut(ShortcutId::CaptureArea, Some("Cmd+Shift+4"), false),
                ShortcutReserved,
            ),
            (
                shortcut(ShortcutId::CaptureArea, Some("Cmd+Hyper"), true),
                invalid("shortcuts", "not a key combination"),
            ),
            (
                shortcut(ShortcutId::CaptureArea, Some("Cmd+Shift"), true),
                invalid("shortcuts", "not a key combination"),
            ),
            (
                shortcut(ShortcutId::CaptureArea, Some(""), true),
                invalid("shortcuts", "not a key combination"),
            ),
            (tool_key(ToolKey::Rect, "Cmd+R"), ToolKeyInvalid),
            (
                tool_key(ToolKey::Rect, "a"),
                ToolKeyDuplicate(ToolKey::Arrow),
            ),
            (
                SettingsPatch::SetDefaultColor("red".to_owned()),
                invalid("editor.defaultColor", "invalid color"),
            ),
            (
                SettingsPatch::SetFontSize(15),
                invalid("editor.fontSizePt", "not an offered size"),
            ),
            (
                SettingsPatch::SetMosaicIntensity(0),
                invalid("editor.mosaic.intensity", "out of range"),
            ),
            (
                SettingsPatch::SetMosaicIntensity(11),
                invalid("editor.mosaic.intensity", "out of range"),
            ),
            (
                SettingsPatch::SetShelfHeight(219),
                invalid("clipboard.shelf.horizontalHeight", "out of range"),
            ),
            (
                SettingsPatch::SetShelfHeight(2001),
                invalid("clipboard.shelf.horizontalHeight", "out of range"),
            ),
            (
                SettingsPatch::SetShelfWidth(299),
                invalid("clipboard.shelf.verticalWidth", "out of range"),
            ),
            (
                SettingsPatch::SetShelfWidth(2001),
                invalid("clipboard.shelf.verticalWidth", "out of range"),
            ),
            (
                SettingsPatch::SetRetentionDays(Some(0)),
                invalid("clipboard.retentionDays", "out of range"),
            ),
            (
                SettingsPatch::SetRetentionDays(Some(3651)),
                invalid("clipboard.retentionDays", "out of range"),
            ),
            (
                add_app("", "Notes"),
                invalid("clipboard.excludedApps", "not an app"),
            ),
            (
                add_app(&"i".repeat(513), "Notes"),
                invalid("clipboard.excludedApps", "not an app"),
            ),
            (
                add_app("org.notes", ""),
                invalid("clipboard.excludedApps", "not an app"),
            ),
            (
                add_app("org.notes", &"n".repeat(257)),
                invalid("clipboard.excludedApps", "not an app"),
            ),
        ];
        for (patch, expected) in table {
            let mut settings = stored(UNKNOWN);
            let name = format!("{patch:?}");
            assert_eq!(
                patch.apply_to(&mut settings, Platform::MacOs),
                Err(expected),
                "{name}"
            );
            assert_eq!(settings, stored(UNKNOWN), "{name}");
        }
    }

    #[test]
    fn a_retention_without_days_keeps_the_history_forever() {
        let mut settings = stored(r#"{"version":1,"clipboard":{"retentionDays":7}}"#);
        SettingsPatch::SetRetentionDays(None)
            .apply_to(&mut settings, Platform::MacOs)
            .unwrap();
        assert_eq!(settings.clipboard.retention_days, None);
    }

    #[test]
    fn the_excluded_apps_hold_each_app_once_and_500_at_most() {
        let mut settings = stored(UNKNOWN);
        let mut change = |patch: SettingsPatch| {
            let result = patch.apply_to(&mut settings, Platform::MacOs);
            (result, settings.clipboard.excluded_apps.clone())
        };
        let (_, only_vault) = change(remove_app("org.unknown"));
        assert_eq!(only_vault, stored(UNKNOWN).clipboard.excluded_apps);
        let again = change(add_app("com.example.vault", "Renamed"));
        assert_eq!(again, (Ok(()), only_vault));

        let longest = "ö".repeat(508);
        for n in 1..500 {
            let added = change(add_app(&format!("{longest}{n}"), &"ş".repeat(256))).0;
            assert_eq!(added, Ok(()), "{n}");
        }
        let (full, apps) = change(add_app("org.one-too-many", "Notes"));
        assert_eq!(full, Err(SettingsError::ExcludedAppsFull));
        assert_eq!(apps.len(), 500);
        assert_eq!(change(add_app("com.example.vault", "Vault")).0, Ok(()));
        let text = String::from_utf8(encode(&settings).unwrap()).unwrap();
        assert_eq!(stored(&text), settings);
    }

    #[test]
    fn an_offered_app_fits_the_list() {
        let offered = |id: usize, name: usize| {
            let app = AppRef {
                id: "ö".repeat(id),
                name: "ş".repeat(name),
            };
            offered_app(app).map(|app| (app.id.chars().count(), app.name.chars().count()))
        };
        assert_eq!(offered(512, 256), Some((512, 256)));
        assert_eq!(offered(1, 257), Some((1, 256)));
        assert_eq!(offered(513, 5), None);
    }

    #[test]
    fn the_same_combination_is_free_on_the_other_platform() {
        let mut settings = stored(UNKNOWN);
        assert_eq!(
            shortcut(ShortcutId::OpenRecent, Some("Alt+Shift+3"), false)
                .apply_to(&mut settings, Platform::Windows),
            Ok(())
        );
        assert_eq!(
            settings.shortcuts.open_recent.win.as_deref(),
            Some("Alt+Shift+3")
        );
        assert_eq!(settings.shortcuts.open_recent.mac, None);
    }

    fn changed() -> Settings {
        let mut settings = stored(UNKNOWN);
        for (patch, platform) in [
            (
                shortcut(ShortcutId::CaptureArea, Some("Cmd+Shift+6"), true),
                Platform::MacOs,
            ),
            (
                shortcut(ShortcutId::CaptureArea, None, false),
                Platform::Windows,
            ),
            (
                shortcut(ShortcutId::OpenRecent, Some("Win+E"), true),
                Platform::Windows,
            ),
            (tool_key(ToolKey::Arrow, "1"), Platform::MacOs),
        ] {
            patch.apply_to(&mut settings, platform).unwrap();
        }
        settings
    }

    #[test]
    fn reset_restores_both_platforms_and_the_tool_keys_and_keeps_unknown_keys() {
        for platform in [Platform::MacOs, Platform::Windows] {
            let mut settings = changed();
            assert_ne!(settings.shortcuts, Shortcuts::defaults());
            SettingsPatch::ResetShortcuts
                .apply_to(&mut settings, platform)
                .unwrap();
            assert_eq!(settings.shortcuts, Shortcuts::defaults());
            assert_eq!(encoded(&settings), encoded(&stored(UNKNOWN)));
        }
    }

    #[test]
    fn restore_brings_back_what_a_reset_took_away() {
        let before = changed();
        let mut settings = before.clone();
        SettingsPatch::ResetShortcuts
            .apply_to(&mut settings, Platform::MacOs)
            .unwrap();
        SettingsPatch::RestoreShortcuts(Box::new(before.shortcuts.clone()))
            .apply_to(&mut settings, Platform::MacOs)
            .unwrap();
        assert_eq!(settings, before);
    }

    #[test]
    fn restore_is_checked_like_any_other_input() {
        let with_shortcuts = |change: fn(&mut Shortcuts)| {
            let mut shortcuts = Shortcuts::defaults();
            change(&mut shortcuts);
            shortcuts
        };
        let table = [
            (
                with_shortcuts(|s| s.open_recent.mac = Some("Shift+D".to_owned())),
                SettingsError::ShortcutNeedsModifier,
            ),
            (
                with_shortcuts(|s| s.open_recent.win = Some("Ctrl+Shift+D".to_owned())),
                SettingsError::ShortcutDuplicate(ShortcutId::OpenRecent),
            ),
            (
                with_shortcuts(|s| s.open_recent.win = Some("nonsense".to_owned())),
                invalid("shortcuts", "not a key combination"),
            ),
            (
                with_shortcuts(|s| s.tools.rect = '+'),
                SettingsError::ToolKeyInvalid,
            ),
            (
                with_shortcuts(|s| s.tools.rect = 'A'),
                SettingsError::ToolKeyDuplicate(ToolKey::Rect),
            ),
            (
                with_shortcuts(|s| {
                    s.tools.line = 'q';
                    s.tools.crop = 'q';
                }),
                SettingsError::ToolKeyDuplicate(ToolKey::Line),
            ),
        ];
        for (shortcuts, expected) in table {
            let mut settings = changed();
            assert_eq!(
                SettingsPatch::RestoreShortcuts(Box::new(shortcuts))
                    .apply_to(&mut settings, Platform::MacOs),
                Err(expected)
            );
            assert_eq!(settings, changed());
        }
    }

    #[test]
    fn restore_keeps_the_spelling_of_a_combination_and_raises_tool_keys() {
        let mut settings = changed();
        let mut shortcuts = Shortcuts::defaults();
        shortcuts.open_recent.mac = Some("shift+command+x".to_owned());
        shortcuts.tools = ToolKeys {
            rect: 'q',
            ..shortcuts.tools
        };
        SettingsPatch::RestoreShortcuts(Box::new(shortcuts))
            .apply_to(&mut settings, Platform::MacOs)
            .unwrap();
        assert_eq!(
            settings.shortcuts.open_recent.mac.as_deref(),
            Some("shift+command+x")
        );
        assert_eq!(settings.shortcuts.tools.rect, 'Q');
    }
}
