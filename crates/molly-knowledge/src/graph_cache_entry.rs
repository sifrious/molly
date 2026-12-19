//! Graph cache entries, ported from `GraphCache::get` and `GraphCache::put` in
//! `src/Knowledge/GraphCache.php`.

use serde_json::{Map, Value};

use crate::graph_snapshot::GraphSnapshot;

/// The cache schema version, `GraphCache::SCHEMA_VERSION`.
pub const SCHEMA_VERSION: u64 = 2;

fn hydrate_snapshot_value(namespace: &str, payload: &Value) -> Option<Value> {
    let obj = payload.as_object()?;
    let version = obj
        .get("graph_version_key")
        .filter(|v| !v.is_null())
        .or_else(|| obj.get("exact_version"))
        .and_then(Value::as_str)?;
    if version.is_empty() {
        return None;
    }

    let sources = match obj.get("sources") {
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|r| {
                if matches!(r, Value::Array(_) | Value::Object(_)) {
                    r.clone()
                } else {
                    Value::Array(Vec::new())
                }
            })
            .collect(),
        _ => Vec::new(),
    };

    let fix_row = |r: &Value| -> Value {
        let Some(m) = r.as_object() else {
            return if matches!(r, Value::Array(_)) {
                r.clone()
            } else {
                Value::Array(Vec::new())
            };
        };
        let mut out = m.clone();
        if !out.contains_key("source_ids")
            && let Some(camel) = out.get("sourceIds").cloned()
        {
            out.insert("source_ids".to_string(), camel);
        }
        Value::Object(out)
    };

    let nodes = match obj.get("nodes") {
        Some(Value::Array(arr)) => arr.iter().map(fix_row).collect(),
        _ => Vec::new(),
    };
    let edges = match obj.get("edges") {
        Some(Value::Array(arr)) => arr.iter().map(fix_row).collect(),
        _ => Vec::new(),
    };

    let mut snap = Map::new();
    snap.insert(
        "namespace".to_string(),
        Value::String(namespace.to_string()),
    );
    snap.insert("version".to_string(), Value::String(version.to_string()));
    snap.insert("sources".to_string(), Value::Array(sources));
    snap.insert("nodes".to_string(), Value::Array(nodes));
    snap.insert("edges".to_string(), Value::Array(edges));
    Some(Value::Object(snap))
}

/// Mirrors `GraphCache::get` on the contents of the cache file.
pub fn read_entry(
    contents: Option<&str>,
    namespace: &str,
    package: &str,
    exact_version: &str,
) -> Option<Value> {
    let raw = contents?;
    let payload: Value = serde_json::from_str(raw).ok()?;
    let obj = payload.as_object()?;
    let sv = obj.get("schema_version")?;
    if sv.as_u64() != Some(SCHEMA_VERSION) || sv.is_f64() {
        return None;
    }
    if obj.get("namespace").and_then(Value::as_str) != Some(namespace) {
        return None;
    }
    if obj.get("package").and_then(Value::as_str) != Some(package) {
        return None;
    }
    if obj.get("exact_version").and_then(Value::as_str) != Some(exact_version) {
        return None;
    }
    if !entry_is_valid(namespace, &payload) {
        return None;
    }
    Some(payload)
}

/// Mirrors the validation in `GraphCache::hydrateSnapshot`, used by `get` and `put`.
pub fn entry_is_valid(namespace: &str, payload: &Value) -> bool {
    let Some(hydrated) = hydrate_snapshot_value(namespace, payload) else {
        return false;
    };
    GraphSnapshot::from_value(&hydrated).is_ok()
}

fn escape_non_ascii_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{:04x}", unit));
            }
        }
    }
    out
}

/// Mirrors the part of `GraphCache::put` that builds the file contents, before writing.
pub fn build_entry(
    namespace: &str,
    package: &str,
    exact_version: &str,
    snapshot: &Value,
    built_at: &str,
) -> Result<String, String> {
    let snap_obj = snapshot.as_object();
    let graph_version_key = snap_obj
        .and_then(|m| m.get("graph_version_key"))
        .filter(|v| !v.is_null())
        .cloned()
        .unwrap_or_else(|| Value::String(exact_version.to_string()));

    let sources = snap_obj
        .and_then(|m| m.get("sources"))
        .cloned()
        .unwrap_or(Value::Null);
    let nodes = snap_obj
        .and_then(|m| m.get("nodes"))
        .cloned()
        .unwrap_or(Value::Null);
    let edges = snap_obj
        .and_then(|m| m.get("edges"))
        .cloned()
        .unwrap_or(Value::Null);

    let mut candidate = Map::new();
    candidate.insert(
        "schema_version".to_string(),
        Value::Number(SCHEMA_VERSION.into()),
    );
    candidate.insert(
        "namespace".to_string(),
        Value::String(namespace.to_string()),
    );
    candidate.insert("package".to_string(), Value::String(package.to_string()));
    candidate.insert(
        "exact_version".to_string(),
        Value::String(exact_version.to_string()),
    );
    candidate.insert("graph_version_key".to_string(), graph_version_key);
    candidate.insert("built_at".to_string(), Value::String(built_at.to_string()));
    candidate.insert("sources".to_string(), sources);
    candidate.insert("nodes".to_string(), nodes);
    candidate.insert("edges".to_string(), edges);

    let candidate_val = Value::Object(candidate);
    if !entry_is_valid(namespace, &candidate_val) {
        return Err(
            "KNOWLEDGE_SNAPSHOT_INVALID: Cache put rejected a malformed graph snapshot."
                .to_string(),
        );
    }

    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut buf = Vec::new();
    let mut serializer = serde_json::Serializer::with_formatter(&mut buf, formatter);
    serde::Serialize::serialize(&candidate_val, &mut serializer)
        .map_err(|e| format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}"))?;
    let json_str =
        String::from_utf8(buf).map_err(|e| format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}"))?;
    Ok(format!("{}\n", escape_non_ascii_json(&json_str)))
}
