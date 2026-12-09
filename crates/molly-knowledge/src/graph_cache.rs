//! Where the graph cache lives, ported from `GraphCache::root` and `GraphCache::path` in
//! `src/Knowledge/GraphCache.php`. The environment is passed in so the functions stay pure.

/// Mirrors `GraphCache::root`.
///
/// - `explicit` (the constructor argument) is returned as is, with no trimming.
/// - Otherwise a non-empty `molly_home` (`MOLLY_HOME`) is used: backslashes become `/`, trailing
///   `/` are removed, and `/graph-cache` is appended.
/// - Otherwise `home` (`HOME`) is used unless it is unset, empty or `"0"` (PHP writes
///   `getenv('HOME') ?: sys_get_temp_dir()`, and PHP treats `"0"` as falsy), else `tmp_dir`
///   (`sys_get_temp_dir()`): backslashes become `/`, trailing `/` are removed, and
///   `/.molly/graph-cache` is appended. `MOLLY_HOME` is checked with `!== ''`, so `"0"` is used
///   there.
pub fn cache_root(
    explicit: Option<&str>,
    molly_home: Option<&str>,
    home: Option<&str>,
    tmp_dir: &str,
) -> String {
    if let Some(explicit_path) = explicit {
        return explicit_path.to_string();
    }

    if let Some(molly_home_value) = molly_home {
        if !molly_home_value.is_empty() {
            let molly_home_normalized = molly_home_value.replace('\\', "/");
            let molly_home_trimmed = molly_home_normalized.trim_end_matches('/');
            return format!("{}/graph-cache", molly_home_trimmed);
        }
    }

    let home_dir = match home {
        Some(home_value) if !home_value.is_empty() && home_value != "0" => home_value,
        _ => tmp_dir,
    };
    let home_normalized = home_dir.replace('\\', "/");
    let home_trimmed = home_normalized.trim_end_matches('/');
    format!("{}/.molly/graph-cache", home_trimmed)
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
