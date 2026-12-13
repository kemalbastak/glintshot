use serde_json::Value;

use super::STATE_VERSION;
use crate::settings::SettingsError;

pub const STATE_MIGRATIONS: [fn(Value) -> Result<Value, SettingsError>; STATE_VERSION as usize] =
    [migrate_v0_to_v1, migrate_v1_to_v2, migrate_v2_to_v3];

fn migrate_v0_to_v1(state: Value) -> Result<Value, SettingsError> {
    raise_version(state, 0)
}

fn migrate_v1_to_v2(state: Value) -> Result<Value, SettingsError> {
    raise_version(state, 1)
}

fn migrate_v2_to_v3(state: Value) -> Result<Value, SettingsError> {
    raise_version(state, 2)
}

fn raise_version(state: Value, from: u32) -> Result<Value, SettingsError> {
    let Value::Object(mut root) = state else {
        return Err(SettingsError::Migration { from });
    };
    root.insert("version".to_owned(), Value::from(from + 1));
    Ok(Value::Object(root))
}
