//! What a model's reply is worth to a run.

use serde_json::Value;
use crate::extract_code;

/// What a model's reply is worth to a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The request failed, so there is no answer.
    Unavailable,
    /// The answer holds no code block.
    NoCode,
    /// The new contents of the file.
    Code(String),
}

impl Reply {
    /// Classify the recorded result of a model request.
    #[must_use]
    pub fn of(result: &Value) -> Self {
        if result["error"].is_string() {
            return Reply::Unavailable;
        }
        let text = result["response"].as_str().unwrap_or("");
        match extract_code(text) {
            Some(code) => Reply::Code(code),
            None => Reply::NoCode,
        }
    }
}
