//! Unit bookkeeping on a graph manifest, ported from `GraphManifest::withReplacedUnit` and
//! `GraphManifest::allReady` in `src/Knowledge/GraphManifest.php`. The manifest is its normalized
//! `toArray` JSON object (see `graph_manifest::normalize`).

use serde_json::Value;

/// Mirrors `GraphManifest::withReplacedUnit`, returning the manifest with the unit replaced.
///
/// - `unit.id` must be a non-empty string: `KNOWLEDGE_MANIFEST_INVALID: A unit replacement requires
///   a string id.`
/// - A `unit.status` of `"skipped"` is refused: `KNOWLEDGE_MANIFEST_INVALID: Skipped placeholders
///   cannot replace a unit.`
/// - Existing units that are not objects, have no string `id`, or have status `"skipped"` are
///   dropped. The others keep their order. A unit with the same id is replaced in place, a new id
///   is appended. Every other manifest field is unchanged.
#[allow(unused_variables)]
pub fn with_replaced_unit(manifest: &Value, unit: &Value) -> Result<Value, String> {
    todo!("MME-9513: port GraphManifest::withReplacedUnit")
}

/// Mirrors `GraphManifest::allReady`: false when there are no units, otherwise true only when
/// every unit is an object whose `status` is the string `"ready"`.
#[allow(unused_variables)]
pub fn all_ready(manifest: &Value) -> bool {
    todo!("MME-9513: port GraphManifest::allReady")
}
