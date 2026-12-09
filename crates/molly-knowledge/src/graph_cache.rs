//! Where the graph cache lives, ported from `GraphCache::root` and `GraphCache::path` in
//! `src/Knowledge/GraphCache.php`. The environment is passed in so the functions stay pure.

/// Mirrors `GraphCache::root`.
///
/// - `explicit` (the constructor argument) is returned as is, with no trimming.
/// - Otherwise a non-empty `molly_home` (`MOLLY_HOME`) is used: backslashes become `/`, trailing
///   `/` are removed, and `/graph-cache` is appended.
/// - Otherwise `home` (`HOME`) is used when it is set and not empty, else `tmp_dir`
///   (`sys_get_temp_dir()`): backslashes become `/`, trailing `/` are removed, and
///   `/.molly/graph-cache` is appended.
#[allow(unused_variables)]
pub fn cache_root(
    explicit: Option<&str>,
    molly_home: Option<&str>,
    home: Option<&str>,
    tmp_dir: &str,
) -> String {
    todo!("MME-9513: port GraphCache::root")
}

/// Mirrors `GraphCache::path`: `<root>/<namespace>/<package with every "/" replaced by "__">/<exact_version>/snapshot.json`.
/// `root` is used as given (no trimming).
#[allow(unused_variables)]
pub fn cache_path(root: &str, namespace: &str, package: &str, exact_version: &str) -> String {
    todo!("MME-9513: port GraphCache::path")
}
