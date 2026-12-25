//! The `RuntimeException` messages of the PHP classes. Each message starts with its code, as in
//! `SETTINGS_INVALID: <path> is not valid JSON.`

/// A failure whose message is exactly the message PHP throws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodedError(pub String);

impl CodedError {
    /// A failure with this message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The code before the first `: `, such as `JOURNAL_PATH_INVALID`.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        let (code, _) = self.0.split_once(": ")?;
        let is_code = !code.is_empty()
            && code
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');

        is_code.then_some(code)
    }
}

impl std::fmt::Display for CodedError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CodedError {}
