//! Saved step records of older versions, moved to the current one.
//!
//! Version 0 is a record as `Entry::Handoff` keeps it in a run: `{"step": ..., fields}`, with
//! no `schema_version`. Version 1 keeps the fields under `record`:
//! `{"step": ..., "schema_version": 1, "record": {fields}}`.

use super::check::found;
use super::{ErrorKind, FieldError, SCHEMA_VERSION, StepOutput, read};
use serde_json::{Map, Value};

/// Moves a saved step record to the current version, as JSON.
///
/// # Errors
/// When the record is not an object, or names a `schema_version` that this build does not
/// read, such as one from a newer build.
pub fn upgrade_step_record(saved: Value) -> Result<Value, Vec<FieldError>> {
    let Value::Object(mut fields) = saved else {
        let message = format!("invalid type: {}, expected an object", found(&saved));
        return Err(vec![FieldError {
            path: String::new(),
            kind: ErrorKind::InvalidType,
            message,
            suggestion: None,
            allowed_values: Vec::new(),
        }]);
    };
    let Some(version) = fields.get("schema_version") else {
        let mut upgraded = Map::new();
        if let Some(step) = fields.remove("step") {
            upgraded.insert("step".to_owned(), step);
        }
        upgraded.insert("schema_version".to_owned(), SCHEMA_VERSION.into());
        upgraded.insert("record".to_owned(), Value::Object(fields));
        return Ok(Value::Object(upgraded));
    };
    if version.as_u64() == Some(u64::from(SCHEMA_VERSION)) {
        return Ok(Value::Object(fields));
    }
    let (kind, message) = match version.as_u64() {
        Some(found) => (
            ErrorKind::UnsupportedVersion,
            format!("schema_version {found} is not supported"),
        ),
        None => (
            ErrorKind::InvalidType,
            format!("invalid type: {}, expected an integer", found(version)),
        ),
    };
    Err(vec![FieldError {
        path: "schema_version".to_owned(),
        kind,
        message,
        suggestion: None,
        allowed_values: vec![SCHEMA_VERSION.to_string()],
    }])
}

/// Reads a saved step record of any version this build knows.
///
/// # Errors
/// Every field of the upgraded record that the current schema refuses.
pub fn read_step_record(saved: Value) -> Result<StepOutput, Vec<FieldError>> {
    read(&upgrade_step_record(saved)?)
}
