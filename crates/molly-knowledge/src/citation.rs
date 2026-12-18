//! Learning-path citations, ported from `src/Knowledge/LearningCitation.php`.

use serde_json::Value;

/// A citation of a file, optionally at a revision and a line range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningCitation {
    pub path: String,
    pub revision_ref: Option<String>,
    pub line_start: Option<i64>,
    pub line_end: Option<i64>,
}

impl LearningCitation {
    /// The PHP `toArray` shape, with keys in this order: `path`, `revisionRef`,
    /// `lineStart`, `lineEnd`. `None` becomes JSON null.
    pub fn to_value(&self) -> Value {
        todo!("MME-9513: port LearningCitation::toArray")
    }

    /// Mirrors `LearningCitation::fromArray` on a decoded JSON object:
    ///
    /// - `path` is PHP `(string)` of the value: a string as is, missing or null gives "",
    ///   an integer gives its decimal digits, true gives "1" and false gives "".
    /// - `revisionRef` is kept only when it is a JSON string; anything else is `None`.
    /// - `lineStart` and `lineEnd` are kept only when they are JSON integers that fit in an
    ///   `i64` (PHP `is_int`). Floats such as `3.0`, strings and larger numbers give `None`.
    pub fn from_value(_data: &Value) -> Self {
        todo!("MME-9513: port LearningCitation::fromArray")
    }
}
