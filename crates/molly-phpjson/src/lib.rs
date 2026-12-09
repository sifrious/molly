//! PHP-compatible JSON: `json_decode($text, true, $depth)` and `json_encode($value, FLAGS)`.
//!
//! Molly's Rust ports have to produce the same bytes as the PHP they replace. `serde_json`
//! does not: it prints `1.0` where PHP prints `1`, keeps integers above `PHP_INT_MAX`, reads
//! some float literals one unit low, and keeps `{"0":"a"}` an object where PHP has a list.
//!
//! [`Value`] is shaped like a PHP value. [`Array`] is an ordered map with integer or string
//! keys, as in PHP. [`decode`] turns the text into those values and [`encode`] prints them
//! with `JSON_UNESCAPED_SLASHES` and, through [`Options`], `JSON_UNESCAPED_UNICODE` (the
//! default here), `JSON_PRESERVE_ZERO_FRACTION` and `JSON_PRETTY_PRINT`. The expected output
//! in `tests/goldens.tsv` comes from PHP itself: `tests/goldens.php` regenerates it.

mod array;
mod decode;
mod encode;
mod float;

pub use array::{Array, Key, Value, key_from_str};
pub use decode::{DecodeError, decode};
pub use encode::{EncodeError, Options, encode};
