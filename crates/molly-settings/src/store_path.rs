//! Port of `SettingsStore::home()` and `path()` in `src/Settings/SettingsStore.php`.

/// The environment `SettingsStore` reads. `None` means the variable is unset (PHP `getenv` false).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HomeEnv<'a> {
    pub molly_home: Option<&'a str>,
    pub home: Option<&'a str>,
    pub userprofile: Option<&'a str>,
    /// What PHP's `sys_get_temp_dir()` returns.
    pub temp_dir: &'a str,
}

/// Normalise a path: replace backslashes with slashes and trim trailing slashes.
fn normalize(s: &str) -> String {
    let replaced = s.replace("\\", "/");
    replaced.trim_end_matches('/').to_string()
}

/// The Molly home directory, as `SettingsStore::home()` computes it.
pub fn settings_home<'a>(env: &HomeEnv<'a>) -> String {
    // If molly_home is set and non-empty, use it directly.
    if let Some(v) = env.molly_home {
        if !v.is_empty() {
            return normalize(v);
        }
    }

    // PHP ?: semantics: a value is falsy if it is unset, empty or exactly "0".
    let truthy = |value: Option<&'a str>| value.filter(|v| !v.is_empty() && *v != "0");
    let chosen = truthy(env.home)
        .or_else(|| truthy(env.userprofile))
        .unwrap_or(env.temp_dir);

    let mut res = normalize(chosen);
    res.push_str("/.molly");
    res
}

/// `settings_home(env)` followed by `/settings.json`, as `SettingsStore::path()`.
pub fn settings_path(env: &HomeEnv<'_>) -> String {
    let mut home = settings_home(env);
    home.push_str("/settings.json");
    home
}
