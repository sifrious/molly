//! Checks a step document against the JSON Schema of its Rust type, field by field.
//!
//! serde stops at the first problem. This check walks the whole document against the schema
//! that `schemars` derives from the same type, so one refusal lists every field that is
//! wrong, with the fields or values that would be accepted there. `SchemaCheck` in
//! `src/Loop/Handoff/SchemaCheck.php` walks the checked-in copy of the schema in the same
//! order with the same rules, so PHP and Rust refuse a document with the same list.

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

/// What is wrong with a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The object has no field with this name.
    UnknownField,
    /// The value has another JSON type, such as `null` where text is needed.
    InvalidType,
    /// A field without a default is not there.
    MissingField,
    /// The text is not a value of the enum, or not a kind of the tagged object.
    InvalidVariant,
    /// The document has a `schema_version` that this build does not read.
    UnsupportedVersion,
    /// The type and shape are right and the value is not, such as a number out of range or a
    /// change record whose id does not follow from its signal.
    InvalidValue,
}

/// One field of a refused document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldError {
    /// Where the field is, such as `record.plan.review.checks_run[0]`. Empty for the document.
    pub path: String,
    pub kind: ErrorKind,
    pub message: String,
    /// For an unknown field: the field with the closest name, when one is close enough.
    pub suggestion: Option<String>,
    /// For an unknown field: the fields of the object. For an invalid variant or a missing
    /// tag: the accepted values. For an unsupported version: the version that this build reads.
    pub allowed_values: Vec<String>,
}

impl FieldError {
    fn new(path: &str, kind: ErrorKind, message: String) -> Self {
        Self {
            path: path.to_owned(),
            kind,
            message,
            suggestion: None,
            allowed_values: Vec::new(),
        }
    }

    fn allowing(mut self, values: Vec<String>) -> Self {
        self.allowed_values = values;
        self
    }
}

/// The JSON Schema of the documents of type `T`, with every type it uses under `$defs`.
#[must_use]
pub fn schema_for<T: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft2020_12().for_deserialize();
    settings
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
}

/// Every field of the document that the schema of `T` refuses.
#[must_use]
pub fn validate<T: JsonSchema>(document: &Value) -> Vec<FieldError> {
    check_against(&schema_for::<T>(), document)
}

/// Every field of the document that the schema refuses. A `schema_version` that this build
/// does not read is then the only error, because a document of another version follows other
/// rules.
#[must_use]
pub fn check_against(schema: &Value, document: &Value) -> Vec<FieldError> {
    let walk = Walk {
        defs: schema.get("$defs").and_then(Value::as_object),
    };
    let mut errors = Vec::new();
    walk.value(schema, document, "", &mut errors);
    let version = errors
        .iter()
        .find(|e| e.kind == ErrorKind::UnsupportedVersion && e.path == "schema_version");
    match version {
        Some(version) => vec![version.clone()],
        None => errors,
    }
}

struct Walk<'a> {
    defs: Option<&'a Map<String, Value>>,
}

impl<'a> Walk<'a> {
    /// The schema that a `$ref` names, or the schema itself.
    fn resolve(&self, schema: &'a Value) -> &'a Value {
        let name = schema.get("$ref").and_then(Value::as_str);
        let name = name.and_then(|reference| reference.strip_prefix("#/$defs/"));
        match name.and_then(|name| self.defs?.get(name)) {
            Some(definition) => self.resolve(definition),
            None => schema,
        }
    }

    fn value(&self, schema: &'a Value, value: &Value, path: &str, errors: &mut Vec<FieldError>) {
        let Some(schema) = self.resolve(schema).as_object() else {
            return;
        };
        let alternatives = schema.get("oneOf").or_else(|| schema.get("anyOf"));
        if let Some(Value::Array(alternatives)) = alternatives {
            self.alternatives(alternatives, value, path, errors);
            return;
        }
        if let Some(types) = schema.get("type")
            && !has_type(types, value)
        {
            let message = format!(
                "invalid type: {}, expected {}",
                found(value),
                expected(types)
            );
            errors.push(FieldError::new(path, ErrorKind::InvalidType, message));
            return;
        }
        if let Some(constant) = schema.get("const") {
            if constant != value {
                errors.push(not_constant(path, constant, value));
            }
            return;
        }
        if let Some(Value::Array(allowed)) = schema.get("enum") {
            if !allowed.contains(value) {
                let allowed: Vec<&Value> = allowed.iter().collect();
                errors.push(not_allowed(path, &allowed, value));
            }
            return;
        }
        match value {
            Value::Object(fields) => self.object(schema, fields, path, errors),
            Value::Array(items) => {
                let Some(item) = schema.get("items") else {
                    return;
                };
                for (i, value) in items.iter().enumerate() {
                    self.value(item, value, &format!("{path}[{i}]"), errors);
                }
            }
            Value::Number(number) => errors.extend(out_of_range(schema, number, path)),
            _ => {}
        }
    }

    /// `oneOf` and `anyOf`: an optional value, the values of an enum, a tagged object, or
    /// else the alternative that fits best.
    fn alternatives(
        &self,
        alternatives: &'a [Value],
        value: &Value,
        path: &str,
        errors: &mut Vec<FieldError>,
    ) {
        let resolved = alternatives.iter().map(|a| self.resolve(a));
        let (nulls, others): (Vec<&Value>, Vec<&Value>) = resolved.partition(|a| is_null(a));
        if value.is_null() && !nulls.is_empty() {
            return;
        }
        if let [only] = others[..] {
            self.value(only, value, path, errors);
            return;
        }
        if let Some(allowed) = constants(&others) {
            if !allowed.contains(&value) {
                errors.push(not_allowed(path, &allowed, value));
            }
            return;
        }
        if let Some(tag) = discriminator(&others) {
            self.tagged(&others, tag, value, path, errors);
            return;
        }
        let mut best: Option<Vec<FieldError>> = None;
        for alternative in others {
            let mut found = Vec::new();
            self.value(alternative, value, path, &mut found);
            if found.is_empty() {
                return;
            }
            if best.as_ref().is_none_or(|best| found.len() < best.len()) {
                best = Some(found);
            }
        }
        errors.extend(best.unwrap_or_default());
    }

    /// An object whose `tag` field says which alternative it is.
    fn tagged(
        &self,
        alternatives: &[&'a Value],
        tag: &str,
        value: &Value,
        path: &str,
        errors: &mut Vec<FieldError>,
    ) {
        let Value::Object(fields) = value else {
            let message = format!("invalid type: {}, expected an object", found(value));
            errors.push(FieldError::new(path, ErrorKind::InvalidType, message));
            return;
        };
        let tag_of = |alternative: &&'a Value| &alternative["properties"][tag]["const"];
        let tags: Vec<&Value> = alternatives.iter().map(tag_of).collect();
        let at = join(path, tag);
        let Some(given) = fields.get(tag) else {
            let message = format!("missing field `{tag}`");
            let error = FieldError::new(&at, ErrorKind::MissingField, message);
            errors.push(error.allowing(tags.iter().map(|t| text(t)).collect()));
            return;
        };
        match alternatives.iter().find(|a| tag_of(a) == given) {
            Some(alternative) => self.value(alternative, value, path, errors),
            None => errors.push(not_allowed(&at, &tags, given)),
        }
    }

    /// Unknown fields in the order of the document, then missing fields and the fields that
    /// are there, in the order of the schema.
    fn object(
        &self,
        schema: &'a Map<String, Value>,
        fields: &Map<String, Value>,
        path: &str,
        errors: &mut Vec<FieldError>,
    ) {
        let properties = schema.get("properties").and_then(Value::as_object);
        let names: Vec<&str> = properties
            .into_iter()
            .flat_map(|p| p.keys().map(String::as_str))
            .collect();
        for (key, field) in fields {
            if properties.is_some_and(|p| p.contains_key(key)) {
                continue;
            }
            match schema.get("additionalProperties") {
                Some(Value::Bool(false)) => errors.push(unknown_field(path, key, &names)),
                Some(extra @ Value::Object(_)) => {
                    self.value(extra, field, &join(path, key), errors)
                }
                _ => {}
            }
        }
        let required = schema.get("required").and_then(Value::as_array);
        for name in required.into_iter().flatten().filter_map(Value::as_str) {
            if !fields.contains_key(name) {
                let message = format!("missing field `{name}`");
                let error = FieldError::new(&join(path, name), ErrorKind::MissingField, message);
                errors.push(error);
            }
        }
        for (name, property) in properties.into_iter().flatten() {
            if let Some(field) = fields.get(name) {
                self.value(property, field, &join(path, name), errors);
            }
        }
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn is_null(schema: &Value) -> bool {
    schema.get("type").and_then(Value::as_str) == Some("null")
}

/// The values of an enum whose variants are split over several schemas. `schemars` gives each
/// documented variant a `const` of its own and lists the others in one `enum`, in that order.
fn constants<'a>(alternatives: &[&'a Value]) -> Option<Vec<&'a Value>> {
    let mut values = Vec::new();
    for alternative in alternatives {
        if alternative.get("properties").is_some() {
            return None;
        }
        match (alternative.get("const"), alternative.get("enum")) {
            (Some(constant), _) => values.push(constant),
            (None, Some(Value::Array(listed))) => values.extend(listed),
            _ => return None,
        }
    }
    Some(values)
}

/// The field whose fixed text tells the alternatives apart.
fn discriminator<'a>(alternatives: &[&'a Value]) -> Option<&'a str> {
    let first = alternatives.first()?.get("properties")?.as_object()?;
    let fixed = |key: &str, a: &&Value| a["properties"][key]["const"].is_string();
    let names = first.keys().map(String::as_str);
    names
        .into_iter()
        .find(|key| alternatives.iter().all(|a| fixed(key, a)))
}

fn has_type(types: &Value, value: &Value) -> bool {
    let is = |name: &str| match name {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => true,
    };
    match types {
        Value::String(name) => is(name),
        Value::Array(names) => names.iter().filter_map(Value::as_str).any(is),
        _ => true,
    }
}

/// The JSON type of a value, in words.
pub(super) fn found(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "an integer",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// The JSON types that a schema takes, in words.
fn expected(types: &Value) -> String {
    let word = |name: &str| match name {
        "null" => "null",
        "boolean" => "a boolean",
        "integer" => "an integer",
        "number" => "a number",
        "string" => "a string",
        "array" => "a list",
        "object" => "an object",
        _ => "a value",
    };
    let names: Vec<&str> = match types {
        Value::String(name) => vec![word(name)],
        Value::Array(names) => names.iter().filter_map(Value::as_str).map(word).collect(),
        _ => vec!["a value"],
    };
    names.join(" or ")
}

/// A value as a message shows it: text without quotes, anything else as JSON.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn not_constant(path: &str, constant: &Value, value: &Value) -> FieldError {
    let version = path == "schema_version" || path.ends_with(".schema_version");
    if version {
        let message = format!("schema_version {} is not supported", text(value));
        let error = FieldError::new(path, ErrorKind::UnsupportedVersion, message);
        return error.allowing(vec![text(constant)]);
    }
    not_allowed(path, &[constant], value)
}

/// A value that is not one of the allowed texts.
fn not_allowed(path: &str, allowed: &[&Value], value: &Value) -> FieldError {
    let values = allowed.iter().map(|value| text(value)).collect();
    let error = if value.is_string() {
        let message = format!("unknown variant `{}`", text(value));
        FieldError::new(path, ErrorKind::InvalidVariant, message)
    } else {
        let message = format!("invalid type: {}, expected a string", found(value));
        FieldError::new(path, ErrorKind::InvalidType, message)
    };
    error.allowing(values)
}

fn unknown_field(path: &str, key: &str, names: &[&str]) -> FieldError {
    let message = format!("unknown field `{key}`");
    let mut error = FieldError::new(&join(path, key), ErrorKind::UnknownField, message);
    error.suggestion = did_you_mean(key, names);
    error.allowing(names.iter().map(|name| (*name).to_owned()).collect())
}

/// An integer outside the range of its Rust type.
fn out_of_range(schema: &Map<String, Value>, number: &Number, path: &str) -> Option<FieldError> {
    let minimum = schema
        .get("minimum")
        .and_then(Value::as_i64)
        .unwrap_or(i64::MIN);
    let maximum = match schema.get("format").and_then(Value::as_str) {
        Some("uint32") => u64::from(u32::MAX),
        Some("uint64" | "uint") => u64::MAX,
        _ => return None,
    };
    let within = match (number.as_i64(), number.as_u64()) {
        (_, Some(n)) => n <= maximum && i64::try_from(n).is_ok_and(|n| n >= minimum),
        (Some(n), None) => n >= minimum,
        (None, None) => true,
    };
    let message =
        format!("invalid value: {number}, expected an integer from {minimum} to {maximum}");
    (!within).then(|| FieldError::new(path, ErrorKind::InvalidValue, message))
}

/// The field that an unknown name is probably meant to be: the nearest by edit distance, or
/// one that contains the other. The first of equally near names wins.
fn did_you_mean(unknown: &str, names: &[&str]) -> Option<String> {
    let scored = names.iter().map(|name| (distance(unknown, name), *name));
    let close = scored.filter(|(distance, name)| is_close(unknown, name, *distance));
    let nearest = close.min_by_key(|(distance, _)| *distance);
    nearest.map(|(_, name)| name.to_owned())
}

fn is_close(unknown: &str, name: &str, distance: usize) -> bool {
    let (short, long) = if unknown.len() <= name.len() {
        (unknown, name)
    } else {
        (name, unknown)
    };
    distance <= (name.len() / 3).max(2) || (short.len() >= 4 && long.contains(short))
}

/// The Levenshtein distance over bytes, as PHP's `levenshtein` counts it.
fn distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            let substitute = previous[j] + usize::from(x != y);
            current.push(substitute.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::{did_you_mean, distance};

    #[test]
    fn distance_counts_edits() {
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("command", "command"), 0);
    }

    #[test]
    fn a_near_or_contained_name_is_suggested() {
        let names = [
            "path",
            "sha256",
            "command",
            "stated_reason",
            "output",
            "runs",
        ];
        assert_eq!(
            did_you_mean("lock_command", &names).as_deref(),
            Some("command")
        );
        assert_eq!(
            did_you_mean("stated_reasn", &names).as_deref(),
            Some("stated_reason")
        );
        assert_eq!(did_you_mean("exit_code", &names), None);
    }
}
