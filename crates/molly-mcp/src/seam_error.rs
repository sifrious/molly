//! `Sifrious\Molly\Seams\SeamError`: the error every seam tool reports, with its repair hint.

use serde_json::{Value, json};

/// Splits `CODE: text` the way `CodedMessage::split` does: an all-caps token, a colon, one space.
pub fn split_code(message: &str) -> (Option<&str>, &str) {
    let Some((code, rest)) = message.split_once(": ") else {
        return (None, message);
    };
    let mut chars = code.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && code.len() >= 2
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if valid {
        (Some(code), rest)
    } else {
        (None, message)
    }
}

/// A seam failure. `message` excludes the `CODE: ` prefix, which [`SeamFailure::to_value`] adds.
#[derive(Debug, Clone, PartialEq)]
pub struct SeamFailure {
    pub code: String,
    pub message: String,
    pub file: String,
    pub expected: Value,
    pub observed: Value,
    pub repair: String,
    pub retryable: bool,
}

pub const DEFAULT_REPAIR: &str = "Correct the named file and create a new plan revision.";

impl SeamFailure {
    pub fn new(code: &str, message: &str, file: &str) -> Self {
        Self {
            code: code.to_owned(),
            message: message.to_owned(),
            file: file.to_owned(),
            expected: Value::Null,
            observed: Value::Null,
            repair: DEFAULT_REPAIR.to_owned(),
            retryable: false,
        }
    }

    pub fn expected(mut self, expected: Value) -> Self {
        self.expected = expected;
        self
    }

    pub fn observed(mut self, observed: Value) -> Self {
        self.observed = observed;
        self
    }

    pub fn repair(mut self, repair: &str) -> Self {
        self.repair = repair.to_owned();
        self
    }

    /// `SeamError::from(Throwable)` for a plain runtime exception message.
    pub fn from_message(message: &str) -> Self {
        let (code, text) = split_code(message);
        Self::new(code.unwrap_or("ENVIRONMENT_UNAVAILABLE"), text, "request")
            .repair("Correct the reported environment or input, then retry the same request key.")
    }

    /// The exception message, `CODE: text`.
    pub fn full_message(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }

    /// `SeamError::toArray()`.
    pub fn to_value(&self) -> Value {
        json!({
            "code": self.code,
            "message": self.full_message(),
            "file": self.file,
            "expected": self.expected,
            "observed": self.observed,
            "retryable": self.retryable,
            "evidence": [],
            "next_action": self.repair,
        })
    }
}

impl std::fmt::Display for SeamFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.full_message())
    }
}

impl std::error::Error for SeamFailure {}

impl SeamFailure {
    /// An operation the Rust server does not port. It fails closed and never reports success.
    pub fn unavailable(operation: &str, reason: &str) -> Self {
        Self::new(
            "SEAM_OPERATION_UNAVAILABLE",
            &format!("The Rust Molly server does not serve the {operation} operation: {reason}"),
            "operation",
        )
        .expected(serde_json::json!(
            "molly:seam through the PHP server (mcp:start molly)"
        ))
        .observed(serde_json::json!(operation))
        .repair("Run this operation through the PHP Molly MCP server or molly:seam.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_leading_code_only() {
        assert_eq!(
            split_code("TASK_NOT_FOUND: No task."),
            (Some("TASK_NOT_FOUND"), "No task.")
        );
        assert_eq!(
            split_code("PDO::prepare(): failed"),
            (None, "PDO::prepare(): failed")
        );
        assert_eq!(split_code("A: x"), (None, "A: x"));
    }
}
