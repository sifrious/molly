//! Reading the model's reply text into a PHP value, as PHP does.
//!
//! - [`chat`]: laravel/ai's `DecodesStructuredOutput::decodeStructuredOutput()`, which tolerates
//!   Markdown code fences, unescaped quotes in object keys and fences that lost backticks.
//! - [`single`]: `AmpResponse::parse()`, which takes the reply only as one JSON object.
//!
//! A reply that does not decode is an empty array, which then fails validation (`REVIEW_INVALID`).

use molly_phpjson::{Array, Value, decode};
use regex::Regex;

const DEPTH: usize = 512;

fn decode_array(text: &str) -> Option<Value> {
    match decode(text, DEPTH) {
        Ok(value @ Value::Array(_)) => Some(value),
        _ => None,
    }
}

/// PHP's `trim()` characters.
fn is_php_trim(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r' | '\0' | '\u{b}')
}

/// `decodeStructuredOutput()`.
pub fn chat(text: &str) -> Value {
    let trimmed = text.trim_matches(is_php_trim);
    if trimmed.is_empty() {
        return Value::Array(Array::new());
    }

    let fence = extract_json_code_fence(trimmed);
    decode_array(trimmed)
        .or_else(|| decode_array(fence.as_deref().unwrap_or("")))
        .or_else(|| {
            decode_array(&escape_quotes_in_object_keys(
                fence.as_deref().unwrap_or(trimmed),
            ))
        })
        .or_else(|| decode_unpaired_fence(trimmed))
        .unwrap_or_else(|| Value::Array(Array::new()))
}

/// `AmpResponse::parse()` on the final text: one JSON object, nothing else.
pub fn single(text: &str) -> Option<Value> {
    match decode(text, DEPTH) {
        Ok(Value::Array(array)) if !array.is_list() => Some(Value::Array(array)),
        _ => None,
    }
}

/// `preg_match('/```(?:json)?\s*(.*?)\s*```/si', …)`, trimmed. PCRE's `\s` without `/u` is
/// ASCII whitespace.
fn extract_json_code_fence(text: &str) -> Option<String> {
    let pattern =
        Regex::new(r"(?s)```(?:[jJ][sS][oO][nN])?[\t\n\x0B\x0C\r ]*(.*?)[\t\n\x0B\x0C\r ]*```")
            .expect("the fence pattern compiles");
    pattern
        .captures(text)
        .and_then(|captures| captures.get(1))
        .map(|body| body.as_str().trim_matches(is_php_trim).to_owned())
}

fn is_pcre_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b' ')
}

/// Escape unescaped double quotes in object keys, where only a quote followed by a colon closes
/// the key. A byte-for-byte port of `escapeQuotesInObjectKeys()`.
fn escape_quotes_in_object_keys(json: &str) -> String {
    let bytes = json.as_bytes();
    let mut result: Vec<u8> = Vec::new();
    let mut containers: Vec<u8> = Vec::new();
    let mut offset = 0;

    // \G([^"]*)"
    while let Some(quote) = bytes[offset..].iter().position(|byte| *byte == b'"') {
        let structure = &bytes[offset..offset + quote];
        for byte in structure {
            match byte {
                b'{' | b'[' => containers.push(*byte),
                b'}' | b']' => {
                    containers.pop();
                }
                _ => {}
            }
        }
        let trailing = structure
            .iter()
            .rev()
            .take_while(|byte| is_pcre_space(**byte))
            .count();
        let is_key = containers.last() == Some(&b'{')
            && matches!(
                structure[..structure.len() - trailing].last(),
                Some(b'{' | b',')
            );

        let start = offset + quote;
        let matched = if is_key {
            key_string(bytes, start)
        } else {
            value_string(bytes, start)
        };
        let Some(end) = matched else {
            break;
        };
        let contents = &bytes[start + 1..end - 1];

        result.extend_from_slice(structure);
        result.push(b'"');
        if is_key {
            let mut index = 0;
            while index < contents.len() {
                if contents[index] == b'\\' && index + 1 < contents.len() {
                    result.extend_from_slice(&contents[index..index + 2]);
                    index += 2;
                } else if contents[index] == b'"' {
                    result.extend_from_slice(b"\\\"");
                    index += 1;
                } else {
                    result.push(contents[index]);
                    index += 1;
                }
            }
        } else {
            result.extend_from_slice(contents);
        }
        result.push(b'"');
        offset = end;
    }

    result.extend_from_slice(&bytes[offset..]);
    String::from_utf8_lossy(&result).into_owned()
}

/// `\G"((?:\\.|[^\\])*?)"(?=\s*:)` at `start`: the end of the match (after its closing quote).
fn key_string(bytes: &[u8], start: usize) -> Option<usize> {
    let mut index = start + 1;
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let mut ahead = index + 1;
            while ahead < bytes.len() && is_pcre_space(bytes[ahead]) {
                ahead += 1;
            }
            if bytes.get(ahead) == Some(&b':') {
                return Some(index + 1);
            }
            index += 1;
        } else if bytes[index] == b'\\' {
            if index + 1 >= bytes.len() {
                return None;
            }
            index += 2;
        } else {
            index += 1;
        }
    }
    None
}

/// `\G"((?:\\.|[^"\\])*)"` at `start`.
fn value_string(bytes: &[u8], start: usize) -> Option<usize> {
    let mut index = start + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => return Some(index + 1),
            b'\\' if index + 1 < bytes.len() => index += 2,
            b'\\' => return None,
            _ => index += 1,
        }
    }
    None
}

/// `decodeUnpairedFence()`.
fn decode_unpaired_fence(text: &str) -> Option<Value> {
    let mut unfenced = text.trim_start_matches('`');
    if unfenced.len() != text.len()
        && unfenced.len() >= 4
        && unfenced.as_bytes()[..4].eq_ignore_ascii_case(b"json")
    {
        unfenced = &unfenced[4..];
    }

    let before = unfenced.find("``").map_or(unfenced, |at| &unfenced[..at]);
    let before_last = unfenced.rfind("``").map_or(unfenced, |at| &unfenced[..at]);
    let mut candidates: Vec<&str> = Vec::new();
    for candidate in [unfenced, before, before_last] {
        if !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    }

    candidates.into_iter().find_map(decode_array)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fenced_reply_decodes() {
        let value = chat("Here:\n```json\n{\"a\": 1}\n```");
        assert!(matches!(value, Value::Array(array) if array.len() == 1));
    }

    #[test]
    fn prose_does_not_decode() {
        assert!(matches!(chat("no"), Value::Array(array) if array.is_empty()));
        assert!(single("[1]").is_none());
        assert!(single("{\"a\":1}").is_some());
    }
}
