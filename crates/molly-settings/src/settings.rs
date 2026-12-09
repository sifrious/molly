//! Port of `src/Settings/MollySettings.php`: documented defaults and PHP's recursive merge.

use serde_json::{Map, Value, json};

/// `MollySettings::SCHEMA_VERSION`.
pub const SCHEMA_VERSION: u64 = 1;

/// `MollySettings::DEFAULTS`, in PHP's key order.
pub fn defaults() -> Map<String, Value> {
    let value = json!({
        "graph_storage": {
            "project_database": ".molly/knowledge.sqlite",
            "exact_version_cache": "~/.molly/graph-cache"
        },
        "runtime": {"agent": "ollama", "model": null},
        "loop": {
            "max_iterations": 3,
            "timeout_seconds": 180,
            "test_timeout_seconds": 120,
            "retry_limit": 3,
            "continuation": "retry_on_verification_failure"
        },
        "stop_success": {
            "stop_on_user_request": true,
            "success_requires_pest": true,
            "success_requires_tarpit": true
        },
        "verification": {
            "pest": "required",
            "tarpit": "required",
            "parallel_join": "required",
            "actions": {"pest": "retry", "tarpit": "retry", "parallel_join": "retry"}
        },
        "knowledge_sources": {
            "laravel_graph": true,
            "dependency_graphs": true,
            "project_graph": true,
            "cloud_conversation_ingest": false
        },
        "usage": {"allow_metered": false, "claude_code_dir": null, "local_min_free_gb": 8}
    });
    match value {
        Value::Object(map) => map,
        _ => unreachable!("the defaults literal is an object"),
    }
}

/// `MollySettings::merge($base, $overrides)`, with `$overrides` decoded the way PHP decodes JSON.
pub fn merge(base: &Map<String, Value>, overrides: &Value) -> Map<String, Value> {
    let mut merged = base.clone();
    for (key, value) in entries(overrides) {
        let nested = match merged.get(&key) {
            Some(Value::Object(current)) if is_array(value) && is_assoc(current) => {
                Some(merge(current, value))
            }
            _ => None,
        };
        let replacement = match nested {
            Some(map) => Value::Object(map),
            None => php_shape(value),
        };
        merged.insert(key, replacement);
    }

    merged
}

/// `MollySettings::fromArray($overrides)->toArray()`.
pub fn from_overrides(overrides: &Value) -> Map<String, Value> {
    merge(&defaults(), overrides)
}

/// What PHP's `foreach` over a decoded value yields: object entries, or a list keyed "0", "1", ...
fn entries(value: &Value) -> Vec<(String, &Value)> {
    match value {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => Vec::new(),
    }
}

fn is_array(value: &Value) -> bool {
    matches!(value, Value::Object(_) | Value::Array(_))
}

/// `MollySettings::isAssoc`: non-empty and not keyed exactly "0".."n-1" in order.
fn is_assoc(map: &Map<String, Value>) -> bool {
    !map.is_empty() && !map.keys().enumerate().all(|(i, key)| *key == i.to_string())
}

/// PHP decodes `{}` as an empty array, so it encodes back as `[]`.
fn php_shape(value: &Value) -> Value {
    match value {
        Value::Object(map) if map.is_empty() => Value::Array(Vec::new()),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), php_shape(v))).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(php_shape).collect()),
        other => other.clone(),
    }
}
