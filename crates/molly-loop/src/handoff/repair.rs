//! The prompt that asks a model to fix a refused document.

use super::{ErrorKind, FieldError};

/// Turns the errors of a refused document into a short prompt that names each field and the
/// change it needs. `document` says what was refused, such as `statement output`.
#[must_use]
pub fn format_repair_prompt(document: &str, errors: &[FieldError]) -> String {
    let fields = if errors.len() == 1 { "field" } else { "fields" };
    let mut prompt = format!(
        "The {document} was refused. Fix {} {fields} and send the whole document again:\n",
        errors.len()
    );
    for error in errors {
        prompt.push_str("- ");
        prompt.push_str(&line(error));
        prompt.push('\n');
    }
    prompt.push_str("Keep every other field as it is.");
    prompt
}

fn line(error: &FieldError) -> String {
    let at = if error.path.is_empty() {
        "The document".to_owned()
    } else {
        format!("`{}`", error.path)
    };
    let values = quoted(&error.allowed_values);
    let action = match (error.kind, &error.suggestion) {
        (ErrorKind::UnknownField, Some(suggestion)) => format!(" Rename it to `{suggestion}`."),
        (ErrorKind::UnknownField, None) if values.is_empty() => " Remove it.".to_owned(),
        (ErrorKind::UnknownField, None) => format!(" Remove it. Valid fields: {values}."),
        (ErrorKind::UnsupportedVersion, _) => format!(" Write the document in version {values}."),
        (ErrorKind::MissingField, _) if values.is_empty() => " Add it.".to_owned(),
        (_, _) if values.is_empty() => String::new(),
        (_, _) => format!(" Use one of: {values}."),
    };
    format!("{at}: {}.{action}", error.message)
}

fn quoted(values: &[String]) -> String {
    let quoted: Vec<String> = values.iter().map(|value| format!("`{value}`")).collect();
    quoted.join(", ")
}
