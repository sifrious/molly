//! PHP-compatible JSON: `json_decode($text, true, $depth, $flags)` and `json_encode($value, $flags)`
//! for Rust, with the same bytes, depth limits and `json_last_error()` codes as PHP 8.4.
//!
//! `serde_json` does not print what PHP prints: it writes `1.0` where PHP writes `1`, keeps
//! integers above `PHP_INT_MAX` as integers, and keeps `{"0":"a"}` an object where PHP has a
//! list. Use this crate when Rust code has to read or write JSON that PHP also reads or
//! writes, such as a file both sides own, or a hash computed over the encoded text.
//!
//! [`Value`] is shaped like a PHP value, and [`Array`] is an ordered map with integer or
//! string keys, as in PHP. [`decode`] and [`decode_with`] turn text into those values.
//! [`encode`] prints them with `JSON_UNESCAPED_SLASHES` and, through [`Options`],
//! `JSON_UNESCAPED_UNICODE` (the default here), `JSON_PRESERVE_ZERO_FRACTION` and
//! `JSON_PRETTY_PRINT`.
//!
//! ```
//! use molly_phpjson::{Options, decode, encode};
//!
//! // PHP: json_encode(json_decode('{"0":"a","1":1.0,"url":"a/b"}', true), 64 | 256)
//! let value = decode(r#"{"0":"a","1":1.0,"url":"a/b"}"#, 512).unwrap();
//! assert_eq!(
//!     encode(&value, Options::default()).unwrap(),
//!     r#"{"0":"a","1":1,"url":"a/b"}"#
//! );
//!
//! // A list: keys 0..n in order.
//! let list = decode(r#"{"0":"a","1":"b"}"#, 512).unwrap();
//! assert_eq!(encode(&list, Options::default()).unwrap(), r#"["a","b"]"#);
//! ```
//!
//! # Errors and `json_last_error()`
//!
//! [`DecodeError`] and [`EncodeError`] are the failures. Each has `php_error_code()`
//! returning an [`ErrorCode`], which holds the `JSON_ERROR_*` number and the
//! `json_last_error_msg()` text. [`DecodeError::Syntax`] covers three PHP codes, so
//! [`decode_error_code`] reports the exact one for a given text.
//!
//! ```
//! use molly_phpjson::{ErrorCode, decode, decode_error_code};
//!
//! assert!(decode("[1}", 512).is_err());
//! let code = decode_error_code("[1}", 512);
//! assert_eq!(code, ErrorCode::StateMismatch);
//! assert_eq!(code.code(), 2);
//! assert_eq!(code.message(), "State mismatch (invalid or malformed JSON)");
//! ```
//!
//! This crate produces `JSON_ERROR_NONE`, `_DEPTH`, `_STATE_MISMATCH`, `_CTRL_CHAR`,
//! `_SYNTAX`, `_UTF16` and `_INF_OR_NAN`. The other five cannot happen: the input is a
//! `&str` (so no `_UTF8`), and [`Value`] has no cycles, resources, objects or enums (so no
//! `_RECURSION`, `_UNSUPPORTED_TYPE`, `_INVALID_PROPERTY_NAME` or `_NON_BACKED_ENUM`).
//!
//! # Checked against PHP
//!
//! `tests/goldens.tsv` holds PHP's own output for thousands of inputs and `tests/goldens.php`
//! regenerates it. `fuzz/php_differential.rs` runs a seeded differential fuzz against a
//! local PHP 8.4; see the README for how to run it.

mod array;
mod code;
mod decode;
mod encode;
mod float;

pub use array::{Array, Key, Value, key_from_str};
pub use code::ErrorCode;
pub use decode::{DecodeError, DecodeOptions, decode, decode_error_code, decode_with};
pub use encode::{
    EncodeError, JSON_PRESERVE_ZERO_FRACTION, JSON_PRETTY_PRINT, JSON_UNESCAPED_SLASHES,
    JSON_UNESCAPED_UNICODE, Options, UnsupportedFlags, encode,
};
