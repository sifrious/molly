//! Port of `PackFiles::canonical` in `src/Seams/PackFiles.php`: the canonical JSON bytes PHP
//! hashes and compares.
//!
//! PHP orders every non-list array with `ksort(SORT_STRING)`, then `json_encode`s it with
//! `JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION`. The
//! decoding and printing come from `molly-phpjson`, which is checked against PHP itself.

use molly_phpjson::{DecodeError, EncodeError, Options, Value, decode, encode};

/// Why a canonical form could not be produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalError {
    Decode(DecodeError),
    Encode(EncodeError),
}

impl std::fmt::Display for CanonicalError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CanonicalError::Decode(error) => write!(formatter, "{error}"),
            CanonicalError::Encode(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for CanonicalError {}

/// `PackFiles::canonical($value)` for a value PHP decoded.
///
/// # Errors
///
/// [`EncodeError`] for a non-finite float or a value nested deeper than PHP allows.
pub fn canonical_json(value: &Value) -> Result<String, EncodeError> {
    encode(
        &ordered(value),
        Options {
            preserve_zero_fraction: true,
            ..Options::default()
        },
    )
}

/// `PackFiles::canonical(json_decode($text, true))`, with `json_decode`'s default depth of 512.
///
/// # Errors
///
/// [`CanonicalError`] for text PHP would refuse to decode or to encode.
pub fn canonical_json_from_text(text: &str) -> Result<String, CanonicalError> {
    let value = decode(text, 512).map_err(CanonicalError::Decode)?;

    canonical_json(&value).map_err(CanonicalError::Encode)
}

/// `PackFiles::ordered`: `ksort($value, SORT_STRING)` on every array that is not a list.
fn ordered(value: &Value) -> Value {
    match value {
        Value::Array(array) => {
            let mut array = array.clone();
            if !array.is_list() {
                array.ksort_string();
            }

            Value::Array(array.map_values(ordered))
        }
        other => other.clone(),
    }
}
