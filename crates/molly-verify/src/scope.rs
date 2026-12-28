//! What a candidate may write: the modes in the text of the patch, the paths that Git finds in
//! it, and the paths and modes in the tree after it is applied.

use std::path::{Component, Path};

use crate::git::GitError;
use crate::outcome::{Outcome, Stop};
use crate::protected::base_files;
use crate::{Request, Task, git, git_bytes};

/// The lines of a diff that ask for more than text in plain files: another mode, and binary
/// content. Which paths it touches is a question for Git, see [`numstat_paths`].
pub(crate) fn refused_lines(diff: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(diff);
    let mut blockers = Vec::new();

    for line in text.lines() {
        if let Some(mode) = refused_mode_line(line) {
            blockers.push(format!("mode_refused: {mode} ({line})"));
        } else if line.starts_with("GIT binary patch") || line.starts_with("Binary files") {
            blockers.push("binary_patch".to_owned());
        }
    }

    blockers.dedup();
    blockers
}

/// Why each path may not be written, if it may not.
pub(crate) fn path_blockers(paths: &[String], task: &Task) -> Vec<String> {
    let mut blockers = Vec::new();

    for path in paths {
        if escapes(path) {
            blockers.push(format!("path_escape: {path}"));
        } else if task.protected.iter().any(|pattern| matches(pattern, path)) {
            blockers.push(format!("protected_path: {path}"));
        } else if is_build_control(path) {
            blockers.push(format!("build_control_path: {path}"));
        } else if !task.authorized_files.iter().any(|allowed| allowed == path) {
            blockers.push(format!("unauthorized_path: {path}"));
        }
    }

    blockers.dedup();
    blockers
}

/// Files that change how code is built or checked out. Refused even when authorized,
/// because they run code or redirect the build before any test does. The files that direct
/// the test programs and the formatter of PHP are among them, and everything that Composer
/// installs, and the files that say which modules Go builds.
#[must_use]
pub fn is_build_control(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let components: Vec<&str> = lower.split('/').collect();
    let name = components.last().copied().unwrap_or_default();

    components
        .iter()
        .any(|part| *part == ".cargo" || *part == ".git" || part.starts_with(".git"))
        || components.ends_with(&["tests", "pest.php"])
        || matches!(components.as_slice(), ["vendor", _, ..])
        || matches!(
            name,
            "build.rs"
                | "cargo.toml"
                | "cargo.lock"
                | "rust-toolchain"
                | "rust-toolchain.toml"
                | "rustfmt.toml"
                | ".rustfmt.toml"
                | "clippy.toml"
                | ".clippy.toml"
                | "config.toml"
                | "config"
                | ".gitattributes"
                | ".gitmodules"
                | ".gitignore"
                | ".gitconfig"
                | ".envrc"
                | "makefile"
                | "justfile"
                | "build.zig"
                | "package.json"
                | "composer.json"
                | "composer.lock"
                | "phpunit.xml"
                | "phpunit.xml.dist"
                | "phpunit.dist.xml"
                | "pint.json"
                | "go.mod"
                | "go.sum"
                | "go.work"
                | "go.work.sum"
        )
        || is_vendored_go(&components)
}

/// Whether a file is one that Go builds from the `vendor/` of a module, which can be in any
/// directory of the repository. The path is in lower case.
fn is_vendored_go(components: &[&str]) -> bool {
    let Some((name, directories)) = components.split_last() else {
        return false;
    };
    directories.contains(&"vendor")
        && (*name == "modules.txt"
            || [".go", ".s", ".syso", ".c", ".h"]
                .iter()
                .any(|ending| name.ends_with(ending)))
}

/// The mode a mode line names when it is not a plain file mode. Git reads modes as
/// octal, so `0120000` and `00120000` are symlinks too.
fn refused_mode_line(line: &str) -> Option<String> {
    let value = [
        "new file mode ",
        "deleted file mode ",
        "new mode ",
        "old mode ",
    ]
    .iter()
    .find_map(|prefix| line.strip_prefix(prefix))
    .or_else(|| {
        line.strip_prefix("index ")
            .and_then(|rest| rest.split(' ').nth(1))
    })?;

    match parse_mode(value.trim()) {
        Some(0o100_644 | 0o100_755 | 0o644 | 0o755) => None,
        Some(mode) => Some(describe_mode(mode)),
        None => Some(format!("unreadable mode {value}")),
    }
}

fn describe_mode(mode: u32) -> String {
    match mode & 0o170_000 {
        0o120_000 => format!("symlink {mode:o}"),
        0o160_000 => format!("gitlink {mode:o}"),
        0o040_000 => format!("directory {mode:o}"),
        _ => format!("{mode:o}"),
    }
}

/// Parse an octal git mode, accepting leading zeros. `None` when it is not octal.
#[must_use]
pub fn parse_mode(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|byte| (b'0'..=b'7').contains(&byte)) {
        return None;
    }

    u32::from_str_radix(value, 8).ok()
}

/// Why a patch gets no further when `git apply` ends with this error.
pub(crate) fn does_not_apply(error: GitError) -> Stop {
    match error {
        GitError::Refused(text) => Stop::fail(vec![format!("does_not_apply: {text}")]),
        GitError::NoAnswer(text) => Stop::not_run("git_apply", text),
    }
}

/// The answer of a check. What the candidate must not do comes first, and then what nobody could
/// find out.
fn conclude<T>(value: T, refused: Vec<String>, unknown: Vec<String>) -> Result<T, Stop> {
    if !refused.is_empty() {
        Err(Stop::fail(refused))
    } else if !unknown.is_empty() {
        Err(Stop {
            outcome: Outcome::NotRun,
            blockers: unknown,
        })
    } else {
        Ok(value)
    }
}

/// Paths `git apply --numstat -z` says the patch touches. Of a move it names the new one alone.
/// Binary changes are refused.
pub(crate) fn numstat_paths(workspace: &Path, patch: &str) -> Result<Vec<String>, Stop> {
    let output =
        git_bytes(workspace, &["apply", "--numstat", "-z", patch]).map_err(does_not_apply)?;
    let mut paths = Vec::new();
    let mut refused = Vec::new();

    for record in String::from_utf8_lossy(&output).split_terminator('\0') {
        let mut parts = record.splitn(3, '\t');
        let added = parts.next().unwrap_or_default();
        let _deleted = parts.next();
        let path = parts.next().unwrap_or_default();

        if added == "-" {
            refused.push("binary_patch".to_owned());
        }

        paths.push(path.to_owned());
    }

    if paths.is_empty() {
        refused.push("no_paths_in_diff".to_owned());
    }

    conclude(paths, refused, Vec::new())
}

/// The scope of the tree as it will run: every changed path and mode from git, and a walk
/// that refuses symlinks, other non-regular files and files git does not report (ignored
/// paths included).
pub(crate) fn tree_scope(request: &Request<'_>, workspace: &Path) -> Result<Vec<String>, Stop> {
    git(workspace, &["add", "-A", "--force"]).map_err(|error| Stop::not_run("git_add", error))?;
    let raw = git(
        workspace,
        &[
            "diff",
            "--cached",
            "--raw",
            "--no-renames",
            "-z",
            request.frozen_base,
        ],
    )
    .map_err(|error| Stop::not_run("diff_raw", error))?;

    let base_files = base_files(request.repo, request.frozen_base)
        .map_err(|error| Stop::not_run("ls_tree", error))?;

    let mut entries = Vec::new();
    walk(workspace, workspace, &mut entries);

    judge_tree(request.task, &raw, &base_files, &entries)
}

/// What there is in the workspace under a path.
enum Entry {
    File,
    Link,
    Other,
    Unreadable,
}

/// The changed paths, when the tree has nothing in it that the candidate must not make. `raw` is
/// what `git diff --raw -z` says: two fields for each path, the modes and the name.
fn judge_tree(
    task: &Task,
    raw: &str,
    base_files: &[String],
    entries: &[(String, Entry)],
) -> Result<Vec<String>, Stop> {
    let mut changed = Vec::new();
    let mut refused = Vec::new();
    let mut unknown = Vec::new();

    let mut fields = raw.split_terminator('\0');
    while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
        let new_mode = meta.split(' ').nth(1).unwrap_or_default();
        match parse_mode(new_mode) {
            Some(0o100_644 | 0o100_755 | 0) => {}
            Some(mode) => refused.push(format!("mode_refused: {} {path}", describe_mode(mode))),
            None => refused.push(format!("mode_refused: {new_mode} {path}")),
        }
        changed.push(path.to_owned());
    }
    refused.extend(path_blockers(&changed, task));

    for (path, entry) in entries {
        let in_base = base_files.contains(path);
        match entry {
            Entry::File if in_base || task.authorized_files.contains(path) => {}
            Entry::File => refused.push(format!("unauthorized_path: {path}")),
            Entry::Link if in_base && !changed.contains(path) => {
                unknown.push(format!("symlink_in_base: {path}"));
            }
            Entry::Link => refused.push(format!("symlink: {path}")),
            Entry::Other => refused.push(format!("non_regular_file: {path}")),
            Entry::Unreadable => unknown.push(format!("tree_unreadable: {path}")),
        }
    }
    refused.dedup();
    conclude(changed, refused, unknown)
}

/// Every entry below `dir` that is no directory, with its path from `root`, and without the
/// `.git` of the workspace.
fn walk(root: &Path, dir: &Path, entries: &mut Vec<(String, Entry)>) {
    let name = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };

    let Ok(listing) = std::fs::read_dir(dir) else {
        entries.push((name(dir), Entry::Unreadable));
        return;
    };

    for entry in listing.flatten() {
        let path = entry.path();
        let relative = name(&path);

        if path == root.join(".git") {
            continue;
        }

        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            entries.push((relative, Entry::Unreadable));
            continue;
        };
        let kind = meta.file_type();

        if kind.is_symlink() {
            entries.push((relative, Entry::Link));
        } else if kind.is_dir() {
            walk(root, &path, entries);
        } else if kind.is_file() {
            entries.push((relative, Entry::File));
        } else {
            entries.push((relative, Entry::Other));
        }
    }
}

/// Whether a path leaves the repository: an absolute one, and one with `..` or a `.` at its start.
#[must_use]
pub fn escapes(path: &str) -> bool {
    let path = Path::new(path);

    path.is_absolute()
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
}

/// `dir/**` matches anything under `dir/`; anything else matches exactly.
pub(crate) fn matches(pattern: &str, path: &str) -> bool {
    match pattern.strip_suffix("/**") {
        Some(dir) => path.starts_with(&format!("{dir}/")),
        None => pattern == path,
    }
}

/// Every protected file at the base must be byte-identical after the diff is applied.
pub(crate) fn protected_changes(request: &Request<'_>, workspace: &Path) -> Result<usize, Stop> {
    let files = crate::protected::protected_files(request)
        .map_err(|error| Stop::not_run("ls_tree", error))?;
    let mut refused = Vec::new();
    let mut unknown = Vec::new();

    for path in &files {
        match git_bytes(
            request.repo,
            &["show", &format!("{}:{path}", request.frozen_base)],
        ) {
            Ok(base) => {
                let current = std::fs::symlink_metadata(workspace.join(path))
                    .ok()
                    .filter(|meta| meta.file_type().is_file())
                    .and_then(|_| std::fs::read(workspace.join(path)).ok());
                if current != Some(base) {
                    refused.push(format!("protected_changed: {path}"));
                }
            }
            Err(error) => unknown.push(format!("show: {error}")),
        }
    }

    conclude(files.len(), refused, unknown)
}

#[cfg(test)]
mod tests;
