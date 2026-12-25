//! List and object field readers, ported from `src/Contracts/JsonDocument.php`.
//!
//! PHP decodes JSON objects as associative arrays, and `array_is_list` is true for an array
//! whose keys are exactly 0, 1, 2, ... in order. So the JSON object `{"0":"a","1":"b"}` and the
//! empty object `{}` count as lists in PHP. Each function below says where that matters.
//! Errors are the PHP `InvalidArgumentException` messages.

use serde_json::{Map, Value};

use crate::json_scalars::present;

/// PHP `array_is_list` on a decoded JSON value: a JSON array, or an object whose keys are
/// exactly "0", "1", "2", ... in order (including the empty object).
pub fn is_list(value: &Value) -> bool {
    match value {
        Value::Array(_) => true,
        Value::Object(map) => map
            .keys()
            .enumerate()
            .all(|(index, key)| *key == index.to_string()),
        _ => false,
    }
}

/// The items of a PHP list with their keys, or `None` when `value` is not a list.
fn list_items(value: &Value) -> Option<Vec<&Value>> {
    if !is_list(value) {
        return None;
    }

    Some(match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    })
}

/// Whether PHP holds `value` as an array that is not a list: a JSON object such as `{"a":1}`.
fn is_php_object(value: &Value) -> bool {
    value.is_object() && !is_list(value)
}

/// `JsonDocument::stringList`: the field must be a list whose items are all non-empty strings.
/// A missing, null or non-list field (including a non-sequential object) gives
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a list of strings.")`. The empty list is fine.
/// The first bad item gives `Err("CONTRACT_FIELD_INVALID: {key}[{index}] must be a non-empty string.")`,
/// where index is the PHP array key (so for `{"0":"a","1":1}` it is 1).
pub fn string_list(data: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = present(data, key)
        .and_then(list_items)
        .ok_or_else(|| format!("CONTRACT_FIELD_INVALID: {key} must be a list of strings."))?;

    items
        .into_iter()
        .enumerate()
        .map(|(index, item)| match item.as_str() {
            Some(text) if !text.is_empty() => Ok(text.to_owned()),
            _ => Err(format!(
                "CONTRACT_FIELD_INVALID: {key}[{index}] must be a non-empty string."
            )),
        })
        .collect()
}

/// `JsonDocument::objectList`: the field must be a list whose items are all objects. A missing,
/// null or non-list field gives `Err("CONTRACT_FIELD_INVALID: {key} must be a list of objects.")`.
/// An item that is not an object, or is an array or list-like object such as `{}` or `[1]`, gives
/// `Err("CONTRACT_FIELD_INVALID: {key}[{index}] must be an object.")`.
pub fn object_list(data: &Value, key: &str) -> Result<Vec<Value>, String> {
    let items = present(data, key)
        .and_then(list_items)
        .ok_or_else(|| format!("CONTRACT_FIELD_INVALID: {key} must be a list of objects."))?;

    items
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            if is_php_object(item) {
                Ok(item.clone())
            } else {
                Err(format!(
                    "CONTRACT_FIELD_INVALID: {key}[{index}] must be an object."
                ))
            }
        })
        .collect()
}

/// `JsonDocument::object`: the field must be an object. Missing, null, scalars and non-empty
/// lists (such as `["a"]` and `{"0":"a"}`) give
/// `Err("CONTRACT_FIELD_INVALID: {key} must be an object.")`. The empty array is PHP's empty
/// array too, so both `{}` and `[]` are accepted and returned as `{}`.
pub fn object(data: &Value, key: &str) -> Result<Value, String> {
    match present(data, key) {
        Some(value) if is_php_object(value) => Ok(value.clone()),
        Some(Value::Array(items)) if items.is_empty() => Ok(Value::Object(Map::new())),
        Some(Value::Object(map)) if map.is_empty() => Ok(Value::Object(Map::new())),
        _ => Err(format!("CONTRACT_FIELD_INVALID: {key} must be an object.")),
    }
}
