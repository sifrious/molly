//! Graph cache entries, ported from `GraphCache::get` and `GraphCache::put` in
//! `src/Knowledge/GraphCache.php`. The functions are pure: the caller reads and writes the file
//! at `graph_cache::cache_path(...)`, and passes its contents in.

use serde_json::Value;

/// The cache schema version, `GraphCache::SCHEMA_VERSION`.
pub const SCHEMA_VERSION: u64 = 2;

/// Mirrors `GraphCache::get` on the contents of the cache file (`None` when the file does not
/// exist or cannot be read). It returns `None` (a cache miss) when:
///
/// - `contents` is `None`;
/// - the contents are not valid JSON, or decode to something that is not an object (or a JSON
///   array, which PHP reads as an array);
/// - `schema_version` is not the integer 2 (the string `"2"` and `2.0` do not match, PHP uses
///   `!==`);
/// - `namespace`, `package` or `exact_version` differs from the arguments (strict comparison);
/// - the snapshot inside is malformed (see `entry_is_valid`).
///
/// Otherwise it returns the decoded payload unchanged, keys in file order.
#[allow(unused_variables)]
pub fn read_entry(
    contents: Option<&str>,
    namespace: &str,
    package: &str,
    exact_version: &str,
) -> Option<Value> {
    todo!("MME-9513: port GraphCache::get")
}

/// Mirrors the validation in `GraphCache::hydrateSnapshot`, used by `get` and `put`.
///
/// The snapshot version is `graph_version_key` when present, else `exact_version`; it must be a
/// non-empty string. The snapshot is checked as `GraphSnapshot::fromArray` does, with this
/// namespace and that version, except that `sources`, `nodes` and `edges` that are missing or not
/// arrays become empty lists, rows that are not arrays become empty rows, and a node or edge row
/// that has `sourceIds` but no `source_ids` uses `sourceIds` as its `source_ids`.
#[allow(unused_variables)]
pub fn entry_is_valid(namespace: &str, payload: &Value) -> bool {
    todo!("MME-9513: port GraphCache::hydrateSnapshot")
}

/// Mirrors the part of `GraphCache::put` that builds the file contents, before writing.
///
/// `Ok` is the exact text written to the file: the JSON object with keys in this order
/// `schema_version` (2), `namespace`, `package`, `exact_version`, `graph_version_key`
/// (`snapshot.graph_version_key` when present, else `exact_version`), `built_at` (the given
/// timestamp), `sources`, `nodes`, `edges` (from `snapshot`, missing ones are an error in PHP, so
/// they are required here), pretty printed with 4-space indentation, `/` not escaped, non-ASCII
/// escaped as `\uXXXX`, and a trailing newline. Extra keys of `snapshot` are dropped.
///
/// `Err("KNOWLEDGE_SNAPSHOT_INVALID: Cache put rejected a malformed graph snapshot.")` when the
/// candidate is malformed (see `entry_is_valid`).
#[allow(unused_variables)]
pub fn build_entry(
    namespace: &str,
    package: &str,
    exact_version: &str,
    snapshot: &Value,
    built_at: &str,
) -> Result<String, String> {
    todo!("MME-9513: port GraphCache::put (file contents)")
}
