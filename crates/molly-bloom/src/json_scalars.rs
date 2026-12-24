//! Scalar field readers, ported from `src/Contracts/JsonDocument.php`.
//!
//! `data` is a decoded JSON object (PHP: an associative array) and `key` the field name. Every
//! error is the PHP `InvalidArgumentException` message, starting `CONTRACT_FIELD_INVALID: `.

use serde_json::Value;

/// `$data[$key] ?? null`: the field, unless it is missing or null.
pub(crate) fn present<'a>(data: &'a Value, key: &str) -> Option<&'a Value> {
    data.get(key).filter(|value| !value.is_null())
}

/// `JsonDocument::string`: the field must be a non-empty JSON string. A missing field, null,
/// a number, a bool, an array or "" gives
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a non-empty string.")`.
pub fn string(data: &Value, key: &str) -> Result<String, String> {
    match present(data, key).and_then(Value::as_str) {
        Some(text) if !text.is_empty() => Ok(text.to_owned()),
        _ => Err(format!(
            "CONTRACT_FIELD_INVALID: {key} must be a non-empty string."
        )),
    }
}

/// `JsonDocument::optionalString`: `Ok(None)` when the field is missing or null; otherwise as
/// [`string`] but with `Err("CONTRACT_FIELD_INVALID: {key} must be a non-empty string or null.")`.
pub fn optional_string(data: &Value, key: &str) -> Result<Option<String>, String> {
    let Some(value) = present(data, key) else {
        return Ok(None);
    };

    match value.as_str() {
        Some(text) if !text.is_empty() => Ok(Some(text.to_owned())),
        _ => Err(format!(
            "CONTRACT_FIELD_INVALID: {key} must be a non-empty string or null."
        )),
    }
}

/// `JsonDocument::boolean`: only a JSON true or false is accepted (not 0, 1 or "true"), else
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a boolean.")`.
pub fn boolean(data: &Value, key: &str) -> Result<bool, String> {
    present(data, key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("CONTRACT_FIELD_INVALID: {key} must be a boolean."))
}

/// `JsonDocument::integer`: PHP `is_int` on the decoded value. Only JSON integers that fit in
/// an `i64` count; `5.0`, "5", true, null, a missing field and numbers too big for an `i64`
/// (PHP decodes those as floats) give `Err("CONTRACT_FIELD_INVALID: {key} must be an integer.")`.
/// An integer outside `min..=max` gives
/// `Err("CONTRACT_FIELD_INVALID: {key} must be between {min} and {max}.")`.
pub fn integer(data: &Value, key: &str, min: i64, max: i64) -> Result<i64, String> {
    let value = present(data, key)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("CONTRACT_FIELD_INVALID: {key} must be an integer."))?;

    if value < min || value > max {
        return Err(format!(
            "CONTRACT_FIELD_INVALID: {key} must be between {min} and {max}."
        ));
    }

    Ok(value)
}
