//! Port of `src/Settings/MollySettings.php`: documented defaults and PHP's recursive merge.

use serde_json::{Map, Value};

/// `MollySettings::SCHEMA_VERSION`.
pub const SCHEMA_VERSION: u64 = 1;

/// `MollySettings::DEFAULTS`, in PHP's key order.
pub fn defaults() -> Map<String, Value> {
    todo!("MME-9514 loop task settings-merge")
}

/// `MollySettings::merge($base, $overrides)`, with `$overrides` decoded the way PHP decodes JSON.
pub fn merge(_base: &Map<String, Value>, _overrides: &Value) -> Map<String, Value> {
    todo!("MME-9514 loop task settings-merge")
}

/// `MollySettings::fromArray($overrides)->toArray()`.
pub fn from_overrides(overrides: &Value) -> Map<String, Value> {
    merge(&defaults(), overrides)
}
