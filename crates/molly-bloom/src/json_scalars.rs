//! Scalar field readers, ported from `src/Contracts/JsonDocument.php`.
//!
//! `data` is a decoded JSON object (PHP: an associative array) and `key` the field name. Every
//! error is the PHP `InvalidArgumentException` message, starting `CONTRACT_FIELD_INVALID: `.

use serde_json::Value;

/// `JsonDocument::string`: the field must be a non-empty JSON string. A missing field, null,
/// a number, a bool, an array or "" gives
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a non-empty string.")`.
pub fn string(_data: &Value, _key: &str) -> Result<String, String> {
    todo!("MME-9515: port JsonDocument::string")
}

/// `JsonDocument::optionalString`: `Ok(None)` when the field is missing or null; otherwise as
/// [`string`] but with `Err("CONTRACT_FIELD_INVALID: {key} must be a non-empty string or null.")`.
pub fn optional_string(_data: &Value, _key: &str) -> Result<Option<String>, String> {
    todo!("MME-9515: port JsonDocument::optionalString")
}

/// `JsonDocument::boolean`: only a JSON true or false is accepted (not 0, 1 or "true"), else
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a boolean.")`.
pub fn boolean(_data: &Value, _key: &str) -> Result<bool, String> {
    todo!("MME-9515: port JsonDocument::boolean")
}

/// `JsonDocument::integer`: PHP `is_int` on the decoded value. Only JSON integers that fit in
/// an `i64` count; `5.0`, "5", true, null, a missing field and numbers too big for an `i64`
/// (PHP decodes those as floats) give `Err("CONTRACT_FIELD_INVALID: {key} must be an integer.")`.
/// An integer outside `min..=max` gives
/// `Err("CONTRACT_FIELD_INVALID: {key} must be between {min} and {max}.")`.
pub fn integer(_data: &Value, _key: &str, _min: i64, _max: i64) -> Result<i64, String> {
    todo!("MME-9515: port JsonDocument::integer")
}
