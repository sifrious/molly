//! What a candidate may write: the paths and modes in the patch, in what git reports, and
//! in the tree after it is applied.

use std::path::{Component, Path};
use std::process::Command;

use crate::{Request, Task, git, git_bytes};

/// Paths the diff touches, or the reasons it breaks the write scope.
pub(crate) fn scope_violations(diff: &[u8], task: &Task) -> Result<Vec<String>, Vec<String>> {
    let text = String::from_utf8_lossy(diff);
    let mut touched: Vec<String> = Vec::new();
    let mut blockers = Vec::new();

    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            for path in rest.split(' ') {
                let path = path
                    .strip_prefix("a/")
                    .or_else(|| path.strip_prefix("b/"))
                    .unwrap_or(path);

                if !touched.iter().any(|known| known == path) {
                    touched.push(path.to_owned());
                }
            }
        } else if let Some(mode) = refused_mode_line(line) {
            blockers.push(format!("mode_refused: {mode} ({line})"));
        } else if line.starts_with("GIT binary patch") || line.starts_with("Binary files") {
            blockers.push("binary_patch".to_owned());
        } else if let Some(path) = line
            .strip_prefix("rename to ")
            .or_else(|| line.strip_prefix("copy to "))
        {
            touched.push(path.to_owned());
        }
    }

    if touched.is_empty() {
        blockers.push("no_paths_in_diff".to_owned());
    }

    blockers.extend(path_blockers(&touched, task));
    blockers.dedup();

    if blockers.is_empty() {
        Ok(touched)
    } else {
        Err(blockers)
    }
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
/// because they run code or redirect the build before any test does.
#[must_use]
pub fn is_build_control(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let components: Vec<&str> = lower.split('/').collect();
    let name = components.last().copied().unwrap_or_default();

    components
        .iter()
        .any(|part| *part == ".cargo" || *part == ".git" || part.starts_with(".git"))
        || matches!(
            name,
            "build.rs"
                | "cargo.toml"
                | "cargo.lock"
                | "rust-toolchain"
                | "rust-toolchain.toml"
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
                | "go.mod"
        )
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

/// Paths `git apply --numstat -z` says the patch touches. Binary changes are refused.
pub(crate) fn numstat_paths(workspace: &Path, patch: &str) -> Result<Vec<String>, Vec<String>> {
    let output = git_bytes(workspace, &["apply", "--numstat", "-z", patch])
        .map_err(|error| vec![format!("numstat: {error}")])?;
    let mut paths = Vec::new();
    let mut blockers = Vec::new();
    let mut fields = output.split(|byte| *byte == 0).peekable();

    while let Some(record) = fields.next() {
        if record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record).into_owned();
        let mut parts = text.splitn(3, '\t');
        let added = parts.next().unwrap_or_default();
        let _deleted = parts.next();
        let path = parts.next().unwrap_or_default();

        if added == "-" {
            blockers.push("binary_patch".to_owned());
        }

        if path.is_empty() {
            // A rename or copy: the old and new paths follow as their own fields.
            for _ in 0..2 {
                if let Some(next) = fields.next() {
                    paths.push(String::from_utf8_lossy(next).into_owned());
                }
            }
        } else {
            paths.push(path.to_owned());
        }
    }

    if paths.is_empty() {
        blockers.push("no_paths_in_diff".to_owned());
    }

    if blockers.is_empty() {
        Ok(paths)
    } else {
        Err(blockers)
    }
}

/// The scope of the tree as it will run: every changed path and mode from git, and a walk
/// that refuses symlinks, other non-regular files and files git does not report (ignored
/// paths included).
pub(crate) fn tree_scope(
    request: &Request<'_>,
    workspace: &Path,
) -> Result<Vec<String>, Vec<String>> {
    let mut blockers = Vec::new();
    git(workspace, &["add", "-A", "--force"]).map_err(|error| vec![format!("git_add: {error}")])?;
    let raw = git_bytes(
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
    .map_err(|error| vec![format!("diff_raw: {error}")])?;

    let mut changed = Vec::new();
    let mut fields = raw.split(|byte| *byte == 0);
    while let Some(meta) = fields.next() {
        if meta.is_empty() {
            continue;
        }
        let meta = String::from_utf8_lossy(meta).into_owned();
        let Some(path) = fields.next() else { break };
        let path = String::from_utf8_lossy(path).into_owned();
        let new_mode = meta
            .trim_start_matches(':')
            .split(' ')
            .nth(1)
            .unwrap_or_default()
            .to_owned();

        match parse_mode(&new_mode) {
            Some(0o100_644 | 0o100_755 | 0) => {}
            Some(mode) => blockers.push(format!("mode_refused: {} {path}", describe_mode(mode))),
            None => blockers.push(format!("mode_refused: {new_mode} {path}")),
        }
        changed.push(path);
    }
    blockers.extend(path_blockers(&changed, request.task));

    let base_files: Vec<String> = git(
        request.repo,
        &["ls-tree", "-r", "--name-only", request.frozen_base],
    )
    .map_err(|error| vec![format!("ls_tree: {error}")])?
    .lines()
    .map(str::to_owned)
    .collect();
    walk(
        workspace,
        workspace,
        &base_files,
        request.task,
        &mut blockers,
    );

    blockers.dedup();
    if blockers.is_empty() {
        Ok(changed)
    } else {
        Err(blockers)
    }
}

fn walk(root: &Path, dir: &Path, base_files: &[String], task: &Task, blockers: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        blockers.push("tree_unreadable".to_owned());
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();

        if dir == root && relative == ".git" {
            continue;
        }

        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            blockers.push(format!("tree_unreadable: {relative}"));
            continue;
        };
        let kind = meta.file_type();

        if kind.is_symlink() {
            blockers.push(format!("symlink: {relative}"));
        } else if kind.is_dir() {
            walk(root, &path, base_files, task, blockers);
        } else if !kind.is_file() {
            blockers.push(format!("non_regular_file: {relative}"));
        } else if !base_files.contains(&relative) && !task.authorized_files.contains(&relative) {
            blockers.push(format!("unauthorized_path: {relative}"));
        }
    }
}

fn escapes(path: &str) -> bool {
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
pub(crate) fn protected_changes(
    request: &Request<'_>,
    workspace: &Path,
) -> Result<usize, Vec<String>> {
    let listing = git(
        request.repo,
        &["ls-tree", "-r", "--name-only", request.frozen_base],
    )
    .map_err(|error| vec![format!("ls_tree: {error}")])?;
    let mut blockers = Vec::new();
    let mut checked = 0;

    for path in listing.lines() {
        if !request
            .task
            .protected
            .iter()
            .any(|pattern| matches(pattern, path))
        {
            continue;
        }

        checked += 1;
        let base = Command::new("git")
            .arg("-C")
            .arg(request.repo)
            .args(["show", &format!("{}:{path}", request.frozen_base)])
            .output();
        let current = std::fs::symlink_metadata(workspace.join(path))
            .ok()
            .filter(|meta| meta.file_type().is_file())
            .and_then(|_| std::fs::read(workspace.join(path)).ok());

        match (base, current) {
            (Ok(base), Some(current)) if base.status.success() && base.stdout == current => {}
            _ => blockers.push(format!("protected_changed: {path}")),
        }
    }

    if blockers.is_empty() {
        Ok(checked)
    } else {
        Err(blockers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_are_octal_and_leading_zeros_do_not_hide_a_symlink() {
        assert_eq!(parse_mode("120000"), Some(0o120_000));
        assert_eq!(parse_mode("0120000"), Some(0o120_000));
        assert_eq!(parse_mode("00120000"), Some(0o120_000));
        assert_eq!(parse_mode("12000x"), None);
        assert!(refused_mode_line("new file mode 0120000").is_some());
        assert!(refused_mode_line("new file mode 00120000").is_some());
        assert!(refused_mode_line("new mode 160000").is_some());
        assert!(refused_mode_line("index 0000000..1234567 0120000").is_some());
        assert!(refused_mode_line("new file mode 100644").is_none());
        assert!(refused_mode_line("new file mode 0100755").is_none());
    }

    #[test]
    fn build_control_files_are_recognized_at_any_depth() {
        for path in [
            "build.rs",
            "crates/x/build.rs",
            "Cargo.toml",
            ".cargo/config.toml",
            ".cargo/config",
            "rust-toolchain.toml",
            ".gitattributes",
            ".git/hooks/pre-commit",
            "BUILD.RS",
        ] {
            assert!(is_build_control(path), "{path}");
        }
        assert!(!is_build_control("src/lib.rs"));
    }
}
