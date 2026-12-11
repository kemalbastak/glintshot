use serde_json::Value;

use super::{SETTINGS_VERSION, SettingsError};

type Migration = fn(Value) -> Result<Value, SettingsError>;

const MIGRATIONS: [Migration; SETTINGS_VERSION as usize] = [migrate_v0_to_v1];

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

pub fn migrate(v: Value) -> Result<(Value, Option<u32>), SettingsError> {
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
    if from >= SETTINGS_VERSION {
        return Ok((v, None));
    }
    let mut value = v;
    for step in from..SETTINGS_VERSION {
        let migration = usize::try_from(step)
            .ok()
            .and_then(|i| MIGRATIONS.get(i))
            .ok_or(SettingsError::Migration { from })?;
        value = migration(value)?;
    }
    Ok((value, Some(from)))
}
