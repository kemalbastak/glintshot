use serde_json::Value;

use super::schema::stroke_from_name;
use super::{SETTINGS_VERSION, SettingsError};
use crate::shortcut;

pub(crate) type Migration = fn(Value) -> Result<Value, SettingsError>;

const MIGRATIONS: [Migration; SETTINGS_VERSION as usize] = [migrate_v0_to_v1, migrate_v1_to_v2];

const CLEARED_V1_DEFAULTS: [(&str, &str); 3] = [
    ("recaptureLast", "Alt+Shift+4"),
    ("captureText", "Alt+Shift+5"),
    ("pasteNextQueued", "Alt+Cmd+V"),
];

fn migrate_v0_to_v1(v: Value) -> Result<Value, SettingsError> {
    let Value::Object(mut root) = v else {
        return Err(SettingsError::Migration { from: 0 });
    };
    if let Some(Value::String(format)) = root
        .get_mut("general")
        .and_then(|g| g.get_mut("save"))
        .and_then(|s| s.get_mut("format"))
    {
        *format = format.to_ascii_lowercase();
    }
    root.insert("version".to_owned(), Value::from(1));
    Ok(Value::Object(root))
}

fn migrate_v1_to_v2(v: Value) -> Result<Value, SettingsError> {
    let Value::Object(mut root) = v else {
        return Err(SettingsError::Migration { from: 1 });
    };
    if let Some(Value::Object(shortcuts)) = root.get_mut("shortcuts") {
        shortcuts.remove("captureWindow");
        for (id, old_default) in CLEARED_V1_DEFAULTS {
            if let Some(mac) = shortcuts.get_mut(id).and_then(|pair| pair.get_mut("mac"))
                && mac.as_str().is_some_and(|raw| same_keys(raw, old_default))
            {
                *mac = Value::Null;
            }
        }
    }
    if let Some(editor) = root.get_mut("editor") {
        stroke_name_to_points(editor, "strokeWidth");
    }
    root.insert("version".to_owned(), Value::from(2));
    Ok(Value::Object(root))
}

pub(crate) fn stroke_name_to_points(owner: &mut Value, key: &str) {
    if let Some(stroke) = owner.get_mut(key)
        && let Some(points) = stroke.as_str().and_then(stroke_from_name)
    {
        *stroke = Value::from(points.get());
    }
}

fn same_keys(a: &str, b: &str) -> bool {
    matches!((shortcut::parse(a), shortcut::parse(b)), (Ok(a), Ok(b)) if a == b)
}

pub fn migrate(v: Value) -> Result<(Value, Option<u32>), SettingsError> {
    migrate_with(v, &MIGRATIONS)
}

pub(crate) fn migrate_with(
    v: Value,
    migrations: &[Migration],
) -> Result<(Value, Option<u32>), SettingsError> {
    let Value::Object(map) = &v else {
        return Err(SettingsError::Corrupt);
    };
    let from = match map.get("version") {
        None => 0,
        Some(version) => match version.as_u64().and_then(|n| u32::try_from(n).ok()) {
            Some(n) => n,
            None => return Ok((v, None)),
        },
    };
    let steps = usize::try_from(from)
        .ok()
        .and_then(|done| migrations.get(done..))
        .unwrap_or_default();
    if steps.is_empty() {
        return Ok((v, None));
    }
    let migrated = steps.iter().try_fold(v, |value, step| step(value))?;
    Ok((migrated, Some(from)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_older_app_leaves_a_newer_file_as_it_is() {
        let file = json!({"version": 2, "shortcuts": {"recaptureLast": {"mac": null}}});
        assert_eq!(
            migrate_with(file.clone(), &[migrate_v0_to_v1]),
            Ok((file, None))
        );
    }
}
