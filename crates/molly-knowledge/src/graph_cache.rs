//! Where the graph cache lives, ported from `GraphCache::root` and `GraphCache::path` in
//! `src/Knowledge/GraphCache.php`. The environment is passed in so the functions stay pure.

use molly_settings::{HomeEnv, settings_home};

/// Mirrors `GraphCache::root`: `explicit` (the constructor argument) as given, else `graph-cache`
/// in the Molly home that `settings_home` finds.
pub fn cache_root(explicit: Option<&str>, env: &HomeEnv<'_>) -> String {
    match explicit {
        Some(root) => root.to_string(),
        None => format!("{}/graph-cache", settings_home(env)),
    }
}

/// Mirrors `GraphCache::path`: `<root>/<namespace>/<package with every "/" replaced by "__">/<exact_version>/snapshot.json`.
/// `root` is used as given (no trimming).
pub fn cache_path(root: &str, namespace: &str, package: &str, exact_version: &str) -> String {
    let safe_package = package.replace('/', "__");
    format!(
        "{}/{}/{}/{}/snapshot.json",
        root, namespace, safe_package, exact_version
    )
}
