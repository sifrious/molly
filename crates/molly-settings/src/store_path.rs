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

/// The Molly home directory, as `SettingsStore::home()` computes it.
pub fn settings_home(_env: &HomeEnv<'_>) -> String {
    todo!("MME-9514 loop task settings-store-path")
}

/// `settings_home(env)` followed by `/settings.json`, as `SettingsStore::path()`.
pub fn settings_path(_env: &HomeEnv<'_>) -> String {
    todo!("MME-9514 loop task settings-store-path")
}
