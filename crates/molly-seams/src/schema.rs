//! `ValidateSchema`, ported from `src/Seams/ValidateSchema.php`.
//!
//! PHP checks that every `$ref`, `$dynamicRef` and `$recursiveRef` stays in the same file, that the
//! schema names draft 2020-12, and then evaluates the input with Opis JSON Schema. This module
//! runs the same two checks and evaluates with the `jsonschema` crate, which supports the same draft.
//!
//! The result is `{"<pointer>": ["<message>"]}` for the first failure, like Opis with `max_errors`
//! 1, and an empty map for a valid input. The message is the one Opis writes
//! (`schema_messages`), or the text of the `jsonschema` crate for a keyword that module does not
//! know. The accept or reject decision and the error code of a thrown `SeamError` match PHP, and
//! the parity corpus in `tests/` runs both on the same cases.

use jsonschema::draft202012;
use serde_json::{Map, Value};

use crate::{SeamError, schema_messages};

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
    let Some(error) = validator.iter_errors(&data).next() else {
        return Ok(Map::new());
    };
    if let Ok(Some((pointer, message))) = schema_messages::first(schema, &data) {
        return Ok(failure(pointer, message));
    }
    let pointer = error.instance_path().to_string();
    let pointer = if pointer.is_empty() {
        "/".to_owned()
    } else {
        pointer
    };

    Ok(failure(pointer, error.to_string()))
}

/// [`handle`] for a contract that a client sends and reads the message of. A schema keyword whose
/// message this crate cannot write as PHP does fails closed.
///
/// # Errors
///
/// The errors of [`handle`] for a reference or a draft, or `SEAM_OPERATION_UNAVAILABLE` with the name of the keyword.
pub fn handle_contract(
    input: &Value,
    schema: &Value,
    file: &str,
) -> Result<Map<String, Value>, SeamError> {
    let data = prepare(input, schema, file)?;
    match schema_messages::first(schema, &data) {
        Ok(None) => Ok(Map::new()),
        Ok(Some((pointer, message))) => Ok(failure(pointer, message)),
        Err(reason) => Err(SeamError::unavailable(
            "validate",
            &format!(
                "the input schema uses {reason}, which the Rust schema checker does not evaluate."
            ),
        )),
    }
}

fn failure(pointer: String, message: String) -> Map<String, Value> {
    Map::from_iter([(pointer, Value::Array(vec![Value::String(message)]))])
}

/// The checks PHP makes before it evaluates a schema, and the input as Opis gets it.
///
/// # Errors
///
/// `INSTRUCTION_PACK_INVALID` for a non-local reference, `INSTRUCTION_SCHEMA_UNSUPPORTED` for
/// another draft.
fn prepare(input: &Value, schema: &Value, file: &str) -> Result<Value, SeamError> {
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn schema() -> Value {
        json!({
            "$schema": DRAFT, "type": "object", "additionalProperties": false, "required": ["name", "cases"],
            "properties": {
                "name": {"type": "string", "minLength": 1, "maxLength": 5, "pattern": "^[a-z]+$"},
                "cases": {"type": "array", "minItems": 1, "uniqueItems": true,
                    "items": {"type": "object", "required": ["id"], "properties": {"id": {"type": "integer", "minimum": 1}}}},
                "state": {"enum": ["a", "b"]},
                "version": {"const": 1},
            }
        })
    }

    fn first(input: Value) -> Value {
        let found = handle(&input, &schema(), "x").expect("evaluates");
        let contract = handle_contract(&input, &schema(), "x").expect("evaluates");
        assert_eq!(found, contract, "both ways of asking give one answer");
        Value::Object(found)
    }

    #[test]
    fn valid_input_has_no_errors() {
        assert_eq!(
            first(json!({"name": "ab", "cases": [{"id": 2}], "state": "a", "version": 1})),
            json!({})
        );
    }

    #[test]
    fn writes_opis_messages_with_json_pointers() {
        assert_eq!(
            first(json!({"cases": []})),
            json!({"/": ["The required properties (name) are missing"]})
        );
        assert_eq!(
            first(json!({"name": 3, "cases": []})),
            json!({"/name": ["The data (integer) must match the type: string"]})
        );
        assert_eq!(
            first(json!({"name": "abcdefg", "cases": []})),
            json!({"/name": ["Maximum string length is 5, found 7"]})
        );
        assert_eq!(
            first(json!({"name": "AB", "cases": []})),
            json!({"/name": ["The string should match pattern: ^[a-z]+$"]})
        );
        assert_eq!(
            first(json!({"name": "ab", "cases": []})),
            json!({"/cases": ["Array should have at least 1 items, 0 found"]})
        );
        assert_eq!(
            first(json!({"name": "ab", "cases": [{"id": 0}]})),
            json!({"/cases/0/id": ["Number must be greater than or equal to 1"]})
        );
        assert_eq!(
            first(json!({"name": "ab", "cases": [{"id": 1}], "other": 1, "x": 2})),
            json!({"/": ["Additional object properties are not allowed: other, x"]})
        );
        assert_eq!(
            first(json!({"name": "ab", "cases": [{"id": 1}], "state": "c"})),
            json!({"/state": ["The data should match one item from enum"]})
        );
        assert_eq!(
            first(json!({"name": "ab", "cases": [{"id": 1}], "version": 2})),
            json!({"/version": ["The data must match the const value"]})
        );
    }

    #[test]
    fn a_contract_with_an_unknown_keyword_fails_closed() {
        let schema = json!({"$schema": DRAFT, "oneOf": [{"required": ["a"]}, {"required": ["b"]}]});
        let failure = handle_contract(&json!({}), &schema, "x").expect_err("unsupported");
        assert_eq!(failure.code, "SEAM_OPERATION_UNAVAILABLE");
        assert!(failure.message.contains("the keyword oneOf"), "{failure}");
        // A pack's own schema is still decided, with the words of the crate.
        let found = handle(&json!({}), &schema, "x").expect("evaluates");
        assert_eq!(found.keys().collect::<Vec<_>>(), ["/"]);
        assert!(
            handle(&json!({"a": 1}), &schema, "x")
                .expect("valid")
                .is_empty()
        );
    }

    #[test]
    fn drafts_and_references_are_checked_before_evaluation() {
        let draft = handle(&json!({}), &json!({"$schema": "other"}), "f").expect_err("draft");
        assert_eq!(draft.code, "INSTRUCTION_SCHEMA_UNSUPPORTED");
        let reference = handle(
            &json!({}),
            &json!({"properties": {"a": {"$ref": "http://x"}}}),
            "f",
        )
        .expect_err("ref");
        assert_eq!(reference.code, "INSTRUCTION_PACK_INVALID");
    }

    #[test]
    fn an_empty_php_array_becomes_an_object_where_the_schema_says_object() {
        let schema = json!({"$schema": DRAFT, "type": "object", "properties": {"state": {"type": "object", "additionalProperties": false}}});
        assert_eq!(
            handle(&json!({"state": []}), &schema, "f").expect("ok"),
            Map::new()
        );
    }
}
