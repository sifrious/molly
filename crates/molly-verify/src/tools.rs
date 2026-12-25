//! Directories of programs that verification commands may run from outside the system paths:
//! `verifier.path_dirs` in Molly's settings file. On macOS the sandbox denies reading `/Users`,
//! the home directory and the temp directories, so a test runner that lives there (PHP under
//! Laravel Herd is in `~/Library/Application Support/Herd/bin`) cannot start. A directory named
//! here is granted read and execute in the sandbox and put first on the commands' `PATH`.
//!
//! The list comes only from the settings file of the person who runs Molly, read when the
//! verifier starts. The task, the workflow and the model cannot name one. The default is empty:
//! commands see what they saw before.

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Component, Path, PathBuf};

/// What the verifier is told about tool directories, and where the run keeps its state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolSettings {
    /// `verifier.path_dirs`, as written in the settings file.
    pub path_dirs: Vec<String>,
    /// Molly's state root, when the caller knows it. No tool directory may be in it.
    pub state_root: Option<PathBuf>,
    /// Other directories no tool directory may be in or hold: the repository a run started
    /// from, when the verifier is given a frozen copy of it (`--origin`).
    pub fenced: Vec<PathBuf>,
}

/// The tool directories that passed: `path` goes first on the commands' `PATH`, `reads` is what
/// the sandbox lets them read and execute. For a directory under the home folder `reads` names
/// only its programs, so the other files and folders there stay denied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tools {
    pub path: Vec<PathBuf>,
    pub reads: Vec<PathBuf>,
}

/// No tool directory: commands see only what they saw before.
pub static NO_TOOLS: ToolSettings = ToolSettings {
    path_dirs: Vec::new(),
    state_root: None,
    fenced: Vec::new(),
};

/// Why the settings name a tool directory that the verifier will not open.
fn refuse(entry: &str, why: &str) -> String {
    format!("path_dirs_refused: {entry}: {why}")
}

/// The tool directories, resolved, after every check. Each entry:
///
/// * is an absolute path without `.` or `..`, and an existing directory after its links;
/// * is owned by root or by `owner` (the user the verifier runs as), and neither it nor any
///   directory above it is writable by group or others, unless that directory is sticky
///   (`/tmp`), where nobody else can replace what is in it;
/// * is not `/`, and neither is in nor holds any of `fenced` (the workspace, the scratch
///   directory, the given repository, the temp directory, the state root and
///   [`ToolSettings::fenced`]);
/// * does not hold the home directory, is not a direct child of it (`~/tools`, `~/Library`,
///   `~/.ssh` would open every project, key or keychain in it), and is not under `~/.ssh`;
/// * under the home folder, holds at least one program, and only its programs are opened:
///   regular files with an execute bit directly in it, and links in it to such a file in the
///   same directory. No other file and no folder in it is opened, so `~/.config/gh` or a
///   notes folder named here opens nothing but programs. Laravel Herd's `bin` also holds
///   nginx's log and pid files and temp folders, which stay denied. Under `~/Library` the
///   folder must also be named `bin`.
///
/// # Errors
///
/// The first entry that fails, as `path_dirs_refused: <entry>: <why>`. No command runs then.
pub fn checked(
    settings: &ToolSettings,
    fenced: &[&Path],
    home: Option<&Path>,
    owner: u32,
) -> Result<Tools, String> {
    let fenced: Vec<PathBuf> = fenced
        .iter()
        .copied()
        .chain(settings.state_root.as_deref())
        .chain(settings.fenced.iter().map(PathBuf::as_path))
        .filter_map(|path| std::fs::canonicalize(path).ok())
        .collect();
    let home = home.and_then(|home| std::fs::canonicalize(home).ok());
    // Without the home folder the programs-only rule cannot tell which entries are under it,
    // so no entry is taken.
    if let (None, Some(entry)) = (&home, settings.path_dirs.first()) {
        return Err(refuse(
            entry,
            "the account's home folder cannot be read from the user database, so which folders are under it is unknown",
        ));
    }
    let mut tools = Tools::default();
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
        if real.parent().is_none() {
            return Err(refuse(entry, "the root directory"));
        }
        if metadata.uid() != 0 && metadata.uid() != owner {
            return Err(refuse(entry, "owned by another user"));
        }
        if metadata.permissions().mode() & 0o022 != 0 {
            return Err(refuse(entry, "writable by group or others"));
        }
        for up in real.ancestors().skip(1) {
            let mode = std::fs::metadata(up)
                .map_err(|error| refuse(entry, &error.to_string()))?
                .permissions()
                .mode();
            if mode & 0o022 != 0 && mode & 0o1000 == 0 {
                return Err(refuse(
                    entry,
                    &format!("{} above it is writable by group or others", up.display()),
                ));
            }
        }
        for fence in &fenced {
            if real.starts_with(fence) || fence.starts_with(&real) {
                return Err(refuse(
                    entry,
                    "is in or holds the workspace, the scratch directory, the repository, the state root or the temp directory",
                ));
            }
        }
        let mut reads = vec![real.clone()];
        if let Some(home) = &home {
            if home.starts_with(&real) {
                return Err(refuse(entry, "holds the home directory"));
            }
            if real.parent() == Some(home.as_path()) {
                return Err(refuse(entry, "a direct child of the home directory"));
            }
            if real.starts_with(home.join(".ssh")) {
                return Err(refuse(entry, "under ~/.ssh"));
            }
            if real.starts_with(home.join("Library"))
                && real.file_name().is_none_or(|name| name != "bin")
            {
                return Err(refuse(
                    entry,
                    "under ~/Library and not a directory named bin",
                ));
            }
            if real.starts_with(home) {
                reads = programs_in(&real).map_err(|why| refuse(entry, &why))?;
            }
        }
        if !tools.path.contains(&real) {
            tools.path.push(real);
        }
        for read in reads {
            if !tools.reads.contains(&read) {
                tools.reads.push(read);
            }
        }
    }
    Ok(tools)
}

/// The programs directly in a directory under the home folder, and the files its links point
/// to in the same directory.
fn programs_in(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let is_program = |metadata: &std::fs::Metadata| {
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    };
    let mut programs = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|error| error.to_string())?;
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        let Ok(own) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if own.file_type().is_symlink() {
            let Ok(target) = std::fs::canonicalize(&path) else {
                continue;
            };
            if target.parent() == Some(dir)
                && std::fs::metadata(&target).is_ok_and(|metadata| is_program(&metadata))
            {
                programs.push(path);
                programs.push(target);
            }
        } else if is_program(&own) {
            programs.push(path);
        }
    }
    programs.sort();
    programs.dedup();
    if programs.is_empty() {
        return Err("under the home folder and holds no program".to_owned());
    }
    Ok(programs)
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
