//! Port of `PackFiles::canonical` in `src/Seams/PackFiles.php`: the canonical JSON bytes PHP
//! hashes and compares, including the shapes PHP's decoder gives JSON objects.

use serde_json::Value;

/// Canonical JSON for `value`, byte-identical to PHP's `PackFiles::canonical(json_decode(.., true))`.
pub fn canonical_json(_value: &Value) -> String {
    todo!("MME-9512 loop task seams-canonical")
}
