//! Port of `src/Settings/MollySettings.php`: documented defaults and PHP's recursive merge.
//!
//! Values are `molly-phpjson` arrays, so decoding and printing match PHP: numbers print the
//! way `json_encode` prints them, and objects keyed `"0".."n-1"` are lists.

use molly_phpjson::{
    Array, DecodeError, EncodeError, Options, Value, decode, encode, key_from_str,
};

/// `MollySettings::SCHEMA_VERSION`.
pub const SCHEMA_VERSION: u64 = 1;

/// `MollySettings::DEFAULTS`, in PHP's key order.
const DEFAULTS_JSON: &str = r#"{
    "runtime": {"agent": "ollama", "model": null},
    "loop": {"max_iterations": 3, "timeout_seconds": 180, "test_timeout_seconds": 120},
    "usage": {"allow_metered": false, "claude_code_dir": null, "local_min_free_gb": 8}
}"#;

/// Why settings could not be built from text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    /// The text is not valid JSON for PHP's `json_decode`.
    Decode(DecodeError),
    /// The JSON is valid but is not an object or list, so `fromArray` would reject it.
    NotAnArray,
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingsError::Decode(error) => write!(formatter, "{error}"),
            SettingsError::NotAnArray => {
                formatter.write_str("settings overrides must be a JSON object")
            }
        }
    }
}

impl std::error::Error for SettingsError {}

/// `MollySettings::DEFAULTS`.
///
/// # Panics
///
/// Never: the defaults are a fixed, valid JSON object.
#[must_use]
pub fn defaults() -> Array {
    match decode(DEFAULTS_JSON, 512) {
        Ok(Value::Array(array)) => array,
        _ => unreachable!("the defaults literal is a JSON object"),
    }
}

/// `MollySettings::merge($base, $overrides)`.
///
/// An override replaces the base value, except that an array override merges into a base
/// value that is a non-empty array with string or gapped keys (`isAssoc`).
#[must_use]
pub fn merge(base: &Array, overrides: &Array) -> Array {
    let mut merged = base.clone();
    for (key, value) in overrides.iter() {
        let nested = match (value, merged.get(key)) {
            (Value::Array(incoming), Some(Value::Array(current))) if current.is_assoc() => {
                Some(merge(current, incoming))
            }
            _ => None,
        };
        merged.set(
            key.clone(),
            nested.map_or_else(|| value.clone(), Value::Array),
        );
    }

    merged
}

/// The entries of `values` whose key `shape` has, at every level, in the order of `values`.
fn known(values: &Array, shape: &Array) -> Array {
    let mut kept = Array::new();
    for (key, value) in values.iter() {
        match (value, shape.get(key)) {
            (_, None) => {}
            (Value::Array(inner), Some(Value::Array(inner_shape))) => {
                kept.set(key.clone(), Value::Array(known(inner, inner_shape)));
            }
            (_, Some(_)) => {
                kept.set(key.clone(), value.clone());
            }
        }
    }
    kept
}

/// `MollySettings::fromArray($overrides)->toArray()`. A key that is not in the defaults is dropped.
#[must_use]
pub fn from_overrides(overrides: &Array) -> Array {
    let defaults = defaults();
    merge(&defaults, &known(overrides, &defaults))
}

/// `MollySettings::fromArray(json_decode($text, true))->toArray()`.
///
/// # Errors
///
/// [`SettingsError`] for text PHP does not decode, or JSON that is not an array.
pub fn from_overrides_text(text: &str) -> Result<Array, SettingsError> {
    match decode(text, 512).map_err(SettingsError::Decode)? {
        Value::Array(overrides) => Ok(from_overrides(&overrides)),
        _ => Err(SettingsError::NotAnArray),
    }
}

/// `json_encode($settings, JSON_UNESCAPED_SLASHES)`: compact, with non-ASCII escaped.
///
/// # Errors
///
/// [`EncodeError`] for a value PHP's `json_encode` refuses, such as a float that is infinite.
pub fn to_json(settings: &Array) -> Result<String, EncodeError> {
    encode(
        &Value::Array(settings.clone()),
        Options {
            escape_unicode: true,
            ..Options::default()
        },
    )
}

/// `json_encode($settings, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)`, which is how
/// `SettingsStore` writes `settings.json` (it adds a final newline).
///
/// # Errors
///
/// [`EncodeError`] as for [`to_json`].
pub fn to_pretty_json(settings: &Array) -> Result<String, EncodeError> {
    encode(
        &Value::Array(settings.clone()),
        Options {
            escape_unicode: true,
            pretty_print: true,
            ..Options::default()
        },
    )
}

/// `usage.allow_metered` of merged settings: true only for the JSON value `true`. The metered
/// API provider is built only when a workflow lists `anthropic-api` and this is true;
/// otherwise the run stops with `metered_not_allowed` (exit 5).
#[must_use]
pub fn allow_metered(settings: &Array) -> bool {
    matches!(usage(settings, "allow_metered"), Some(Value::Bool(true)))
}

/// `usage.claude_code_dir` of merged settings: where the Claude Code usage files live, or
/// `None` for the provider's own default.
#[must_use]
pub fn claude_code_dir(settings: &Array) -> Option<String> {
    match usage(settings, "claude_code_dir") {
        Some(Value::Str(dir)) if !dir.is_empty() => Some(dir.clone()),
        _ => None,
    }
}

fn usage<'a>(settings: &'a Array, name: &str) -> Option<&'a Value> {
    match settings.get(&key_from_str("usage"))? {
        Value::Array(usage) => usage.get(&key_from_str(name)),
        _ => None,
    }
}
