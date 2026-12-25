//! Conversions between `serde_json::Value` and PHP's value model in `molly-phpjson`.
//!
//! Molly's seam code reads files with `json_decode($text, true)` and writes them with
//! `json_encode`. [`decode`] and [`encode`] keep those semantics: a list stays a list, an empty
//! object becomes an empty array that prints as `[]`, and a float prints as PHP prints it.

use molly_phpjson::{
    Array, Key, Options, Value as Php, decode as php_decode, encode as php_encode, key_from_str,
};
use serde_json::{Map, Number, Value};

/// A `serde_json` value as the PHP array or scalar `json_decode(.., true)` would have produced.
#[must_use]
pub fn to_php(value: &Value) -> Php {
    match value {
        Value::Null => Php::Null,
        Value::Bool(flag) => Php::Bool(*flag),
        Value::Number(number) => number
            .as_i64()
            .map(Php::Int)
            .unwrap_or_else(|| Php::Float(number.as_f64().unwrap_or(0.0))),
        Value::String(text) => Php::Str(text.clone()),
        Value::Array(items) => Php::Array(Array::from_list(items.iter().map(to_php).collect())),
        Value::Object(map) => {
            let mut array = Array::new();
            for (key, item) in map {
                array.set(key_from_str(key), to_php(item));
            }
            Php::Array(array)
        }
    }
}

/// A PHP value as `serde_json`: a list is an array, any other array is an object.
#[must_use]
pub fn from_php(value: &Php) -> Value {
    match value {
        Php::Null => Value::Null,
        Php::Bool(flag) => Value::Bool(*flag),
        Php::Int(number) => Value::Number(Number::from(*number)),
        Php::Float(number) => Number::from_f64(*number).map_or(Value::Null, Value::Number),
        Php::Str(text) => Value::String(text.clone()),
        Php::Array(array) if array.is_list() => {
            Value::Array(array.iter().map(|(_, item)| from_php(item)).collect())
        }
        Php::Array(array) => {
            let mut map = Map::new();
            for (key, item) in array.iter() {
                let name = match key {
                    Key::Int(number) => number.to_string(),
                    Key::Str(text) => text.clone(),
                };
                map.insert(name, from_php(item));
            }
            Value::Object(map)
        }
    }
}

/// `json_decode($text, true, $depth)`, or `None` for text PHP refuses.
#[must_use]
pub fn decode(text: &str, depth: usize) -> Option<Value> {
    php_decode(text, depth).ok().as_ref().map(from_php)
}

/// `json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION)`.
#[must_use]
pub fn encode_preserving(value: &Value) -> Option<String> {
    php_encode(
        &to_php(value),
        Options {
            preserve_zero_fraction: true,
            ..Options::default()
        },
    )
    .ok()
}

/// `json_encode($value, JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE)`: what
/// `WritesJson::writeJson` prints. Non-ASCII text is written as `\uXXXX`.
#[must_use]
pub fn encode_cli(value: &Value) -> Option<String> {
    php_encode(
        &to_php(value),
        Options {
            escape_unicode: true,
            ..Options::default()
        },
    )
    .ok()
}

/// The sort `PackFiles::ordered` applies: `ksort(SORT_STRING)` on every map, lists untouched.
#[must_use]
pub fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            Value::Object(
                keys.into_iter()
                    .map(|key| (key.clone(), sorted(&map[key.as_str()])))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}
