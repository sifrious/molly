//! Where the graph cache lives, ported from `GraphCache::root` and `GraphCache::path` in
//! `src/Knowledge/GraphCache.php`. The environment is passed in so the functions stay pure.

/// Mirrors `GraphCache::root`, whose home folder comes from `MollyHome::path`.
///
/// - `explicit` (the constructor argument) is returned as is, with no trimming.
/// - Otherwise a non-empty `molly_home` (`MOLLY_HOME`) is used: backslashes become `/`, trailing
///   `/` are removed, and `/graph-cache` is appended.
/// - Otherwise `home` (`HOME`) is used unless it is unset, empty or `"0"`, then `userprofile`
///   (`USERPROFILE`) under the same test, then `tmp_dir` (`sys_get_temp_dir()`). PHP writes
///   `getenv('HOME') ?: getenv('USERPROFILE') ?: sys_get_temp_dir()`. Backslashes become `/`,
///   trailing `/` are removed, and `/.molly/graph-cache` is appended. `MOLLY_HOME` is checked with
///   `!== ''`, so `"0"` is used there.
pub fn cache_root<'a>(
    explicit: Option<&'a str>,
    molly_home: Option<&'a str>,
    home: Option<&'a str>,
    userprofile: Option<&'a str>,
    tmp_dir: &'a str,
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

    let truthy = |value: Option<&'a str>| value.filter(|text| !text.is_empty() && *text != "0");
    let home_dir = truthy(home)
        .or_else(|| truthy(userprofile))
        .unwrap_or(tmp_dir);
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
