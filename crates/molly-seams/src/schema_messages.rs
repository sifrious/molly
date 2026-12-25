//! The messages Opis JSON Schema writes for the first failure of an input.
//!
//! PHP evaluates a schema with Opis (`max_errors` 1, stop at first error) and formats the first
//! failure with `ErrorFormatter::format`. This module evaluates the keywords the bundled packs use
//! and writes the Opis message for each. A keyword it does not know is an error with its name, so
//! a caller never takes silence for a pass.
//!
//! Supported: `type`, `const`, `enum`, `minLength`, `maxLength`, `pattern`, `minimum`, `maximum`,
//! `minItems`, `maxItems`, `uniqueItems`, `items` (one schema), `minProperties`, `maxProperties`,
//! `required`, `properties`, `additionalProperties`. Annotations (`$schema`, `title`,
//! `description`, `$comment`, `default`, `examples`) are read and ignored, as Opis ignores them.

use regex::Regex;
use serde_json::{Map, Value};

const ANNOTATIONS: [&str; 7] = [
    "$schema",
    "title",
    "description",
    "$comment",
    "default",
    "examples",
    "deprecated",
];

/// `Helper::getJsonType` after the JSON round trip: a float without a fraction is an integer.
fn data_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::Number(number) => {
            if number.is_i64()
                || number.is_u64()
                || number.as_f64().is_some_and(|f| f.fract() == 0.0)
            {
                "integer"
            } else {
                "number"
            }
        }
    }
}

/// `Helper::equals`: JSON equality where numbers compare by value and objects ignore key order.
fn equals(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| equals(x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| equals(value, other)))
        }
        _ => left == right,
    }
}

/// PHP's `(string) $float` for the numbers a schema bound holds.
fn number_text(number: &serde_json::Number) -> String {
    match number.as_f64() {
        Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < 1e15 => {
            format!("{}", float as i64)
        }
        _ => number.to_string(),
    }
}

fn pointer(path: &[String]) -> String {
    if path.is_empty() {
        return "/".to_owned();
    }
    let encoded: Vec<String> = path
        .iter()
        .map(|part| part.replace('~', "~0").replace('/', "~1"))
        .collect();
    format!("/{}", encoded.join("/"))
}

/// The JSON pointer and the message of a failure.
type Found = Option<(String, String)>;

fn int_keyword(schema: &Map<String, Value>, name: &str) -> Result<Option<i64>, String> {
    match schema.get(name) {
        None => Ok(None),
        Some(value) => value
            .as_i64()
            .filter(|number| *number >= 0)
            .map(Some)
            .ok_or_else(|| format!("a non-integer {name}")),
    }
}

/// The first failure of `data`, `None` when it is valid.
///
/// # Errors
///
/// What this checker does not evaluate, such as `the keyword oneOf`.
pub(crate) fn first(schema: &Value, data: &Value) -> Result<Found, String> {
    check(schema, data, &mut Vec::new())
}

/// Evaluates one schema against one value and returns the first failure, as Opis does.
fn check(schema: &Value, data: &Value, path: &mut Vec<String>) -> Result<Found, String> {
    let map = match schema {
        Value::Bool(true) => return Ok(None),
        Value::Bool(false) => {
            return Ok(Some((pointer(path), "The data is never valid".to_owned())));
        }
        Value::Object(map) => map,
        _ => return Err("a schema that is not an object".to_owned()),
    };
    const KNOWN: [&str; 17] = [
        "type",
        "const",
        "enum",
        "minLength",
        "maxLength",
        "pattern",
        "minimum",
        "maximum",
        "minItems",
        "maxItems",
        "uniqueItems",
        "items",
        "minProperties",
        "maxProperties",
        "required",
        "properties",
        "additionalProperties",
    ];
    for key in map.keys() {
        if !KNOWN.contains(&key.as_str()) && !ANNOTATIONS.contains(&key.as_str()) {
            return Err(format!("the keyword {key}"));
        }
    }
    let here = pointer(path);
    let kind = data_type(data);
    if let Some(expected) = map.get("type") {
        let allowed: Vec<&str> = match expected {
            Value::String(text) => vec![text.as_str()],
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
            _ => return Err("an invalid type".to_owned()),
        };
        let matches = allowed.contains(&kind) || (kind == "integer" && allowed.contains(&"number"));
        if !matches {
            return Ok(Some((
                here,
                format!(
                    "The data ({kind}) must match the type: {}",
                    allowed.join(", ")
                ),
            )));
        }
    }
    if let Some(constant) = map.get("const")
        && !equals(constant, data)
    {
        return Ok(Some((
            here,
            "The data must match the const value".to_owned(),
        )));
    }
    if let Some(Value::Array(options)) = map.get("enum")
        && !options.iter().any(|option| equals(option, data))
    {
        return Ok(Some((
            here,
            "The data should match one item from enum".to_owned(),
        )));
    }
    match (kind, data) {
        ("string", Value::String(text)) => {
            let length = text.chars().count() as i64;
            if let Some(min) = int_keyword(map, "minLength")?
                && min != 0
                && length < min
            {
                return Ok(Some((
                    here,
                    format!("Minimum string length is {min}, found {length}"),
                )));
            }
            if let Some(max) = int_keyword(map, "maxLength")?
                && length > max
            {
                return Ok(Some((
                    here,
                    format!("Maximum string length is {max}, found {length}"),
                )));
            }
            if let Some(pattern) = map.get("pattern") {
                let pattern = pattern.as_str().ok_or("a non-string pattern")?;
                if pattern.contains("\\Z") {
                    return Err("a pattern with \\Z".to_owned());
                }
                let regex = Regex::new(pattern).map_err(|_| format!("the pattern {pattern}"))?;
                if !regex.is_match(text) {
                    return Ok(Some((
                        here,
                        format!("The string should match pattern: {pattern}"),
                    )));
                }
            }
        }
        ("integer" | "number", Value::Number(number)) => {
            let value = number.as_f64().unwrap_or(0.0);
            if let Some(bound) = map.get("minimum") {
                let bound = bound.as_number().ok_or("a non-numeric minimum")?;
                if value < bound.as_f64().unwrap_or(0.0) {
                    return Ok(Some((
                        here,
                        format!(
                            "Number must be greater than or equal to {}",
                            number_text(bound)
                        ),
                    )));
                }
            }
            if let Some(bound) = map.get("maximum") {
                let bound = bound.as_number().ok_or("a non-numeric maximum")?;
                if value > bound.as_f64().unwrap_or(0.0) {
                    return Ok(Some((
                        here,
                        format!(
                            "Number must be lower than or equal to {}",
                            number_text(bound)
                        ),
                    )));
                }
            }
        }
        ("array", Value::Array(items)) => {
            let count = items.len() as i64;
            if let Some(min) = int_keyword(map, "minItems")?
                && count < min
            {
                return Ok(Some((
                    here,
                    format!("Array should have at least {min} items, {count} found"),
                )));
            }
            if let Some(max) = int_keyword(map, "maxItems")?
                && count > max
            {
                return Ok(Some((
                    here,
                    format!("Array should have at most {max} items, {count} found"),
                )));
            }
            if map.get("uniqueItems") == Some(&Value::Bool(true)) {
                for left in 0..items.len() {
                    for right in left + 1..items.len() {
                        if equals(&items[left], &items[right]) {
                            return Ok(Some((here, "Array must have unique items".to_owned())));
                        }
                    }
                }
            }
            if let Some(item_schema) = map.get("items") {
                if item_schema == &Value::Bool(false) {
                    if !items.is_empty() {
                        return Ok(Some((here, "Array must be empty".to_owned())));
                    }
                } else {
                    for (index, item) in items.iter().enumerate() {
                        path.push(index.to_string());
                        let found = check(item_schema, item, path)?;
                        path.pop();
                        if found.is_some() {
                            return Ok(found);
                        }
                    }
                }
            }
        }
        ("object", Value::Object(object)) => {
            let count = object.len() as i64;
            if let Some(min) = int_keyword(map, "minProperties")?
                && count < min
            {
                return Ok(Some((
                    here,
                    format!("Object must have at least {min} properties, {count} found"),
                )));
            }
            if let Some(max) = int_keyword(map, "maxProperties")?
                && count > max
            {
                return Ok(Some((
                    here,
                    format!("Object must have at most {max} properties, {count} found"),
                )));
            }
            if let Some(required) = map.get("required") {
                let names = required.as_array().ok_or("a non-list required")?;
                for name in names {
                    let name = name.as_str().ok_or("a non-string required name")?;
                    if !object.contains_key(name) {
                        return Ok(Some((
                            here,
                            format!("The required properties ({name}) are missing"),
                        )));
                    }
                }
            }
            let mut checked: Vec<&str> = Vec::new();
            if let Some(properties) = map.get("properties") {
                let properties = properties.as_object().ok_or("a non-object properties")?;
                checked.extend(properties.keys().map(String::as_str));
                for (name, sub) in properties {
                    let Some(value) = object.get(name) else {
                        continue;
                    };
                    if sub == &Value::Bool(false) {
                        return Ok(Some((here, format!("Property '{name}' is not allowed"))));
                    }
                    path.push(name.clone());
                    let found = check(sub, value, path)?;
                    path.pop();
                    if found.is_some() {
                        return Ok(found);
                    }
                }
            }
            if let Some(additional) = map.get("additionalProperties") {
                let unchecked: Vec<&String> = object
                    .keys()
                    .filter(|key| !checked.contains(&key.as_str()))
                    .collect();
                match additional {
                    Value::Bool(true) => {}
                    _ if unchecked.is_empty() => {}
                    Value::Bool(false) => {
                        let names: Vec<&str> = unchecked.iter().map(|name| name.as_str()).collect();
                        return Ok(Some((
                            here,
                            format!(
                                "Additional object properties are not allowed: {}",
                                names.join(", ")
                            ),
                        )));
                    }
                    sub => {
                        for name in unchecked {
                            path.push(name.clone());
                            let found = check(sub, &object[name.as_str()], path)?;
                            path.pop();
                            if found.is_some() {
                                return Ok(found);
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
    Ok(None)
}
