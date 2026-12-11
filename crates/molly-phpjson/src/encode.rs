//! `json_encode($value, JSON_UNESCAPED_SLASHES [| JSON_UNESCAPED_UNICODE] [| JSON_PRESERVE_ZERO_FRACTION]
//! [| JSON_PRETTY_PRINT])`.

use crate::array::{Array, Key, Value};
use crate::float;

/// The `json_encode` flags. `JSON_UNESCAPED_SLASHES` is always set; the default also sets
/// `JSON_UNESCAPED_UNICODE` and prints compactly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// `JSON_PRESERVE_ZERO_FRACTION`: print `1.0` as `1.0` instead of `1`.
    pub preserve_zero_fraction: bool,
    /// Leave out `JSON_UNESCAPED_UNICODE`: print every non-ASCII character as `\uXXXX`
    /// (a surrogate pair above U+FFFF), as PHP does by default.
    pub escape_unicode: bool,
    /// `JSON_PRETTY_PRINT`: four-space indent, `": "` after a key, one item per line.
    pub pretty_print: bool,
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
        Value::Str(text) => write_string(text, options, out),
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
        if options.pretty_print {
            newline(depth + 1, out);
        }
        if !list {
            match key {
                Key::Int(number) => write_string(&number.to_string(), options, out),
                Key::Str(text) => write_string(text, options, out),
            }
            out.push(':');
            if options.pretty_print {
                out.push(' ');
            }
        }
        write_value(value, options, depth + 1, out)?;
    }
    if options.pretty_print && !array.is_empty() {
        newline(depth, out);
    }
    out.push(if list { ']' } else { '}' });

    Ok(())
}

fn newline(depth: usize, out: &mut String) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str("    ");
    }
}

/// U+2028 and U+2029 stay escaped: there is no `JSON_UNESCAPED_LINE_TERMINATORS`.
fn write_string(text: &str, options: Options, out: &mut String) {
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
            character if options.escape_unicode && !character.is_ascii() => {
                let mut units = [0u16; 2];
                for unit in character.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            character => out.push(character),
        }
    }
    out.push('"');
}
