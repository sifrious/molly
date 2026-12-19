//! The graph manifest, ported from `GraphManifest::fromArray` and `toArray` in
//! `src/Knowledge/GraphManifest.php`.

use serde_json::{Map, Value};

fn parse_int_or_digits(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) if !n.is_f64() => n.as_i64(),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse::<i64>().ok()
        }
        _ => None,
    }
}

fn opt_string(obj: &Map<String, Value>, key: &str) -> Value {
    match obj.get(key).and_then(Value::as_str) {
        Some(s) => Value::String(s.to_string()),
        None => Value::Null,
    }
}

/// Mirrors `GraphManifest::fromArray` followed by `toArray`.
pub fn normalize(payload: &Value) -> Result<Value, String> {
    let obj = payload.as_object().ok_or_else(|| {
        "KNOWLEDGE_MANIFEST_INVALID: The graph manifest is missing schema_version.".to_string()
    })?;

    let schema_raw = obj.get("schema_version").ok_or_else(|| {
        "KNOWLEDGE_MANIFEST_INVALID: The graph manifest is missing schema_version.".to_string()
    })?;

    let schema_version = parse_int_or_digits(schema_raw).ok_or_else(|| {
        "KNOWLEDGE_MANIFEST_INVALID: schema_version must be an integer.".to_string()
    })?;

    if schema_version != 1 {
        return Err(format!(
            "KNOWLEDGE_MANIFEST_INCOMPATIBLE: Graph manifest schema {schema_version} is not supported (expected 1)."
        ));
    }

    let mut units = Vec::new();
    if let Some(raw_units) = obj.get("units") {
        let items: Vec<&Value> = match raw_units {
            Value::Array(arr) => arr.iter().collect(),
            Value::Object(map) => map.values().collect(),
            _ => return Err("KNOWLEDGE_MANIFEST_INVALID: units must be a list.".to_string()),
        };
        for item in items {
            if !matches!(item, Value::Array(_) | Value::Object(_)) {
                return Err("KNOWLEDGE_MANIFEST_INVALID: Each unit must be an object.".to_string());
            }
            units.push(item.clone());
        }
    }

    let packages = match obj.get("packages") {
        None | Some(Value::Null) => Value::Array(Vec::new()),
        Some(v) if matches!(v, Value::Array(_) | Value::Object(_)) => v.clone(),
        Some(_) => {
            return Err("KNOWLEDGE_MANIFEST_INVALID: packages must be an object.".to_string());
        }
    };

    let laravel_major = match obj.get("laravel_major") {
        None | Some(Value::Null) => Value::Null,
        Some(v) => {
            let n = parse_int_or_digits(v).ok_or_else(|| {
                "KNOWLEDGE_MANIFEST_INVALID: laravel_major must be an integer when present."
                    .to_string()
            })?;
            Value::Number(n.into())
        }
    };

    let mut out = Map::new();
    out.insert("schema_version".to_string(), Value::Number(1.into()));
    out.insert("project_path".to_string(), opt_string(obj, "project_path"));
    out.insert("lock_path".to_string(), opt_string(obj, "lock_path"));
    out.insert("lock_hash".to_string(), opt_string(obj, "lock_hash"));
    out.insert(
        "laravel_exact".to_string(),
        opt_string(obj, "laravel_exact"),
    );
    out.insert("laravel_major".to_string(), laravel_major);
    out.insert("revision".to_string(), opt_string(obj, "revision"));
    out.insert("packages".to_string(), packages);
    out.insert("units".to_string(), Value::Array(units));
    out.insert("updated_at".to_string(), opt_string(obj, "updated_at"));
    Ok(Value::Object(out))
}
