//! The graph manifest, ported from `GraphManifest::fromArray` and `toArray` in
//! `src/Knowledge/GraphManifest.php`. A manifest is passed around as its normalized `toArray`
//! JSON object.

use serde_json::Value;

/// Mirrors `GraphManifest::fromArray` followed by `toArray`. The `Err` text is the PHP exception
/// message. Checks run in this order:
///
/// 1. `schema_version` must be present (a null value counts as present): `KNOWLEDGE_MANIFEST_INVALID:
///    The graph manifest is missing schema_version.`
/// 2. It must be an integer or a string of ASCII digits (so `"01"` is accepted, `1.0`, `true`
///    and `"x"` are not): `KNOWLEDGE_MANIFEST_INVALID: schema_version must be an integer.`
/// 3. Its integer value must be 1: `KNOWLEDGE_MANIFEST_INCOMPATIBLE: Graph manifest schema <n> is
///    not supported (expected 1).`
/// 4. When present, `units` must be an array or object: `KNOWLEDGE_MANIFEST_INVALID: units must be
///    a list.` Its values (a JSON object is read as its values) must each be an array or object:
///    `KNOWLEDGE_MANIFEST_INVALID: Each unit must be an object.`
/// 5. When `packages` is set and not null it must be an array or object: `KNOWLEDGE_MANIFEST_INVALID:
///    packages must be an object.`
/// 6. `laravel_major`, when not null, must be an integer or a string of ASCII digits:
///    `KNOWLEDGE_MANIFEST_INVALID: laravel_major must be an integer when present.`
///
/// The result has keys `schema_version` (1), `project_path`, `lock_path`, `lock_hash`,
/// `laravel_exact`, `laravel_major` (an integer or null), `revision`, `packages` (`[]` when
/// absent), `units` (a list, in order) and `updated_at`. The string fields are kept only when the
/// input value is a string, otherwise null.
#[allow(unused_variables)]
pub fn normalize(payload: &Value) -> Result<Value, String> {
    todo!("MME-9513: port GraphManifest::fromArray and toArray")
}
