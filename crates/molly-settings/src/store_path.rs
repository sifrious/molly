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

/// The Molly home that a variable names: `MOLLY_HOME`, else `.molly` in `HOME` or `USERPROFILE`.
/// `None` when no variable names one, which is when [`settings_home`] uses the temp directory.
pub fn named_home<'a>(env: &HomeEnv<'a>) -> Option<String> {
    // If molly_home is set and non-empty, use it directly.
    if let Some(v) = env.molly_home {
        if !v.is_empty() {
            return Some(normalize(v));
        }
    }

    // PHP ?: semantics: a value is falsy if it is unset, empty or exactly "0".
    let truthy = |value: Option<&'a str>| value.filter(|v| !v.is_empty() && *v != "0");
    let chosen = truthy(env.home).or_else(|| truthy(env.userprofile))?;

    let mut res = normalize(chosen);
    res.push_str("/.molly");
    Some(res)
}

/// The Molly home directory, as `SettingsStore::home()` computes it.
pub fn settings_home(env: &HomeEnv<'_>) -> String {
    named_home(env).unwrap_or_else(|| {
        let mut res = normalize(env.temp_dir);
        res.push_str("/.molly");
        res
    })
}

/// `settings_home(env)` followed by `/settings.json`, as `SettingsStore::path()`.
pub fn settings_path(env: &HomeEnv<'_>) -> String {
    let mut home = settings_home(env);
    home.push_str("/settings.json");
    home
}

/// `MollyHome::path()`: the home directory from this process's environment.
#[must_use]
pub fn process_home() -> String {
    of_process(settings_home)
}

/// [`named_home`] from this process's environment.
#[must_use]
pub fn process_named_home() -> Option<String> {
    of_process(named_home)
}

/// What `resolve` gives for the variables of this process.
fn of_process<T>(resolve: impl FnOnce(&HomeEnv<'_>) -> T) -> T {
    let molly_home = std::env::var("MOLLY_HOME").ok();
    let home = std::env::var("HOME").ok();
    let userprofile = std::env::var("USERPROFILE").ok();
    let temp_dir = std::env::temp_dir().to_string_lossy().into_owned();

    resolve(&HomeEnv {
        molly_home: molly_home.as_deref(),
        home: home.as_deref(),
        userprofile: userprofile.as_deref(),
        temp_dir: &temp_dir,
    })
}
