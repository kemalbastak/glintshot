use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::schema::{format_from_name, is_language_tag, is_valid_folder};
use super::{
    AfterCapture, ArrowStyle, ClipboardSettings, ClipboardTypes, Editor, ExcludedApp, Extras,
    General, HexColor, LanguagePref, LoadReport, MosaicMode, Platform, SETTINGS_VERSION,
    SaveSettings, Settings, SettingsError, SettingsWarning, ShelfPosition, ShortcutPair, Shortcuts,
    StrokePt, ToolKeys, Updates, WarningReason, migrate,
};
use crate::filename::validate_pattern;
use crate::shortcut;

pub(crate) const MAX_EXCLUDED_APPS: usize = 500;
pub(crate) const MAX_APP_ID_CHARS: usize = 512;
pub(crate) const MAX_APP_NAME_CHARS: usize = 256;
pub(crate) const RETENTION_DAYS: RangeInclusive<u32> = 1..=3650;

type Parsed<T> = Result<T, WarningReason>;

pub(crate) struct Obj {
    pub(crate) path: &'static str,
    pub(crate) map: Map<String, Value>,
}

impl Obj {
    pub(crate) fn root(map: Map<String, Value>) -> Self {
        Self { path: "", map }
    }
}

#[derive(Default)]
pub(crate) struct Reader {
    pub(crate) warnings: Vec<SettingsWarning>,
    pub(crate) extras: Extras,
}

fn join(obj_path: &str, key: &str) -> String {
    if obj_path.is_empty() {
        key.to_owned()
    } else {
        format!("{obj_path}.{key}")
    }
}

impl Reader {
    pub(crate) fn warn_at(&mut self, path: String, reason: WarningReason) {
        self.warnings.push(SettingsWarning { path, reason });
    }

    pub(crate) fn child(&mut self, parent: &mut Obj, key: &str, path: &'static str) -> Obj {
        let map = match parent.map.remove(key) {
            None => Map::new(),
            Some(Value::Object(map)) => map,
            Some(_) => {
                self.warn_at(join(parent.path, key), WarningReason::WrongType);
                Map::new()
            }
        };
        Obj { path, map }
    }

    pub(crate) fn finish(&mut self, obj: Obj) {
        self.extras.insert(obj.path, obj.map);
    }

    pub(crate) fn field<T>(
        &mut self,
        obj: &mut Obj,
        key: &str,
        default: T,
        parse: impl FnOnce(Value) -> Parsed<T>,
    ) -> T {
        match obj.map.remove(key).map(parse) {
            None => default,
            Some(Ok(value)) => value,
            Some(Err(reason)) => {
                self.warn_at(join(obj.path, key), reason);
                default
            }
        }
    }

    fn pair(
        &mut self,
        parent: &mut Obj,
        key: &str,
        path: &'static str,
        default: ShortcutPair,
    ) -> ShortcutPair {
        let mut obj = self.child(parent, key, path);
        let pair = ShortcutPair {
            mac: self.field(&mut obj, "mac", default.mac, accelerator),
            win: self.field(&mut obj, "win", default.win, accelerator),
        };
        self.finish(obj);
        pair
    }

    fn excluded_apps(&mut self, obj: &mut Obj, default: Vec<ExcludedApp>) -> Vec<ExcludedApp> {
        let items = match obj.map.remove("excludedApps") {
            None => return default,
            Some(Value::Array(items)) => items,
            Some(_) => {
                self.warn_at(join(obj.path, "excludedApps"), WarningReason::WrongType);
                return default;
            }
        };
        let total = items.len();
        let mut apps = Vec::with_capacity(total.min(MAX_EXCLUDED_APPS));
        for (index, item) in items.into_iter().take(MAX_EXCLUDED_APPS).enumerate() {
            match excluded_app(item) {
                Some(app) => apps.push(app),
                None => self.warn_at(
                    format!("clipboard.excludedApps[{index}]"),
                    WarningReason::DroppedEntry,
                ),
            }
        }
        if total > MAX_EXCLUDED_APPS {
            self.warn_at(
                "clipboard.excludedApps".to_owned(),
                WarningReason::DroppedEntry,
            );
        }
        apps
    }
}

pub(crate) fn boolean(v: Value) -> Parsed<bool> {
    v.as_bool().ok_or(WarningReason::WrongType)
}

pub(crate) fn number<T>(min: T, max: T) -> impl FnOnce(Value) -> Parsed<T>
where
    T: TryFrom<u64> + PartialOrd,
{
    move |v| match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|x| T::try_from(x).ok())
            .filter(|x| *x >= min && *x <= max)
            .ok_or(WarningReason::OutOfRange),
        _ => Err(WarningReason::WrongType),
    }
}

pub(crate) fn named<T>(lookup: fn(&str) -> Option<T>) -> impl FnOnce(Value) -> Parsed<T> {
    move |v| match v {
        Value::String(s) => lookup(&s).ok_or(WarningReason::UnknownVariant),
        _ => Err(WarningReason::WrongType),
    }
}

pub(crate) fn checked_string(
    check: impl FnOnce(&str) -> bool,
) -> impl FnOnce(Value) -> Parsed<String> {
    move |v| match v {
        Value::String(s) if check(&s) => Ok(s),
        Value::String(_) => Err(WarningReason::OutOfRange),
        _ => Err(WarningReason::WrongType),
    }
}

pub(crate) fn color(v: Value) -> Parsed<HexColor> {
    match v {
        Value::String(s) => HexColor::parse(&s).ok_or(WarningReason::OutOfRange),
        _ => Err(WarningReason::WrongType),
    }
}

pub(crate) fn stroke(v: Value) -> Parsed<StrokePt> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(StrokePt::new)
            .ok_or(WarningReason::OutOfRange),
        _ => Err(WarningReason::WrongType),
    }
}

fn accelerator(v: Value) -> Parsed<Option<String>> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) if shortcut::parse(&s).is_ok() => Ok(Some(s)),
        Value::String(_) => Err(WarningReason::UnknownVariant),
        _ => Err(WarningReason::WrongType),
    }
}

fn tool_key(v: Value) -> Parsed<char> {
    let s = v.as_str().ok_or(WarningReason::WrongType)?;
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c @ ('A'..='Z' | '0'..='9')), None) => Ok(c),
        _ => Err(WarningReason::OutOfRange),
    }
}

fn language(v: Value) -> Parsed<LanguagePref> {
    match v {
        Value::String(s) if s == "system" => Ok(LanguagePref::System),
        Value::String(s) if is_language_tag(&s) => Ok(LanguagePref::Tag(s)),
        Value::String(_) => Err(WarningReason::OutOfRange),
        _ => Err(WarningReason::WrongType),
    }
}

fn retention(v: Value) -> Parsed<Option<u32>> {
    match v {
        Value::Null => Ok(None),
        other => number(*RETENTION_DAYS.start(), *RETENTION_DAYS.end())(other).map(Some),
    }
}

pub(super) fn fits(text: &str, max_chars: usize) -> bool {
    (1..=max_chars).contains(&text.chars().count())
}

fn string_chars(map: &mut Map<String, Value>, key: &str, max: usize) -> Option<String> {
    match map.remove(key) {
        Some(Value::String(s)) if fits(&s, max) => Some(s),
        _ => None,
    }
}

fn excluded_app(item: Value) -> Option<ExcludedApp> {
    let Value::Object(mut map) = item else {
        return None;
    };
    let id = string_chars(&mut map, "id", MAX_APP_ID_CHARS)?;
    let name = string_chars(&mut map, "name", MAX_APP_NAME_CHARS)?;
    let mut app = ExcludedApp::new(id, name);
    app.extras = map;
    Some(app)
}

fn general(r: &mut Reader, root: &mut Obj, d: General, platform: Platform) -> General {
    let mut obj = r.child(root, "general", "general");
    let language = r.field(&mut obj, "language", d.language, language);
    let launch_at_login = r.field(&mut obj, "launchAtLogin", d.launch_at_login, boolean);

    let mut after = r.child(&mut obj, "afterCapture", "general.afterCapture");
    let da = d.after_capture;
    let after_capture = AfterCapture {
        copy_to_clipboard: r.field(&mut after, "copyToClipboard", da.copy_to_clipboard, boolean),
        show_quick_card: r.field(&mut after, "showQuickCard", da.show_quick_card, boolean),
        play_sound: r.field(&mut after, "playSound", da.play_sound, boolean),
        shutter_effect: r.field(&mut after, "shutterEffect", da.shutter_effect, boolean),
    };
    r.finish(after);

    let mut save = r.child(&mut obj, "save", "general.save");
    let ds = d.save;
    let folder = r.field(&mut save, "folder", ds.folder, |v| {
        checked_string(|s| is_valid_folder(platform, s))(v).map(PathBuf::from)
    });
    let format = r.field(&mut save, "format", ds.format, named(format_from_name));
    let filename_pattern = r.field(
        &mut save,
        "filenamePattern",
        ds.filename_pattern,
        checked_string(|s| validate_pattern(s).is_ok()),
    );
    r.finish(save);
    r.finish(obj);

    General {
        language,
        launch_at_login,
        after_capture,
        save: SaveSettings {
            folder,
            format,
            filename_pattern,
        },
    }
}

fn shortcuts(r: &mut Reader, root: &mut Obj, d: Shortcuts) -> Shortcuts {
    let mut obj = r.child(root, "shortcuts", "shortcuts");
    let capture_area = r.pair(
        &mut obj,
        "captureArea",
        "shortcuts.captureArea",
        d.capture_area,
    );
    let capture_full = r.pair(
        &mut obj,
        "captureFull",
        "shortcuts.captureFull",
        d.capture_full,
    );
    let recapture_last = r.pair(
        &mut obj,
        "recaptureLast",
        "shortcuts.recaptureLast",
        d.recapture_last,
    );
    let capture_text = r.pair(
        &mut obj,
        "captureText",
        "shortcuts.captureText",
        d.capture_text,
    );
    let clipboard_history = r.pair(
        &mut obj,
        "clipboardHistory",
        "shortcuts.clipboardHistory",
        d.clipboard_history,
    );
    let open_recent = r.pair(
        &mut obj,
        "openRecent",
        "shortcuts.openRecent",
        d.open_recent,
    );
    let paste_next_queued = r.pair(
        &mut obj,
        "pasteNextQueued",
        "shortcuts.pasteNextQueued",
        d.paste_next_queued,
    );

    let mut t = r.child(&mut obj, "tools", "shortcuts.tools");
    let dt = d.tools;
    let tools = ToolKeys {
        arrow: r.field(&mut t, "arrow", dt.arrow, tool_key),
        rect: r.field(&mut t, "rect", dt.rect, tool_key),
        ellipse: r.field(&mut t, "ellipse", dt.ellipse, tool_key),
        line: r.field(&mut t, "line", dt.line, tool_key),
        pen: r.field(&mut t, "pen", dt.pen, tool_key),
        text: r.field(&mut t, "text", dt.text, tool_key),
        mosaic: r.field(&mut t, "mosaic", dt.mosaic, tool_key),
        highlight: r.field(&mut t, "highlight", dt.highlight, tool_key),
        step: r.field(&mut t, "step", dt.step, tool_key),
        crop: r.field(&mut t, "crop", dt.crop, tool_key),
        select: r.field(&mut t, "select", dt.select, tool_key),
        image: r.field(&mut t, "image", dt.image, tool_key),
    };
    r.finish(t);
    r.finish(obj);

    Shortcuts {
        capture_area,
        capture_full,
        recapture_last,
        capture_text,
        clipboard_history,
        open_recent,
        paste_next_queued,
        tools,
    }
}

fn editor(r: &mut Reader, root: &mut Obj, d: Editor) -> Editor {
    let mut obj = r.child(root, "editor", "editor");
    let default_color = r.field(&mut obj, "defaultColor", d.default_color, color);
    let stroke_width = r.field(&mut obj, "strokeWidth", d.stroke_width, stroke);
    let font_size_pt = r.field(&mut obj, "fontSizePt", d.font_size_pt, number(8, 96));
    let arrow_style = r.field(
        &mut obj,
        "arrowStyle",
        d.arrow_style,
        named(ArrowStyle::from_name),
    );
    let mut mosaic = r.child(&mut obj, "mosaic", "editor.mosaic");
    let mosaic_mode = r.field(
        &mut mosaic,
        "mode",
        d.mosaic_mode,
        named(MosaicMode::from_name),
    );
    let mosaic_intensity = r.field(&mut mosaic, "intensity", d.mosaic_intensity, number(1, 10));
    r.finish(mosaic);
    let remember_last_tool = r.field(&mut obj, "rememberLastTool", d.remember_last_tool, boolean);
    let close_after_save = r.field(&mut obj, "closeAfterSave", d.close_after_save, boolean);
    let save_retina_2x = r.field(&mut obj, "saveRetina2x", d.save_retina_2x, boolean);
    r.finish(obj);

    Editor {
        default_color,
        stroke_width,
        font_size_pt,
        arrow_style,
        mosaic_mode,
        mosaic_intensity,
        remember_last_tool,
        close_after_save,
        save_retina_2x,
    }
}

fn clipboard(r: &mut Reader, root: &mut Obj, d: ClipboardSettings) -> ClipboardSettings {
    let mut obj = r.child(root, "clipboard", "clipboard");
    let enabled = r.field(&mut obj, "enabled", d.enabled, boolean);
    let retention_days = r.field(&mut obj, "retentionDays", d.retention_days, retention);

    let mut shelf = r.child(&mut obj, "shelf", "clipboard.shelf");
    let shelf_position = r.field(
        &mut shelf,
        "position",
        d.shelf_position,
        named(ShelfPosition::from_name),
    );
    let horizontal_height = r.field(
        &mut shelf,
        "horizontalHeight",
        d.horizontal_height,
        number(120, 2000),
    );
    let vertical_width = r.field(
        &mut shelf,
        "verticalWidth",
        d.vertical_width,
        number(240, 2000),
    );
    r.finish(shelf);

    let mut t = r.child(&mut obj, "types", "clipboard.types");
    let dt = d.types;
    let types = ClipboardTypes {
        text: r.field(&mut t, "text", dt.text, boolean),
        image: r.field(&mut t, "image", dt.image, boolean),
        link: r.field(&mut t, "link", dt.link, boolean),
        file: r.field(&mut t, "file", dt.file, boolean),
        color: r.field(&mut t, "color", dt.color, boolean),
    };
    r.finish(t);

    let ocr_images = r.field(&mut obj, "ocrImages", d.ocr_images, boolean);
    let copy_sound = r.field(&mut obj, "copySound", d.copy_sound, boolean);
    let mask_sensitive = r.field(&mut obj, "maskSensitive", d.mask_sensitive, boolean);
    let skip_password_managers = r.field(
        &mut obj,
        "skipPasswordManagers",
        d.skip_password_managers,
        boolean,
    );
    let excluded_apps = r.excluded_apps(&mut obj, d.excluded_apps);
    r.finish(obj);

    ClipboardSettings {
        enabled,
        retention_days,
        shelf_position,
        horizontal_height,
        vertical_width,
        types,
        ocr_images,
        copy_sound,
        mask_sensitive,
        skip_password_managers,
        excluded_apps,
    }
}

fn updates(r: &mut Reader, root: &mut Obj, d: Updates) -> Updates {
    let mut obj = r.child(root, "updates", "updates");
    let auto_check = r.field(&mut obj, "autoCheck", d.auto_check, boolean);
    let auto_download = r.field(&mut obj, "autoDownload", d.auto_download, boolean);
    r.finish(obj);
    Updates {
        auto_check,
        auto_download,
    }
}

pub fn decode(
    raw: &str,
    platform: Platform,
    pictures_dir: &Path,
) -> Result<(Settings, LoadReport), SettingsError> {
    let value: Value = serde_json::from_str(raw).map_err(|_| SettingsError::Corrupt)?;
    let (value, migrated_from) = migrate(value)?;
    let Value::Object(map) = value else {
        return Err(SettingsError::Corrupt);
    };
    let d = Settings::defaults(platform, pictures_dir);
    let mut r = Reader::default();
    let mut root = Obj::root(map);

    let version = r.field(&mut root, "version", d.version, number(0, u32::MAX));
    if version > SETTINGS_VERSION {
        tracing::warn!(version, "settings_newer_version");
    }
    let general = general(&mut r, &mut root, d.general, platform);
    let shortcuts = shortcuts(&mut r, &mut root, d.shortcuts);
    let editor = editor(&mut r, &mut root, d.editor);
    let clipboard = clipboard(&mut r, &mut root, d.clipboard);
    let updates = updates(&mut r, &mut root, d.updates);
    r.finish(root);

    let settings = Settings {
        version,
        general,
        shortcuts,
        editor,
        clipboard,
        updates,
        extras: r.extras,
    };
    let report = LoadReport {
        warnings: r.warnings,
        migrated_from,
        ..LoadReport::default()
    };
    Ok((settings, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac(raw: &str) -> (Settings, LoadReport) {
        decode(raw, Platform::MacOs, Path::new("/p")).unwrap()
    }

    fn warnings(raw: &str) -> Vec<(String, WarningReason)> {
        mac(raw)
            .1
            .warnings
            .into_iter()
            .map(|w| (w.path, w.reason))
            .collect()
    }

    #[test]
    fn non_object_or_unparseable_is_corrupt() {
        for raw in ["[]", "\"x\"", "{", "", "null", "1"] {
            assert_eq!(
                decode(raw, Platform::MacOs, Path::new("/p")),
                Err(SettingsError::Corrupt),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn empty_object_is_v0_with_defaults() {
        let (settings, report) = mac("{}");
        assert_eq!(
            settings,
            Settings::defaults(Platform::MacOs, Path::new("/p"))
        );
        assert_eq!(report.migrated_from, Some(0));
        assert!(report.warnings.is_empty());
    }

    #[test]
    fn folder_rules_follow_platform() {
        let folder = |platform, path: &str| {
            let raw = serde_json::json!({"version": 1, "general": {"save": {"folder": path}}});
            let (s, r) = decode(&raw.to_string(), platform, Path::new("/p")).unwrap();
            (s.general.save.folder == Path::new(path), r.warnings.len())
        };
        assert_eq!(folder(Platform::Windows, r"C:\Shots"), (true, 0));
        assert_eq!(folder(Platform::Windows, "d:/Shots"), (true, 0));
        assert_eq!(folder(Platform::Windows, r"\\server\share"), (true, 0));
        assert_eq!(folder(Platform::Windows, "/Users/x"), (false, 1));
        assert_eq!(folder(Platform::Windows, "C:"), (false, 1));
        assert_eq!(folder(Platform::MacOs, r"C:\Shots"), (false, 1));
        assert_eq!(folder(Platform::MacOs, "/Users/x"), (true, 0));
        assert_eq!(
            folder(Platform::MacOs, &format!("/{}", "a".repeat(1023))),
            (true, 0)
        );
        assert_eq!(
            folder(Platform::MacOs, &format!("/{}", "a".repeat(1024))),
            (false, 1)
        );
        assert_eq!(folder(Platform::MacOs, "/a\u{0}b"), (false, 1));
    }

    #[test]
    fn language_tags_follow_bcp47_shape() {
        let lang = |tag: &str| {
            let raw = serde_json::json!({"version": 1, "general": {"language": tag}});
            mac(&raw.to_string()).0.general.language
        };
        for tag in ["en", "tr", "en-GB", "zh-Hant-TW", "fil", "sr-Latn-RS-x1"] {
            assert_eq!(lang(tag), LanguagePref::Tag(tag.to_owned()), "{tag}");
        }
        assert_eq!(lang("system"), LanguagePref::System);
        for tag in [
            "e",
            "engl",
            "en-a",
            "en-GB-aa-bb-cc",
            "en_GB",
            "en-toolongsub",
            "1n",
        ] {
            assert_eq!(lang(tag), LanguagePref::System, "{tag}");
        }
    }

    #[test]
    fn number_rules() {
        assert_eq!(
            warnings(r#"{"version":1,"editor":{"fontSizePt":"18"}}"#),
            [("editor.fontSizePt".to_owned(), WarningReason::WrongType)]
        );
        for bad in ["-1", "18.5", "7", "97", "1e3"] {
            assert_eq!(
                warnings(&format!(
                    r#"{{"version":1,"editor":{{"fontSizePt":{bad}}}}}"#
                )),
                [("editor.fontSizePt".to_owned(), WarningReason::OutOfRange)],
                "{bad}"
            );
        }
        let (s, _) =
            mac(r#"{"version":1,"editor":{"fontSizePt":96},"clipboard":{"retentionDays":3650}}"#);
        assert_eq!(s.editor.font_size_pt, 96);
        assert_eq!(s.clipboard.retention_days, Some(3650));
    }

    #[test]
    fn color_normalized_uppercase() {
        let (s, _) = mac(r##"{"version":1,"editor":{"defaultColor":"#a1b2c3"}}"##);
        assert_eq!(s.editor.default_color.as_str(), "#A1B2C3");
        assert_eq!(
            warnings(r##"{"version":1,"editor":{"defaultColor":"#a1b2c"}}"##),
            [("editor.defaultColor".to_owned(), WarningReason::OutOfRange)]
        );
    }

    #[test]
    fn excluded_apps_capped() {
        let apps: Vec<Value> = (0..MAX_EXCLUDED_APPS + 100)
            .map(|i| serde_json::json!({"id": format!("app{i}"), "name": "A"}))
            .collect();
        let raw = serde_json::json!({"version": 1, "clipboard": {"excludedApps": apps}});
        let (s, r) = mac(&raw.to_string());
        assert_eq!(s.clipboard.excluded_apps.len(), MAX_EXCLUDED_APPS);
        assert_eq!(
            r.warnings,
            [SettingsWarning {
                path: "clipboard.excludedApps".to_owned(),
                reason: WarningReason::DroppedEntry
            }]
        );
        let long = serde_json::json!({"version": 1, "clipboard": {"excludedApps": [
            {"id": "a".repeat(512), "name": "n".repeat(256)},
            {"id": "a".repeat(513), "name": "n"},
            {"id": "a", "name": "n".repeat(257)},
        ]}});
        assert_eq!(mac(&long.to_string()).0.clipboard.excluded_apps.len(), 1);
    }

    #[test]
    fn wrong_typed_version_falls_back_to_current() {
        assert_eq!(
            warnings(r#"{"version":"1"}"#),
            [("version".to_owned(), WarningReason::WrongType)]
        );
        assert_eq!(mac(r#"{"version":"1"}"#).0.version, SETTINGS_VERSION);
    }
}
