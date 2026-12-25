//! `ValidateSchema`, ported from `src/Seams/ValidateSchema.php`.
//!
//! PHP checks that every `$ref`, `$dynamicRef` and `$recursiveRef` stays in the same file, that the
//! schema names draft 2020-12, and then evaluates the input with Opis JSON Schema. This module
//! runs the same two checks and evaluates with the `jsonschema` crate, which supports the same draft.
//!
//! The result is `{"<pointer>": ["<message>"]}` for the first failure, like Opis with `max_errors`
//! 1, and an empty map for a valid input. Message text comes from the `jsonschema` crate and can
//! differ from Opis. The accept or reject decision and the error code of a thrown `SeamError`
//! match PHP, and the parity corpus in `tests/` runs both on the same cases.

use jsonschema::draft202012;
use serde_json::{Map, Value};

use crate::SeamError;

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

/// `ValidateSchema::handle`: `{pointer: [messages]}`, empty when the input is valid.
///
/// # Errors
///
/// `INSTRUCTION_PACK_INVALID` for a non-local reference or a schema that cannot be evaluated,
/// `INSTRUCTION_SCHEMA_UNSUPPORTED` for another draft.
pub fn handle(input: &Value, schema: &Value, file: &str) -> Result<Map<String, Value>, SeamError> {
    let data = prepare(input, schema, file)?;
    let cannot = |reason: String| {
        SeamError::new(
            "INSTRUCTION_PACK_INVALID",
            &format!("The input schema cannot be evaluated: {reason}"),
            file,
        )
    };
    // Opis reads a keyword when the input reaches it, so a faulty keyword under a property the
    // input lacks never throws there. Drop what this input cannot reach before compiling.
    let reachable = reachable(schema, &data);
    let validator = draft202012::options()
        .should_validate_formats(true)
        .build(&reachable)
        .map_err(|error| cannot(error.to_string()))?;
    let mut errors = validator.iter_errors(&data);
    let mut found = Map::new();
    if let Some(error) = errors.next() {
        let pointer = error.instance_path().to_string();
        let pointer = if pointer.is_empty() {
            "/".to_owned()
        } else {
            pointer
        };
        found.insert(
            pointer,
            Value::Array(vec![Value::String(error.to_string())]),
        );
    }

    Ok(found)
}

/// The checks PHP makes before it evaluates a schema, and the input as Opis gets it.
///
/// # Errors
///
/// `INSTRUCTION_PACK_INVALID` for a non-local reference, `INSTRUCTION_SCHEMA_UNSUPPORTED` for
/// another draft.
pub fn prepare(input: &Value, schema: &Value, file: &str) -> Result<Value, SeamError> {
    local_references(schema, file)?;
    let declared = schema.get("$schema");
    if declared.and_then(Value::as_str) != Some(DRAFT) {
        return Err(SeamError::new(
            "INSTRUCTION_SCHEMA_UNSUPPORTED",
            "Use the supported JSON Schema draft.",
            file,
        )
        .expected(Value::String("2020-12".to_owned()))
        .observed(declared.cloned().unwrap_or(Value::Null)));
    }

    Ok(objects(input, schema))
}

/// `ValidateSchema::handle(new \stdClass, ...)`: the check `InstructionPacks::load` runs on the schema itself.
///
/// # Errors
///
/// The same errors as [`handle`]. A validation failure of the empty object is not an error.
pub fn handle_empty_object(schema: &Value, file: &str) -> Result<Map<String, Value>, SeamError> {
    handle(&Value::Object(Map::new()), schema, file)
}

/// `ValidateSchema::localReferences`: a `$ref`, `$dynamicRef` or `$recursiveRef` must start with `#`.
fn local_references(value: &Value, file: &str) -> Result<(), SeamError> {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                if ["$ref", "$dynamicRef", "$recursiveRef"].contains(&key.as_str())
                    && !item.as_str().is_some_and(|text| text.starts_with('#'))
                {
                    return Err(SeamError::new(
                        "INSTRUCTION_PACK_INVALID",
                        "Schema references must stay inside the same file.",
                        file,
                    ));
                }
                local_references(item, file)?;
            }
            Ok(())
        }
        Value::Array(items) => items
            .iter()
            .try_for_each(|item| local_references(item, file)),
        _ => Ok(()),
    }
}

/// `ValidateSchema::objects`: an empty PHP array becomes a JSON object where the schema says `object`.
fn objects(input: &Value, schema: &Value) -> Value {
    let declared = schema.get("type").and_then(Value::as_str);
    match input {
        Value::Array(items) if declared == Some("object") && items.is_empty() => {
            Value::Object(Map::new())
        }
        Value::Object(map) => {
            let none = Value::Object(Map::new());
            Value::Object(
                map.iter()
                    .map(|(key, value)| {
                        let sub = if declared == Some("object") {
                            schema
                                .get("properties")
                                .and_then(|properties| properties.get(key))
                                .unwrap_or(&none)
                        } else {
                            &none
                        };
                        (key.clone(), objects(value, sub))
                    })
                    .collect(),
            )
        }
        Value::Array(items) if declared == Some("array") => {
            let none = Value::Object(Map::new());
            let sub = schema.get("items").unwrap_or(&none);
            Value::Array(items.iter().map(|item| objects(item, sub)).collect())
        }
        other => other.clone(),
    }
}

/// The part of `schema` that `data` can reach: `properties` entries for keys the data lacks and
/// `items` for an empty list are dropped, and the rest is kept as it is.
fn reachable(schema: &Value, data: &Value) -> Value {
    let Value::Object(map) = schema else {
        return schema.clone();
    };
    let mut kept = Map::new();
    for (key, value) in map {
        let narrowed = match (key.as_str(), value, data) {
            ("properties", Value::Object(properties), Value::Object(present)) => Value::Object(
                properties
                    .iter()
                    .filter_map(|(name, sub)| {
                        present
                            .get(name)
                            .map(|item| (name.clone(), reachable(sub, item)))
                    })
                    .collect(),
            ),
            // Properties apply to objects only.
            ("properties", Value::Object(_), _) => continue,
            // With no item, nothing reaches the item schema.
            ("items", _, Value::Array(items)) if items.is_empty() => continue,
            _ => value.clone(),
        };
        kept.insert(key.clone(), narrowed);
    }

    Value::Object(kept)
}
