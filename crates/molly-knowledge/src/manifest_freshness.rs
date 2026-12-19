//! Manifest freshness, ported from `GraphManifest::freshness` in
//! `src/Knowledge/GraphManifest.php`.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

/// Mirrors `GraphManifest::freshness`.
pub fn freshness(
    manifest: &Value,
    revision: &str,
    lock_hash: Option<&str>,
    packages: &Value,
    unit_ids: Option<&[&str]>,
) -> Value {
    let manifest_lock = manifest.get("lock_hash").and_then(Value::as_str);
    let units_list = manifest
        .get("units")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut checked_units = Vec::new();
    let mut all_reasons: BTreeSet<String> = BTreeSet::new();

    for unit in units_list {
        let Some(obj) = unit.as_object() else {
            continue;
        };
        let Some(id) = obj.get("id").and_then(Value::as_str) else {
            continue;
        };
        if obj.get("status").and_then(Value::as_str) != Some("ready") {
            continue;
        }
        if let Some(filter) = unit_ids
            && !filter.contains(&id)
        {
            continue;
        }

        let recorded_revision = obj.get("revision").and_then(Value::as_str);
        let recorded_lock = obj
            .get("lock_hash")
            .and_then(Value::as_str)
            .or(manifest_lock);
        let package = obj.get("package").and_then(Value::as_str);
        let exact_version = obj.get("exact_version").and_then(Value::as_str);

        let mut reasons: Vec<String> = Vec::new();
        match recorded_revision {
            None => reasons.push("revision_unrecorded".to_string()),
            Some(rev) if rev != revision => reasons.push("revision_changed".to_string()),
            _ => {}
        }
        if recorded_lock != lock_hash {
            reasons.push("lock_changed".to_string());
        }

        let current_version: Option<&str> = match package {
            Some(pkg) if pkg != "project" => packages
                .as_object()
                .and_then(|m| m.get(pkg))
                .and_then(Value::as_str),
            _ => None,
        };
        if let Some(pkg) = package
            && pkg != "project"
            && current_version != exact_version
        {
            reasons.push("version_changed".to_string());
        }

        for r in &reasons {
            all_reasons.insert(r.clone());
        }

        let mut recorded = Map::new();
        recorded.insert(
            "revision".to_string(),
            recorded_revision.map_or(Value::Null, |s| Value::String(s.to_string())),
        );
        recorded.insert(
            "lock_hash".to_string(),
            recorded_lock.map_or(Value::Null, |s| Value::String(s.to_string())),
        );
        recorded.insert(
            "exact_version".to_string(),
            exact_version.map_or(Value::Null, |s| Value::String(s.to_string())),
        );

        let mut u = Map::new();
        u.insert("id".to_string(), Value::String(id.to_string()));
        u.insert("stale".to_string(), Value::Bool(!reasons.is_empty()));
        u.insert(
            "reasons".to_string(),
            Value::Array(reasons.into_iter().map(Value::String).collect()),
        );
        u.insert("recorded".to_string(), Value::Object(recorded));
        u.insert(
            "current_version".to_string(),
            current_version.map_or(Value::Null, |s| Value::String(s.to_string())),
        );
        checked_units.push(Value::Object(u));
    }

    let (status, stale, fix) = if checked_units.is_empty() {
        (
            "missing",
            Value::Null,
            Value::String("php artisan molly:graphs-bootstrap".to_string()),
        )
    } else if all_reasons.is_empty() {
        ("fresh", Value::Bool(false), Value::Null)
    } else {
        (
            "stale",
            Value::Bool(true),
            Value::String("php artisan molly:graphs-bootstrap".to_string()),
        )
    };

    let mut current = Map::new();
    current.insert("revision".to_string(), Value::String(revision.to_string()));
    current.insert(
        "lock_hash".to_string(),
        lock_hash.map_or(Value::Null, |s| Value::String(s.to_string())),
    );

    let mut out = Map::new();
    out.insert("status".to_string(), Value::String(status.to_string()));
    out.insert("stale".to_string(), stale);
    out.insert(
        "reasons".to_string(),
        Value::Array(all_reasons.into_iter().map(Value::String).collect()),
    );
    out.insert("units".to_string(), Value::Array(checked_units));
    out.insert("current".to_string(), Value::Object(current));
    out.insert("fix".to_string(), fix);
    Value::Object(out)
}
