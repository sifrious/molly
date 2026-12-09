//! `json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE [| JSON_PRESERVE_ZERO_FRACTION])`.

use crate::array::{Array, Key, Value};
use crate::float;

/// The `json_encode` flags beyond the two always set (`JSON_UNESCAPED_SLASHES`,
/// `JSON_UNESCAPED_UNICODE`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// `JSON_PRESERVE_ZERO_FRACTION`: print `1.0` as `1.0` instead of `1`.
    pub preserve_zero_fraction: bool,
}

/// Why a value did not encode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    /// `INF` or `NAN`, which JSON cannot hold.
    NonFinite,
    /// Nested deeper than `json_encode`'s default depth of 512.
    Depth,
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            EncodeError::NonFinite => "Inf and NaN cannot be JSON encoded",
            EncodeError::Depth => "Maximum stack depth exceeded",
        })
    }
}

impl std::error::Error for EncodeError {}

const MAX_DEPTH: usize = 512;

/// Encode `value` the way `json_encode` does with the flags above.
///
/// An array whose keys are `0..n` in order is a JSON list, and any other array an object
/// (an empty array is `[]`).
///
/// # Errors
///
/// [`EncodeError`] for a non-finite float or a value nested deeper than 512.
pub fn encode(value: &Value, options: Options) -> Result<String, EncodeError> {
    let mut out = String::new();
    write_value(value, options, 0, &mut out)?;

    Ok(out)
}

fn write_value(
    value: &Value,
    options: Options,
    depth: usize,
    out: &mut String,
) -> Result<(), EncodeError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(number) => out.push_str(&number.to_string()),
        Value::Float(number) => {
            if !number.is_finite() {
                return Err(EncodeError::NonFinite);
            }
            out.push_str(&float::format(*number, options.preserve_zero_fraction));
        }
        Value::Str(text) => write_string(text, out),
        Value::Array(array) => write_array(array, options, depth, out)?,
    }

    Ok(())
}

fn write_array(
    array: &Array,
    options: Options,
    depth: usize,
    out: &mut String,
) -> Result<(), EncodeError> {
    if depth >= MAX_DEPTH {
        return Err(EncodeError::Depth);
    }
    let list = array.is_list();
    out.push(if list { '[' } else { '{' });
    for (index, (key, value)) in array.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        if !list {
            match key {
                Key::Int(number) => write_string(&number.to_string(), out),
                Key::Str(text) => write_string(text, out),
            }
            out.push(':');
        }
        write_value(value, options, depth + 1, out)?;
    }
    out.push(if list { ']' } else { '}' });

    Ok(())
}

/// U+2028 and U+2029 stay escaped: there is no `JSON_UNESCAPED_LINE_TERMINATORS`.
fn write_string(text: &str, out: &mut String) {
    use std::fmt::Write as _;

    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", character as u32);
            }
            character if (character as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", character as u32);
            }
            character => out.push(character),
        }
    }
    out.push('"');
}
