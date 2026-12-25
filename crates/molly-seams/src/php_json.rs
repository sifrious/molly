//! PHP's empty-object quirk for values built with `serde_json`.

use serde_json::Value;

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
    fn php_assoc_turns_empty_objects_into_lists() {
        let value = json!({"a": {}, "b": [{}], "c": {"d": 1}});
        assert_eq!(
            php_assoc(&value),
            json!({"a": [], "b": [[]], "c": {"d": 1}})
        );
    }
}
