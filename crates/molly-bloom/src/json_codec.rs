//! Document encode, decode and schema check, ported from `src/Contracts/JsonDocument.php`.
//!
//! The text goes through `molly-phpjson`, the port of PHP's own `json_decode` and `json_encode`,
//! so the number formats, the depth limit and the error messages are PHP's. Callers work with
//! `serde_json` values: a PHP list is a JSON array and any other PHP array a JSON object.

use molly_phpjson::{
    Array, ErrorCode, Key, Options, Value as Php, decode_error_code, key_from_str,
};
use serde_json::{Map, Number, Value};

/// The `$depth` that `json_decode` and `json_encode` use by default.
const DEPTH: usize = 512;

/// `JsonDocument::decode`: parse `json` as `json_decode($json, true, flags: JSON_THROW_ON_ERROR)`
/// does and require a JSON object.
/// - Text PHP refuses gives `Err` with PHP's `json_last_error_msg()`, such as `"Syntax error"`
///   for `""` or trailing text, or `"Maximum stack depth exceeded"` past 512 levels.
/// - A scalar, a JSON array, or an object that PHP treats as a list (the empty object `{}` and
///   objects whose keys are exactly "0", "1", ... in order) gives
///   `Err("CONTRACT_JSON_INVALID: A contract document must be a JSON object.")`.
/// - Leading and trailing whitespace is allowed. For a repeated key the last value wins, at the
///   position of the first.
/// - `-0` is the integer 0, as in PHP. A number past the range of a float, which PHP reads as
///   `INF`, is kept as the largest finite float of its sign: every reader in this crate refuses
///   both alike, because neither is a string, an integer, a boolean or an object.
pub fn decode(json: &str) -> Result<Value, String> {
    let decoded = molly_phpjson::decode(json, DEPTH).map_err(|_| {
        match decode_error_code(json, DEPTH) {
            ErrorCode::None => ErrorCode::Syntax,
            code => code,
        }
        .message()
        .to_owned()
    })?;

    match &decoded {
        Php::Array(array) if !array.is_list() => Ok(from_php(&decoded)),
        _ => Err("CONTRACT_JSON_INVALID: A contract document must be a JSON object.".to_owned()),
    }
}

/// `JsonDocument::requireSchema`: `data["schema"]` must be exactly the string `schema`, else
/// `Err("CONTRACT_SCHEMA_INVALID: Expected {schema}.")`.
pub fn require_schema(data: &Value, schema: &str) -> Result<(), String> {
    if data.get("schema").and_then(Value::as_str) == Some(schema) {
        return Ok(());
    }

    Err(format!("CONTRACT_SCHEMA_INVALID: Expected {schema}."))
}

/// `JsonDocument::encode`: PHP `json_encode` with `JSON_UNESCAPED_SLASHES`, so no pretty
/// printing, `/` is not escaped, and every non-ASCII character is written as `\uXXXX` in
/// lowercase hex (characters above U+FFFF as a surrogate pair). `"`, `\`, `\n`, `\r`, `\t`,
/// `\f` (0x0c) and `\b` (0x08) use their short escapes and other control characters below 0x20
/// use `\u00XX`; 0x7f is written as is.
///
/// Values are PHP values on the way out: a float prints as PHP prints it (`1e2` as `100`), and
/// an object that PHP would hold as a list prints as one, so the empty object prints as `[]`.
/// A value nested deeper than 512 levels, which `json_encode` refuses, gives the empty string;
/// a task contract is three levels deep.
pub fn encode(data: &Value) -> String {
    let options = Options {
        escape_unicode: true,
        ..Options::default()
    };

    molly_phpjson::encode(&to_php(data), options).unwrap_or_default()
}

/// A `serde_json` value as the PHP value `json_decode(.., true)` would have produced.
fn to_php(value: &Value) -> Php {
    match value {
        Value::Null => Php::Null,
        Value::Bool(flag) => Php::Bool(*flag),
        Value::Number(number) => number
            .as_i64()
            .map_or_else(|| Php::Float(number.as_f64().unwrap_or(0.0)), Php::Int),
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

/// A PHP value as `serde_json`: a list is an array, any other array an object.
fn from_php(value: &Php) -> Value {
    match value {
        Php::Null => Value::Null,
        Php::Bool(flag) => Value::Bool(*flag),
        Php::Int(number) => Value::Number(Number::from(*number)),
        Php::Float(number) => Value::Number(finite(*number)),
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

/// A float as a JSON number. `json_decode` never gives `NAN`; `INF` becomes the largest finite
/// float of its sign (see [`decode`]).
fn finite(number: f64) -> Number {
    let clamped = if number.is_finite() {
        number
    } else if number.is_sign_negative() {
        f64::MIN
    } else {
        f64::MAX
    };

    Number::from_f64(clamped).unwrap_or_else(|| Number::from(0))
}
