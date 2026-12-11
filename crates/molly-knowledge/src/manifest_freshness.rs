//! Manifest freshness, ported from `GraphManifest::freshness` in
//! `src/Knowledge/GraphManifest.php`. The manifest is its normalized `toArray` JSON object.

use serde_json::Value;

/// Mirrors `GraphManifest::freshness`. `packages` is the current composer versions by package
/// name (a JSON object, or an empty array); `unit_ids` limits the check to those unit ids.
///
/// Only units with a string `id`, status `"ready"` and (when `unit_ids` is given) an id in
/// `unit_ids` are checked, in order. For each, `recorded_revision` and `recorded_lock` are the
/// unit's `revision` and `lock_hash` when they are strings (the lock falls back to the manifest
/// `lock_hash`), and `package` is the unit's `package` when it is a string. Its reasons, in this
/// order: `revision_unrecorded` (no recorded revision) or `revision_changed` (different from
/// `revision`); `lock_changed` (recorded lock differs from `lock_hash`); `version_changed`
/// (package is set and not `"project"` and the current `packages[package]`, null when absent,
/// differs from the unit's `exact_version`, null when absent).
///
/// The result has keys `status` (`"missing"` when no unit was checked, `"fresh"` when there are no
/// reasons, else `"stale"`), `stale` (null for missing, else whether any reason exists),
/// `reasons` (all unit reasons, unique, sorted), `units` (one object per checked unit with `id`,
/// `stale`, `reasons`, `recorded` {`revision`, `lock_hash`, `exact_version`} and `current_version`:
/// null for no package or `"project"`, else the current version or null), `current` {`revision`,
/// `lock_hash`} and `fix` (null when fresh, else `"php artisan molly:graphs-bootstrap"`).
#[allow(unused_variables)]
pub fn freshness(
    manifest: &Value,
    revision: &str,
    lock_hash: Option<&str>,
    packages: &Value,
    unit_ids: Option<&[&str]>,
) -> Value {
    todo!("MME-9513: port GraphManifest::freshness")
}
