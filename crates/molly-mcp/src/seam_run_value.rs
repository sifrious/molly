//! PHP value helpers for the saved-revision code: lookups that behave like `??`, the failure type
//! that separates a PHP exception from a state Rust refuses to answer, and the conversion of a PHP
//! array to the JSON value the server prints.

use molly_phpjson::{Array, Key, Value, key_from_str};
use serde_json::{Map, Number, Value as Json};

use crate::seam_error::SeamFailure;

/// Why a saved-revision read stopped.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// The error PHP reports as a `SeamError` (`PLAN_REVISION_STALE` for an unknown revision).
    Seam(Box<SeamFailure>),
    /// PHP would answer, but Rust cannot do it with the same bytes. The reason names the gap.
    Closed(String),
}

impl Failure {
    pub fn closed(reason: impl Into<String>) -> Self {
        Self::Closed(reason.into())
    }

    /// The error a tool reports. A closed state becomes `SEAM_OPERATION_UNAVAILABLE`.
    pub fn into_seam(self, operation: &str) -> SeamFailure {
        match self {
            Self::Seam(failure) => *failure,
            Self::Closed(reason) => SeamFailure::unavailable(operation, &reason),
        }
    }
}

impl From<SeamFailure> for Failure {
    fn from(failure: SeamFailure) -> Self {
        Self::Seam(Box::new(failure))
    }
}

/// `$value[$key]` when `value` is an array that has the key.
pub fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Array(array) => array.get(&key_from_str(key)),
        _ => None,
    }
}

/// `$value[$a][$b]... ?? null`: absent, null and non-array steps all give `None`.
pub fn at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut current = value;
    for key in path {
        current = get(current, key)?;
    }
    (!matches!(current, Value::Null)).then_some(current)
}

/// The text of a string value.
pub fn text(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::Str(text)) => Some(text),
        _ => None,
    }
}

/// `($value[$key] ?? null) === 'text'`.
pub fn is_text(value: &Value, path: &[&str], expected: &str) -> bool {
    text(at(value, path)) == Some(expected)
}

pub fn string(text: &str) -> Value {
    Value::Str(text.to_owned())
}

pub fn list(items: Vec<Value>) -> Value {
    Value::Array(Array::from_list(items))
}

/// `$array += [$key => $value]`: adds the key only when it is absent.
pub fn add_if_absent(array: &mut Array, key: &str, value: Value) {
    let key = key_from_str(key);
    if array.get(&key).is_none() {
        array.set(key, value);
    }
}

/// `hash('sha256', $bytes)`.
pub fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// `PackFiles::canonical`.
pub fn canonical(value: &Value) -> Result<String, Failure> {
    molly_seams::canonical_json(value)
        .map_err(|error| Failure::closed(format!("PHP would raise a JSON error here ({error}).")))
}

/// Floats that PHP and Rust print differently (an exponent form) are refused, not guessed.
fn float_json(number: f64) -> Result<Json, Failure> {
    let magnitude = number.abs();
    if !number.is_finite() || (magnitude != 0.0 && !(1e-4..1e15).contains(&magnitude)) {
        return Err(Failure::closed(format!(
            "the saved number {number} prints in an exponent form that PHP and Rust write differently."
        )));
    }
    Number::from_f64(number)
        .map(Json::Number)
        .ok_or_else(|| Failure::closed("a saved number is not finite."))
}

/// The JSON value of a PHP value: a list becomes an array, every other array an object, and an
/// empty array is `[]`, as `json_encode` writes it.
pub fn to_json(value: &Value) -> Result<Json, Failure> {
    Ok(match value {
        Value::Null => Json::Null,
        Value::Bool(flag) => Json::Bool(*flag),
        Value::Int(number) => Json::Number((*number).into()),
        Value::Float(number) => float_json(*number)?,
        Value::Str(text) => Json::String(text.clone()),
        Value::Array(array) if array.is_list() => Json::Array(
            array
                .iter()
                .map(|(_, item)| to_json(item))
                .collect::<Result<_, _>>()?,
        ),
        Value::Array(array) => {
            let mut map = Map::new();
            for (key, item) in array.iter() {
                let name = match key {
                    Key::Int(number) => number.to_string(),
                    Key::Str(text) => text.clone(),
                };
                map.insert(name, to_json(item)?);
            }
            Json::Object(map)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_follows_php_null_coalescing() {
        let value = molly_phpjson::decode(r#"{"a":{"b":null,"c":"x"},"d":"text"}"#, 512).unwrap();
        assert!(at(&value, &["a", "b"]).is_none());
        assert_eq!(text(at(&value, &["a", "c"])), Some("x"));
        assert!(at(&value, &["d", "e"]).is_none());
        assert!(at(&value, &["missing"]).is_none());
    }

    #[test]
    fn empty_arrays_and_lists_are_json_arrays() {
        let value =
            molly_phpjson::decode(r#"{"a":{},"b":[1,2],"c":{"0":"x","2":"y"}}"#, 512).unwrap();
        assert_eq!(
            to_json(&value).unwrap().to_string(),
            r#"{"a":[],"b":[1,2],"c":{"0":"x","2":"y"}}"#
        );
    }

    #[test]
    fn exponent_floats_are_refused() {
        assert!(float_json(0.00001).is_err());
        assert!(float_json(12.5).is_ok());
        assert!(float_json(0.0).is_ok());
    }
}
