use serde_json::{Map, Value};

use super::{Extras, LanguagePref, Settings, SettingsError, ShortcutPair};

fn object(extras: &Extras, path: &str, known: Vec<(&str, Value)>) -> Value {
    let mut map = extras.get(path).cloned().unwrap_or_default();
    for (key, value) in known {
        map.insert(key.to_owned(), value);
    }
    Value::Object(map)
}

fn optional(s: Option<&String>) -> Value {
    s.map_or(Value::Null, |s| Value::from(s.as_str()))
}

fn pair(extras: &Extras, path: &str, p: &ShortcutPair) -> Value {
    object(
        extras,
        path,
        vec![
            ("mac", optional(p.mac.as_ref())),
            ("win", optional(p.win.as_ref())),
        ],
    )
}

fn key(c: char) -> Value {
    Value::from(c.to_string())
}

pub(crate) fn to_value(s: &Settings) -> Result<Value, SettingsError> {
    let x = &s.extras;
    let g = &s.general;
    let folder = g.save.folder.to_str().ok_or(SettingsError::Invalid {
        field: "general.save.folder",
        reason: "not valid UTF-8",
    })?;
    let language = match &g.language {
        LanguagePref::System => "system",
        LanguagePref::Tag(tag) => tag.as_str(),
    };
    let general = object(
        x,
        "general",
        vec![
            ("language", Value::from(language)),
            ("launchAtLogin", Value::from(g.launch_at_login)),
            (
                "afterCapture",
                object(
                    x,
                    "general.afterCapture",
                    vec![
                        (
                            "copyToClipboard",
                            Value::from(g.after_capture.copy_to_clipboard),
                        ),
                        (
                            "showQuickCard",
                            Value::from(g.after_capture.show_quick_card),
                        ),
                        ("playSound", Value::from(g.after_capture.play_sound)),
                        ("shutterEffect", Value::from(g.after_capture.shutter_effect)),
                    ],
                ),
            ),
            (
                "save",
                object(
                    x,
                    "general.save",
                    vec![
                        ("folder", Value::from(folder)),
                        ("format", Value::from(g.save.format.extension())),
                        (
                            "filenamePattern",
                            Value::from(g.save.filename_pattern.as_str()),
                        ),
                    ],
                ),
            ),
        ],
    );

    let sc = &s.shortcuts;
    let t = &sc.tools;
    let shortcuts = object(
        x,
        "shortcuts",
        vec![
            (
                "captureArea",
                pair(x, "shortcuts.captureArea", &sc.capture_area),
            ),
            (
                "captureFull",
                pair(x, "shortcuts.captureFull", &sc.capture_full),
            ),
            (
                "recaptureLast",
                pair(x, "shortcuts.recaptureLast", &sc.recapture_last),
            ),
            (
                "captureText",
                pair(x, "shortcuts.captureText", &sc.capture_text),
            ),
            (
                "clipboardHistory",
                pair(x, "shortcuts.clipboardHistory", &sc.clipboard_history),
            ),
            (
                "openRecent",
                pair(x, "shortcuts.openRecent", &sc.open_recent),
            ),
            (
                "pasteNextQueued",
                pair(x, "shortcuts.pasteNextQueued", &sc.paste_next_queued),
            ),
            (
                "tools",
                object(
                    x,
                    "shortcuts.tools",
                    vec![
                        ("arrow", key(t.arrow)),
                        ("rect", key(t.rect)),
                        ("ellipse", key(t.ellipse)),
                        ("line", key(t.line)),
                        ("pen", key(t.pen)),
                        ("text", key(t.text)),
                        ("mosaic", key(t.mosaic)),
                        ("highlight", key(t.highlight)),
                        ("step", key(t.step)),
                        ("crop", key(t.crop)),
                        ("select", key(t.select)),
                        ("image", key(t.image)),
                    ],
                ),
            ),
        ],
    );

    let e = &s.editor;
    let editor = object(
        x,
        "editor",
        vec![
            ("defaultColor", Value::from(e.default_color.as_str())),
            ("strokeWidth", Value::from(e.stroke_width.as_str())),
            ("fontSizePt", Value::from(e.font_size_pt)),
            ("arrowStyle", Value::from(e.arrow_style.as_str())),
            (
                "mosaic",
                object(
                    x,
                    "editor.mosaic",
                    vec![
                        ("mode", Value::from(e.mosaic_mode.as_str())),
                        ("intensity", Value::from(e.mosaic_intensity)),
                    ],
                ),
            ),
            ("rememberLastTool", Value::from(e.remember_last_tool)),
            ("closeAfterSave", Value::from(e.close_after_save)),
            ("saveRetina2x", Value::from(e.save_retina_2x)),
        ],
    );

    let c = &s.clipboard;
    let excluded: Vec<Value> = c
        .excluded_apps
        .iter()
        .map(|app| {
            let mut map: Map<String, Value> = app.extras.clone();
            map.insert("id".to_owned(), Value::from(app.id.as_str()));
            map.insert("name".to_owned(), Value::from(app.name.as_str()));
            Value::Object(map)
        })
        .collect();
    let clipboard = object(
        x,
        "clipboard",
        vec![
            ("enabled", Value::from(c.enabled)),
            (
                "retentionDays",
                c.retention_days.map_or(Value::Null, Value::from),
            ),
            (
                "shelf",
                object(
                    x,
                    "clipboard.shelf",
                    vec![
                        ("position", Value::from(c.shelf_position.as_str())),
                        ("horizontalHeight", Value::from(c.horizontal_height)),
                        ("verticalWidth", Value::from(c.vertical_width)),
                    ],
                ),
            ),
            (
                "types",
                object(
                    x,
                    "clipboard.types",
                    vec![
                        ("text", Value::from(c.types.text)),
                        ("image", Value::from(c.types.image)),
                        ("link", Value::from(c.types.link)),
                        ("file", Value::from(c.types.file)),
                        ("color", Value::from(c.types.color)),
                    ],
                ),
            ),
            ("ocrImages", Value::from(c.ocr_images)),
            ("copySound", Value::from(c.copy_sound)),
            ("maskSensitive", Value::from(c.mask_sensitive)),
            (
                "skipPasswordManagers",
                Value::from(c.skip_password_managers),
            ),
            ("excludedApps", Value::Array(excluded)),
        ],
    );

    let updates = object(
        x,
        "updates",
        vec![
            ("autoCheck", Value::from(s.updates.auto_check)),
            ("autoDownload", Value::from(s.updates.auto_download)),
        ],
    );

    Ok(object(
        x,
        "",
        vec![
            ("version", Value::from(s.version)),
            ("general", general),
            ("shortcuts", shortcuts),
            ("editor", editor),
            ("clipboard", clipboard),
            ("updates", updates),
        ],
    ))
}

pub fn encode(s: &Settings) -> Result<Vec<u8>, SettingsError> {
    let mut bytes =
        serde_json::to_vec_pretty(&to_value(s)?).map_err(|_| SettingsError::Invalid {
            field: "settings",
            reason: "not serializable",
        })?;
    bytes.push(b'\n');
    Ok(bytes)
}
