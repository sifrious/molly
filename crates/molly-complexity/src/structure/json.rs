//! PHP-compatible JSON for the evidence: `serde_json` values printed by `molly-phpjson`.

use molly_phpjson::{Array, Options, Value as PhpValue, encode, key_from_str};
use serde_json::Value;

/// Convert a `serde_json` value to the PHP value `json_decode($json, true)` would give.
pub fn to_php(value: &Value) -> PhpValue {
    match value {
        Value::Null => PhpValue::Null,
        Value::Bool(flag) => PhpValue::Bool(*flag),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => PhpValue::Int(integer),
            None => PhpValue::Float(number.as_f64().unwrap_or(0.0)),
        },
        Value::String(text) => PhpValue::Str(text.clone()),
        Value::Array(items) => {
            PhpValue::Array(Array::from_list(items.iter().map(to_php).collect()))
        }
        Value::Object(map) => {
            let mut array = Array::new();
            for (key, item) in map {
                array.set(key_from_str(key), to_php(item));
            }
            PhpValue::Array(array)
        }
    }
}

/// `json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE [| JSON_PRETTY_PRINT])`.
pub fn php_encode(value: &Value, pretty: bool) -> String {
    encode(
        &to_php(value),
        Options {
            pretty_print: pretty,
            ..Options::default()
        },
    )
    .unwrap_or_default()
}

/// `json_encode($value)` with PHP's default flags: slashes escaped as `\/` and every
/// non-ASCII character as `\uXXXX`.
pub fn php_encode_default(value: &Value) -> String {
    escape_slashes(
        &encode(
            &to_php(value),
            Options {
                escape_unicode: true,
                ..Options::default()
            },
        )
        .unwrap_or_default(),
    )
}

/// A `/` can only appear inside a JSON string, and PHP's default flags escape every one.
pub fn escape_slashes(json: &str) -> String {
    json.replace('/', "\\/")
}
