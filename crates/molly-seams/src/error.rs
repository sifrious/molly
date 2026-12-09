//! The error shape of `src/Seams/SeamError.php`: a stable code, a message and the affected file.

use std::fmt;

/// A seam read failure. `Display` gives `CODE: message`, like the PHP exception message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeamError {
    pub code: String,
    pub message: String,
    pub file: String,
}

impl SeamError {
    pub fn new(code: &str, message: &str, file: &str) -> Self {
        Self {
            code: code.to_string(),
            message: message.to_string(),
            file: file.to_string(),
        }
    }
}

impl fmt::Display for SeamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SeamError {}
