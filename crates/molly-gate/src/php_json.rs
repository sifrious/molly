//! `json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)` for a
//! `serde_json::Value`, through `molly-phpjson`, so documents ported from PHP have its bytes.

use molly_phpjson::{Array, Options, Value as Php, encode, key_from_str};
use serde_json::Value;

fn to_php(value: &Value) -> Php {
    match value {
        Value::Null => Php::Null,
        Value::Bool(flag) => Php::Bool(*flag),
        Value::Number(number) => match number.as_i64() {
            Some(int) => Php::Int(int),
            None => Php::Float(number.as_f64().unwrap_or(0.0)),
        },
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

/// The PHP bytes of `value`. Molly's gate documents hold no float, so this cannot fail.
pub fn php_json(value: &Value) -> String {
    encode(&to_php(value), Options::default()).expect("gate documents are finite and shallow")
}
