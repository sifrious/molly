//! Port of `PackFiles::canonical` in `src/Seams/PackFiles.php`: the canonical JSON bytes PHP
//! hashes and compares, including the shapes PHP's decoder gives JSON objects.

use serde_json::{Map, Value};

/// Canonical JSON for `value`, byte-identical to PHP's `PackFiles::canonical(json_decode(.., true))`.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);

    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => write_string(text, out),
        Value::Array(items) => write_list(items.iter(), out),
        Value::Object(map) => write_object(map, out),
    }
}

/// PHP decodes every JSON object to an array. An empty one or one keyed `0..n-1` is a list,
/// before `ksort` (array_is_list) and again after it (json_encode's sequential check).
fn write_object(map: &Map<String, Value>, out: &mut String) {
    if is_sequential(map.keys()) {
        write_list(map.values(), out);
        return;
    }
    let mut entries: Vec<(&String, &Value)> = map.iter().collect();
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    if is_sequential(entries.iter().map(|(key, _)| *key)) {
        write_list(entries.iter().map(|(_, value)| *value), out);
        return;
    }
    out.push('{');
    for (i, (key, value)) in entries.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_string(key, out);
        out.push(':');
        write_value(value, out);
    }
    out.push('}');
}

fn is_sequential<'a>(keys: impl Iterator<Item = &'a String>) -> bool {
    keys.enumerate().all(|(i, key)| *key == i.to_string())
}

fn write_list<'a>(items: impl Iterator<Item = &'a Value>, out: &mut String) {
    out.push('[');
    for (i, item) in items.enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_value(item, out);
    }
    out.push(']');
}

/// `json_encode` with JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE, which still escapes
/// U+2028 and U+2029 (no JSON_UNESCAPED_LINE_TERMINATORS).
fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' | '\u{2029}' => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
}
