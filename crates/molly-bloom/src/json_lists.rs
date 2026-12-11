//! List and object field readers, ported from `src/Contracts/JsonDocument.php`.
//!
//! PHP decodes JSON objects as associative arrays, and `array_is_list` is true for an array
//! whose keys are exactly 0, 1, 2, ... in order. So the JSON object `{"0":"a","1":"b"}` and the
//! empty object `{}` count as lists in PHP. Each function below says where that matters.
//! Errors are the PHP `InvalidArgumentException` messages.

use serde_json::Value;

/// PHP `array_is_list` on a decoded JSON value: a JSON array, or an object whose keys are
/// exactly "0", "1", "2", ... in order (including the empty object).
pub fn is_list(_value: &Value) -> bool {
    todo!("MME-9515: port array_is_list over decoded JSON")
}

/// `JsonDocument::stringList`: the field must be a list whose items are all non-empty strings.
/// A missing, null or non-list field (including a non-sequential object) gives
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a list of strings.")`. The empty list is fine.
/// The first bad item gives `Err("CONTRACT_FIELD_INVALID: {key}[{index}] must be a non-empty string.")`,
/// where index is the PHP array key (so for `{"0":"a","1":1}` it is 1).
pub fn string_list(_data: &Value, _key: &str) -> Result<Vec<String>, String> {
    todo!("MME-9515: port JsonDocument::stringList")
}

/// `JsonDocument::objectList`: the field must be a list whose items are all objects. A missing,
/// null or non-list field gives `Err("CONTRACT_FIELD_INVALID: {key} must be a list of objects.")`.
/// An item that is not an object, or is an array or list-like object such as `{}` or `[1]`, gives
/// `Err("CONTRACT_FIELD_INVALID: {key}[{index}] must be an object.")`.
pub fn object_list(_data: &Value, _key: &str) -> Result<Vec<Value>, String> {
    todo!("MME-9515: port JsonDocument::objectList")
}

/// `JsonDocument::object`: the field must be an object. Missing, null, scalars and lists
/// (including `[]` and `{"0":"a"}`) give `Err("CONTRACT_FIELD_INVALID: {key} must be an object.")`.
/// The empty object `{}` is accepted and returned as `{}`.
pub fn object(_data: &Value, _key: &str) -> Result<Value, String> {
    todo!("MME-9515: port JsonDocument::object")
}
