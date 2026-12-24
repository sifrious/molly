//! PHP's `json_last_error()` codes.

/// A value of `json_last_error()`, with the text `json_last_error_msg()` returns.
///
/// All twelve PHP codes are listed so that [`ErrorCode::from_code`] and
/// [`ErrorCode::message`] work for any code PHP can report. This crate can only
/// produce some of them; see [`DecodeError::php_error_code`](crate::DecodeError::php_error_code),
/// [`EncodeError::php_error_code`](crate::EncodeError::php_error_code) and
/// [`decode_error_code`](crate::decode_error_code).
///
/// ```
/// use molly_phpjson::ErrorCode;
///
/// assert_eq!(ErrorCode::Syntax.code(), 4);
/// assert_eq!(ErrorCode::Syntax.constant_name(), "JSON_ERROR_SYNTAX");
/// assert_eq!(ErrorCode::Syntax.message(), "Syntax error");
/// assert_eq!(ErrorCode::from_code(4), Some(ErrorCode::Syntax));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// `JSON_ERROR_NONE`, 0.
    None,
    /// `JSON_ERROR_DEPTH`, 1.
    Depth,
    /// `JSON_ERROR_STATE_MISMATCH`, 2: a `]` closing an object or a `}` closing an array.
    StateMismatch,
    /// `JSON_ERROR_CTRL_CHAR`, 3: a control character where PHP's scanner does not allow one.
    CtrlChar,
    /// `JSON_ERROR_SYNTAX`, 4.
    Syntax,
    /// `JSON_ERROR_UTF8`, 5. Never produced here: Rust strings are valid UTF-8.
    Utf8,
    /// `JSON_ERROR_RECURSION`, 6. Never produced here: [`Value`](crate::Value) cannot hold a cycle.
    Recursion,
    /// `JSON_ERROR_INF_OR_NAN`, 7.
    InfOrNan,
    /// `JSON_ERROR_UNSUPPORTED_TYPE`, 8. Never produced here: [`Value`](crate::Value) has no resources.
    UnsupportedType,
    /// `JSON_ERROR_INVALID_PROPERTY_NAME`, 9. Never produced here: objects always decode to arrays.
    InvalidPropertyName,
    /// `JSON_ERROR_UTF16`, 10: an unpaired surrogate in a `\u` escape.
    Utf16,
    /// `JSON_ERROR_NON_BACKED_ENUM`, 11. Never produced here: [`Value`](crate::Value) has no enums.
    NonBackedEnum,
}

impl ErrorCode {
    /// Every code, in PHP's numeric order.
    pub const ALL: [ErrorCode; 12] = [
        ErrorCode::None,
        ErrorCode::Depth,
        ErrorCode::StateMismatch,
        ErrorCode::CtrlChar,
        ErrorCode::Syntax,
        ErrorCode::Utf8,
        ErrorCode::Recursion,
        ErrorCode::InfOrNan,
        ErrorCode::UnsupportedType,
        ErrorCode::InvalidPropertyName,
        ErrorCode::Utf16,
        ErrorCode::NonBackedEnum,
    ];

    /// The integer `json_last_error()` returns.
    #[must_use]
    pub fn code(self) -> i32 {
        match self {
            ErrorCode::None => 0,
            ErrorCode::Depth => 1,
            ErrorCode::StateMismatch => 2,
            ErrorCode::CtrlChar => 3,
            ErrorCode::Syntax => 4,
            ErrorCode::Utf8 => 5,
            ErrorCode::Recursion => 6,
            ErrorCode::InfOrNan => 7,
            ErrorCode::UnsupportedType => 8,
            ErrorCode::InvalidPropertyName => 9,
            ErrorCode::Utf16 => 10,
            ErrorCode::NonBackedEnum => 11,
        }
    }

    /// The code for a `json_last_error()` value, or `None` (the `Option`) for a number PHP
    /// does not define.
    #[must_use]
    pub fn from_code(code: i32) -> Option<ErrorCode> {
        ErrorCode::ALL
            .into_iter()
            .find(|candidate| candidate.code() == code)
    }

    /// The name of the PHP constant, such as `JSON_ERROR_SYNTAX`.
    #[must_use]
    pub fn constant_name(self) -> &'static str {
        match self {
            ErrorCode::None => "JSON_ERROR_NONE",
            ErrorCode::Depth => "JSON_ERROR_DEPTH",
            ErrorCode::StateMismatch => "JSON_ERROR_STATE_MISMATCH",
            ErrorCode::CtrlChar => "JSON_ERROR_CTRL_CHAR",
            ErrorCode::Syntax => "JSON_ERROR_SYNTAX",
            ErrorCode::Utf8 => "JSON_ERROR_UTF8",
            ErrorCode::Recursion => "JSON_ERROR_RECURSION",
            ErrorCode::InfOrNan => "JSON_ERROR_INF_OR_NAN",
            ErrorCode::UnsupportedType => "JSON_ERROR_UNSUPPORTED_TYPE",
            ErrorCode::InvalidPropertyName => "JSON_ERROR_INVALID_PROPERTY_NAME",
            ErrorCode::Utf16 => "JSON_ERROR_UTF16",
            ErrorCode::NonBackedEnum => "JSON_ERROR_NON_BACKED_ENUM",
        }
    }

    /// The text `json_last_error_msg()` returns on PHP 8.4.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            ErrorCode::None => "No error",
            ErrorCode::Depth => "Maximum stack depth exceeded",
            ErrorCode::StateMismatch => "State mismatch (invalid or malformed JSON)",
            ErrorCode::CtrlChar => "Control character error, possibly incorrectly encoded",
            ErrorCode::Syntax => "Syntax error",
            ErrorCode::Utf8 => "Malformed UTF-8 characters, possibly incorrectly encoded",
            ErrorCode::Recursion => "Recursion detected",
            ErrorCode::InfOrNan => "Inf and NaN cannot be JSON encoded",
            ErrorCode::UnsupportedType => "Type is not supported",
            ErrorCode::InvalidPropertyName => "The decoded property name is invalid",
            ErrorCode::Utf16 => "Single unpaired UTF-16 surrogate in unicode escape",
            ErrorCode::NonBackedEnum => "Non-backed enums have no default serialization",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}
