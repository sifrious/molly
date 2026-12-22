//! Directories of programs that verification commands may run from outside the system paths:
//! `verifier.path_dirs` in Molly's settings file. On macOS the sandbox denies reading `/Users`,
//! the home directory and the temp directories, so a test runner that lives there (PHP under
//! Laravel Herd is in `~/Library/Application Support/Herd/bin`) cannot start. A directory named
//! here is granted read and execute in the sandbox and put first on the commands' `PATH`.
//!
//! The list comes only from the settings file of the person who runs Molly, read when the
//! verifier starts. The task, the workflow and the model cannot name one. The default is empty:
//! commands see what they saw before.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Component, Path, PathBuf};

/// What the verifier is told about tool directories, and where the run keeps its state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolSettings {
    /// `verifier.path_dirs`, as written in the settings file.
    pub path_dirs: Vec<String>,
    /// Molly's state root, when the caller knows it. No tool directory may be in it.
    pub state_root: Option<PathBuf>,
}

/// No tool directory: commands see only what they saw before.
pub static NO_TOOLS: ToolSettings = ToolSettings {
    path_dirs: Vec::new(),
    state_root: None,
};

/// Why the settings name a tool directory that the verifier will not open.
fn refuse(entry: &str, why: &str) -> String {
    format!("path_dirs_refused: {entry}: {why}")
}

/// The tool directories, resolved, after every check: each entry is an absolute path without
/// `..`, is a directory that exists, is not writable by group or others, neither is in nor holds
/// any of `fenced` (the workspace, the scratch directory, the given repository, the state root
/// and the temp directory), and does not hold any of `held` (the home directory). An entry may be
/// inside the home directory, as long as it does not hold it.
///
/// # Errors
///
/// The first entry that fails, as `path_dirs_refused: <entry>: <why>`. No command runs then.
pub fn checked(
    settings: &ToolSettings,
    fenced: &[&Path],
    held: &[&Path],
) -> Result<Vec<PathBuf>, String> {
    let real_of = |paths: &mut dyn Iterator<Item = &Path>| -> Vec<PathBuf> {
        paths
            .filter_map(|path| std::fs::canonicalize(path).ok())
            .collect()
    };
    let fenced = real_of(&mut fenced.iter().copied().chain(settings.state_root.as_deref()));
    let held = real_of(&mut held.iter().copied());
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in &settings.path_dirs {
        let path = Path::new(entry);
        if !path.is_absolute() {
            return Err(refuse(entry, "not an absolute path"));
        }
        if path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        {
            return Err(refuse(entry, "has . or .. in it"));
        }
        let real =
            std::fs::canonicalize(path).map_err(|error| refuse(entry, &error.to_string()))?;
        let metadata =
            std::fs::metadata(&real).map_err(|error| refuse(entry, &error.to_string()))?;
        if !metadata.is_dir() {
            return Err(refuse(entry, "not a directory"));
        }
        if metadata.permissions().mode() & 0o022 != 0 {
            return Err(refuse(entry, "writable by group or others"));
        }
        if real.parent().is_none() {
            return Err(refuse(entry, "the root directory"));
        }
        for fence in &fenced {
            if real.starts_with(fence) || fence.starts_with(&real) {
                return Err(refuse(
                    entry,
                    "is in or holds the workspace, the scratch directory, the repository, the state root or the temp directory",
                ));
            }
        }
        for fence in &held {
            if fence.starts_with(&real) {
                return Err(refuse(entry, "holds the home directory"));
            }
        }
        if !dirs.contains(&real) {
            dirs.push(real);
        }
    }
    Ok(dirs)
}

/// `verifier.path_dirs` of a settings file's text: a list of strings, or nothing when the file
/// has no such key. Read only.
///
/// # Errors
///
/// Text that is not JSON, or a `verifier.path_dirs` that is not a list of strings. A settings
/// file that says something the verifier cannot read stops it, rather than running without the
/// person's tools.
pub fn path_dirs_of_settings(text: &str) -> Result<Vec<String>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("settings.json: {error}"))?;
    match &value["verifier"]["path_dirs"] {
        serde_json::Value::Null => Ok(Vec::new()),
        serde_json::Value::Array(entries) => entries
            .iter()
            .map(|entry| {
                entry.as_str().map(str::to_owned).ok_or_else(|| {
                    "settings.json: verifier.path_dirs must be a list of strings".to_owned()
                })
            })
            .collect(),
        _ => Err("settings.json: verifier.path_dirs must be a list of strings".to_owned()),
    }
}

/// The directories of these programs as the calling process finds them: `MOLLY_TEST_PATH_DIRS`
/// (directories split by `:`) when it is set, else each program resolved on the process's own
/// `PATH`, links followed to the real file. A program found nowhere is left out; the caller
/// names it as a skip. For tests: the suite runs on Macs where `php` is not in `/usr/bin`.
#[must_use]
pub fn found_dirs(programs: &[&str]) -> (Vec<PathBuf>, Vec<String>) {
    let search: Vec<PathBuf> = match std::env::var_os("MOLLY_TEST_PATH_DIRS") {
        Some(dirs) => std::env::split_paths(&dirs).collect(),
        None => std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default(),
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut missing = Vec::new();
    for program in programs {
        let found = search
            .iter()
            .map(|dir| dir.join(program))
            .find(|path| path.is_file())
            .and_then(|path| std::fs::canonicalize(path).ok());
        match found.as_deref().and_then(Path::parent) {
            Some(dir) => {
                if !dirs.iter().any(|known| known == dir) {
                    dirs.push(dir.to_path_buf());
                }
            }
            None => missing.push((*program).to_owned()),
        }
    }
    (dirs, missing)
}

#[cfg(test)]
mod tests;
