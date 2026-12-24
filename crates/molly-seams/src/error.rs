//! The error shape of `src/Seams/SeamError.php`: a stable code, a message, the affected file, what
//! was expected and observed, a repair hint and whether a retry can help.

use std::fmt;

use serde_json::{Value, json};

/// The repair hint `SeamError` uses unless the thrower names another.
pub const DEFAULT_REPAIR: &str = "Correct the named file and create a new plan revision.";

/// Splits `CODE: text` the way `CodedMessage::split` does: an all-caps token, a colon, one space.
#[must_use]
pub fn split_code(message: &str) -> (Option<&str>, &str) {
    let Some((code, rest)) = message.split_once(": ") else {
        return (None, message);
    };
    let valid = code.len() >= 2
        && code.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if valid {
        (Some(code), rest)
    } else {
        (None, message)
    }
}

/// A seam read failure. `Display` gives `CODE: message`, like the PHP exception message.
#[derive(Debug, Clone, PartialEq)]
pub struct SeamError {
    pub code: String,
    /// The message without its `CODE: ` prefix.
    pub message: String,
    pub file: String,
    pub expected: Value,
    pub observed: Value,
    pub repair: String,
    pub retryable: bool,
}

impl SeamError {
    #[must_use]
    pub fn new(code: &str, message: &str, file: &str) -> Self {
        Self {
            code: code.to_string(),
            message: message.to_string(),
            file: file.to_string(),
            expected: Value::Null,
            observed: Value::Null,
            repair: DEFAULT_REPAIR.to_string(),
            retryable: false,
        }
    }

    #[must_use]
    pub fn expected(mut self, expected: Value) -> Self {
        self.expected = expected;
        self
    }

    #[must_use]
    pub fn observed(mut self, observed: Value) -> Self {
        self.observed = observed;
        self
    }

    #[must_use]
    pub fn repair(mut self, repair: &str) -> Self {
        self.repair = repair.to_string();
        self
    }

    /// `SeamError::from(Throwable)` for a plain runtime exception message.
    #[must_use]
    pub fn from_message(message: &str) -> Self {
        let (code, text) = split_code(message);
        Self::new(code.unwrap_or("ENVIRONMENT_UNAVAILABLE"), text, "request")
            .repair("Correct the reported environment or input, then retry the same request key.")
    }

    /// The exception message, `CODE: text`.
    #[must_use]
    pub fn full_message(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }

    /// `SeamError::toArray()`.
    #[must_use]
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

    /// A check this crate cannot evaluate. It fails closed and never reports success.
    #[must_use]
    pub fn unavailable(operation: &str, reason: &str) -> Self {
        Self::new(
            "SEAM_OPERATION_UNAVAILABLE",
            &format!("The Rust seam reader does not serve the {operation} operation: {reason}"),
            "operation",
        )
        .expected(json!("molly:seam through PHP"))
        .observed(json!(operation))
        .repair("Run this operation through molly:seam in PHP.")
    }
}

impl fmt::Display for SeamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.full_message())
    }
}

impl std::error::Error for SeamError {}
