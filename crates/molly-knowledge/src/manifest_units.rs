//! Unit bookkeeping on a graph manifest, ported from `GraphManifest::withReplacedUnit` and
//! `GraphManifest::allReady` in `src/Knowledge/GraphManifest.php`.

use serde_json::Value;

/// Mirrors `GraphManifest::withReplacedUnit`, returning the manifest with the unit replaced.
pub fn with_replaced_unit(manifest: &Value, unit: &Value) -> Result<Value, String> {
    let unit_obj = unit.as_object();
    let unit_id = unit_obj
        .and_then(|m| m.get("id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "KNOWLEDGE_MANIFEST_INVALID: A unit replacement requires a string id.".to_string()
        })?;

    if unit_obj
        .and_then(|m| m.get("status"))
        .and_then(Value::as_str)
        == Some("skipped")
    {
        return Err(
            "KNOWLEDGE_MANIFEST_INVALID: Skipped placeholders cannot replace a unit.".to_string(),
        );
    }

    let mut out = manifest.clone();
    let existing = manifest
        .get("units")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut next_units = Vec::new();
    let mut replaced = false;
    for entry in existing {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let Some(id) = obj.get("id").and_then(Value::as_str) else {
            continue;
        };
        if obj.get("status").and_then(Value::as_str) == Some("skipped") {
            continue;
        }
        if id == unit_id {
            next_units.push(unit.clone());
            replaced = true;
        } else {
            next_units.push(entry);
        }
    }
    if !replaced {
        next_units.push(unit.clone());
    }

    if let Some(map) = out.as_object_mut() {
        map.insert("units".to_string(), Value::Array(next_units));
    }
    Ok(out)
}

/// Mirrors `GraphManifest::allReady`.
pub fn all_ready(manifest: &Value) -> bool {
    let Some(units) = manifest.get("units").and_then(Value::as_array) else {
        return false;
    };
    if units.is_empty() {
        return false;
    }
    units.iter().all(|u| {
        u.as_object()
            .and_then(|m| m.get("status"))
            .and_then(Value::as_str)
            == Some("ready")
    })
}
