//! PHP-compatible JSON text for the Molly MCP server.
//!
//! Laravel MCP writes each response with `json_encode($message, JSON_UNESCAPED_UNICODE)`, so
//! `/` is written as `\/` and non-ASCII text stays literal. A tool result's `text` field is built
//! earlier with `JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE`. [`encode`] reproduces both,
//! so the Rust server's lines can be compared byte for byte with the PHP server's lines.

use serde_json::Value;

/// How `/` is written. PHP's default is `\/`; `JSON_UNESCAPED_SLASHES` writes `/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slashes {
    Escaped,
    Plain,
}

/// Encodes `value` the way PHP's `json_encode` does with `JSON_UNESCAPED_UNICODE`.
pub fn encode(value: &Value, slashes: Slashes) -> String {
    let mut out = String::new();
    write_value(&mut out, value, slashes);
    out
}

fn write_value(out: &mut String, value: &Value, slashes: Slashes) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => write_number(out, number),
        Value::String(text) => write_string(out, text, slashes),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item, slashes);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(out, key, slashes);
                out.push(':');
                write_value(out, item, slashes);
            }
            out.push('}');
        }
    }
}

fn write_number(out: &mut String, number: &serde_json::Number) {
    if let Some(float) = number.as_f64().filter(|_| number.is_f64()) {
        // PHP writes a float with no fraction as an integer unless JSON_PRESERVE_ZERO_FRACTION is set.
        if float.fract() == 0.0 && float.abs() < 1e15 {
            out.push_str(&format!("{}", float as i64));
            return;
        }
    }
    out.push_str(&number.to_string());
}

fn write_string(out: &mut String, text: &str, slashes: Slashes) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str(if slashes == Slashes::Escaped {
                "\\/"
            } else {
                "/"
            }),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // PHP escapes the two line terminators even with JSON_UNESCAPED_UNICODE.
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
}

/// Mirrors `json_decode($text, true)` followed by `json_encode`: PHP turns an empty JSON object
/// into an empty array, which then encodes as `[]`. Objects with keys and lists are unchanged.
pub fn php_assoc(value: &Value) -> Value {
    match value {
        Value::Object(map) if map.is_empty() => Value::Array(Vec::new()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), php_assoc(item)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(php_assoc).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn escapes_slashes_for_the_wire_and_not_for_tool_text() {
        let value = json!({"uri": "molly://seams/a/b", "text": "é\u{2028}"});
        assert_eq!(
            encode(&value, Slashes::Escaped),
            r#"{"uri":"molly:\/\/seams\/a\/b","text":"é\u2028"}"#
        );
        assert_eq!(
            encode(&value, Slashes::Plain),
            r#"{"uri":"molly://seams/a/b","text":"é\u2028"}"#
        );
    }

    #[test]
    fn control_characters_use_php_short_and_long_escapes() {
        assert_eq!(
            encode(&json!("a\u{1}\n\t\u{8}\u{c}\r\u{7f}"), Slashes::Plain),
            "\"a\\u0001\\n\\t\\b\\f\\r\u{7f}\""
        );
    }

    #[test]
    fn php_assoc_turns_empty_objects_into_lists() {
        let value = json!({"a": {}, "b": [{}], "c": {"d": 1}});
        assert_eq!(
            encode(&php_assoc(&value), Slashes::Plain),
            r#"{"a":[],"b":[[]],"c":{"d":1}}"#
        );
    }
}
