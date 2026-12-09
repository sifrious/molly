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
pub fn settings_home(env: &HomeEnv<'_>) -> String {
    // If molly_home is set and non‑empty, use it directly.
    if let Some(v) = env.molly_home {
        if !v.is_empty() {
            return normalize(v);
        }
    }

    // PHP ?: semantics: value is falsy if unset, empty string, or exactly "0".
    let chosen = if let Some(v) = env.home {
        if v != "" && v != "0" {
            v
        } else if let Some(v2) = env.userprofile {
            if v2 != "" && v2 != "0" {
                v2
            } else {
                env.temp_dir
            }
        } else {
            env.temp_dir
        }
    } else if let Some(v) = env.userprofile {
        if v != "" && v != "0" {
            v
        } else {
            env.temp_dir
        }
    } else {
        env.temp_dir
    };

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
