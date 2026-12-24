//! `molly_guide`, ported from `src/Mcp/MollyGuide.php` and `src/PlanningGuide.php`.

use std::fs;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::php_json::php_assoc;
use crate::server::{MollyConfig, ToolOutcome};
use crate::validator::{Failures, Rule, Rules, validate};

fn rules() -> Rules {
    vec![
        (
            "operation",
            vec![Rule::Required, Rule::In(&["graph", "source"])],
        ),
        (
            "id",
            vec![
                Rule::RequiredIf("operation", &["source"]),
                Rule::String,
                Rule::Max(100),
            ],
        ),
    ]
}

/// Validates the way `MollyGuide::handle` does and returns Laravel's failures.
pub fn validate_input(input: &Value) -> Failures {
    validate(input, &rules())
}

pub fn call(config: &MollyConfig, arguments: &Value) -> ToolOutcome {
    let failures = validate_input(arguments);
    if !failures.is_empty() {
        return ToolOutcome::Error(failures.joined());
    }
    let result = if arguments.get("operation").and_then(Value::as_str) == Some("graph") {
        graph(config)
    } else {
        let id = arguments
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        source(config, id)
    };
    match result {
        Ok(value) => ToolOutcome::Structured(value),
        Err(message) => ToolOutcome::Error(message),
    }
}

/// `PlanningGuide::graph`: `resources/planning/guide.json`, decoded as PHP arrays.
pub fn graph(config: &MollyConfig) -> Result<Value, String> {
    let path = config.package_root.join("resources/planning/guide.json");
    let text = fs::read_to_string(&path).map_err(|_| {
        format!(
            "GUIDE_GRAPH_UNREADABLE: Molly could not read {}.",
            path.display()
        )
    })?;
    let decoded: Value = serde_json::from_str(&text).map_err(|_| {
        "GUIDE_GRAPH_UNREADABLE: The bundled planning guide is not valid JSON.".to_owned()
    })?;
    Ok(php_assoc(&decoded))
}

/// The Choices tail `ChoiceRequired` adds to its message: up to 20 labels, then "and N more".
pub fn choices_message(message: &str, labels: &[String]) -> String {
    if labels.is_empty() {
        return format!("{message} Molly found nothing to offer.");
    }
    let listed = labels
        .iter()
        .take(20)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let more = labels.len().saturating_sub(20);
    let tail = if more > 0 {
        format!(", and {more} more")
    } else {
        String::new()
    };
    format!("{message} Choices: {listed}{tail}.")
}

fn valid_source_path(path: &str) -> bool {
    let Some(name) = path
        .strip_prefix("sources/")
        .and_then(|rest| rest.strip_suffix(".md"))
    else {
        return false;
    };
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `PlanningGuide::source`: the source record plus its `content`, checked against its digest.
pub fn source(config: &MollyConfig, id: &str) -> Result<Value, String> {
    let graph = graph(config)?;
    let sources = graph
        .get("sources")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for source in &sources {
        if source.get("id").and_then(Value::as_str) != Some(id) {
            continue;
        }
        let path = source
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !valid_source_path(path) {
            return Err("GUIDE_SOURCE_INVALID: The bundled source path is invalid.".to_owned());
        }
        let file = config.package_root.join("resources/planning").join(path);
        let content = fs::read_to_string(&file).map_err(|_| {
            format!(
                "GUIDE_SOURCE_INVALID: Molly could not read {}.",
                file.display()
            )
        })?;
        if let Some(expected) = source.get("sha256").and_then(Value::as_str) {
            let actual = format!("{:x}", Sha256::digest(content.as_bytes()));
            if actual != expected {
                return Err(
                    "GUIDE_SOURCE_CHANGED: The bundled source does not match its recorded digest."
                        .to_owned(),
                );
            }
        }
        let mut record: Map<String, Value> = source.as_object().cloned().unwrap_or_default();
        record.insert("content".to_owned(), Value::String(content));
        return Ok(Value::Object(record));
    }
    let mut labels: Vec<String> = Vec::new();
    for source in &sources {
        if let Some(value) = source.get("id").and_then(Value::as_str)
            && !labels.iter().any(|label| label == value)
        {
            labels.push(value.to_owned());
        }
    }
    Err(choices_message(
        "GUIDE_SOURCE_NOT_FOUND: Choose a source from the bundled graph.",
        &labels,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_list_twenty_labels_then_count_the_rest() {
        let labels: Vec<String> = (1..=22).map(|n| format!("s{n}")).collect();
        let text = choices_message("X: pick.", &labels);
        assert!(text.ends_with("s20, and 2 more."), "{text}");
        assert_eq!(
            choices_message("X: pick.", &[]),
            "X: pick. Molly found nothing to offer."
        );
    }

    #[test]
    fn source_paths_must_be_bundled_markdown() {
        assert!(valid_source_path("sources/laravel-queues.md"));
        assert!(!valid_source_path("sources/../x.md"));
        assert!(!valid_source_path("other/a.md"));
    }
}
