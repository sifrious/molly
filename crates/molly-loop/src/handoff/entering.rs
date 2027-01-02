//! The check of every step record in a document that enters the loop.

use super::{FieldError, read_step_record};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::fmt;

/// Why the loop refused a document: the whole reason in one text, and each refused field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub error: String,
    /// Empty when the reason is not about the fields of a step record.
    pub fields: Vec<FieldError>,
}

impl From<String> for Refusal {
    fn from(error: String) -> Self {
        Self {
            error,
            fields: Vec::new(),
        }
    }
}

impl From<Vec<FieldError>> for Refusal {
    fn from(fields: Vec<FieldError>) -> Self {
        let lines: Vec<String> = fields.iter().map(line).collect();
        Self {
            error: lines.join("; "),
            fields,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.error)
    }
}

impl std::error::Error for Refusal {}

fn line(field: &FieldError) -> String {
    let suggestion = field.suggestion.as_ref();
    let suggestion =
        suggestion.map_or_else(String::new, |name| format!(", did you mean `{name}`?"));
    format!("{}: {}{suggestion}", field.path, field.message)
}

/// Reads a JSON document that holds a run, an entry or a record, and checks each step record in it
/// against the schema of its step before serde builds it.
///
/// # Errors
/// Every refused field of every record, or the reason that the document is not a `T`.
pub fn read_document<T: DeserializeOwned>(input: &[u8]) -> Result<T, Refusal> {
    read_checked(input, check_records)
}

/// Reads a document that is itself one step record.
pub(crate) fn read_record<T: DeserializeOwned>(input: &[u8]) -> Result<T, Refusal> {
    read_checked(input, |record| check_record(record, ""))
}

fn read_checked<T: DeserializeOwned>(
    input: &[u8],
    check: impl Fn(&mut Value) -> Vec<FieldError>,
) -> Result<T, Refusal> {
    let document: Value = serde_json::from_slice(input).map_err(|error| error.to_string())?;
    let mut checked = document.clone();
    let errors = check(&mut checked);
    if !errors.is_empty() {
        return Err(errors.into());
    }
    // Serde names the line of an error, and refuses a field that is there twice, only when it
    // reads the text itself.
    let read = if checked == document {
        serde_json::from_slice(input)
    } else {
        serde_json::from_value(checked)
    };
    read.map_err(|error| error.to_string().into())
}

/// Checks the records of a document with a `run`, an `entry` or a `record` against the schema
/// of their step. A record of the current version is left as the run keeps it, without its
/// version.
/// Every error has its path in the document.
fn check_records(document: &mut Value) -> Vec<FieldError> {
    let mut errors = Vec::new();
    if let Some(entries) = document
        .pointer_mut("/run/entries")
        .and_then(Value::as_array_mut)
    {
        for (i, entry) in entries.iter_mut().enumerate() {
            if let Some(record) = entry.get_mut("record") {
                errors.extend(check_record(record, &format!("run.entries[{i}].record")));
            }
        }
    }
    for (pointer, path) in [("/entry/record", "entry.record"), ("/record", "record")] {
        if let Some(record) = document.pointer_mut(pointer) {
            errors.extend(check_record(record, path));
        }
    }
    errors
}

/// Checks one record of any version, which is at `path` in its document.
fn check_record(record: &mut Value, path: &str) -> Vec<FieldError> {
    let versioned = record.get("schema_version").is_some();
    if let Err(mut errors) = read_step_record(record.clone()) {
        for error in &mut errors {
            // A record without a version was checked with its fields under `record`.
            let inner = error.path.strip_prefix("record").filter(|_| !versioned);
            let inner = inner.map_or(error.path.as_str(), |rest| rest.trim_start_matches('.'));
            error.path = match (path, inner) {
                ("", inner) => inner.to_owned(),
                (path, "") => path.to_owned(),
                (path, inner) => format!("{path}.{inner}"),
            };
        }
        return errors;
    }
    if versioned {
        *record = without_version(record);
    }
    Vec::new()
}

/// `{"step": ..., "schema_version": 1, "record": {fields}}` as `{"step": ..., fields}`.
fn without_version(record: &Value) -> Value {
    let mut fields = Map::new();
    fields.insert("step".to_owned(), record["step"].clone());
    if let Some(inner) = record["record"].as_object() {
        fields.extend(inner.clone());
    }
    Value::Object(fields)
}
