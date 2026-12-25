//! SHA-256 digests of records.

use molly_verify::sha256_hex;
use serde::Serialize;
use serde_json::{Map, Value};

/// The digest of a record: SHA-256 of its JSON with sorted keys and no whitespace.
///
/// # Panics
/// When the value cannot be written as JSON, which no record type of this crate allows.
#[must_use]
pub fn of<T: Serialize>(record: &T) -> String {
    let value = serde_json::to_value(record).expect("a record is plain JSON");
    sha256_hex(sorted(value).to_string().as_bytes())
}

fn sorted(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut pairs: Vec<(String, Value)> = map.into_iter().collect();
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            let pairs = pairs.into_iter().map(|(key, value)| (key, sorted(value)));
            Value::Object(pairs.collect::<Map<_, _>>())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// Whether the text is a lower-case SHA-256 in hex.
#[must_use]
pub fn is_sha256(text: &str) -> bool {
    is_hex(text, 64)
}

/// Whether the text is a full Git commit id.
#[must_use]
pub fn is_commit(text: &str) -> bool {
    is_hex(text, 40)
}

fn is_hex(text: &str, length: usize) -> bool {
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    text.len() == length && text.bytes().all(hex)
}
