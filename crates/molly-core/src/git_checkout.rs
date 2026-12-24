//! The Git checks `molly:demo` runs before it writes anything, ported from
//! `src/Workspace/GitBinary.php` and `ObserveCheckout::requireCommit` in
//! `src/Workspace/ObserveCheckout.php`. Git is only read here: nothing creates a repository.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

use molly_settings::CodedError;

/// `GitBinary::require()`: an executable `git` in a directory on `PATH`.
pub fn require_git() -> Result<(), CodedError> {
    let path = std::env::var("PATH").unwrap_or_default();
    let found = path.split(':').filter(|dir| !dir.is_empty()).any(|dir| {
        std::fs::metadata(Path::new(dir).join("git"))
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    });
    if found {
        return Ok(());
    }

    Err(CodedError::new(format!(
        "GIT_MISSING: Molly needs the git executable, and no git was found on PATH ({}). Install Git or add it to PATH, then run the command again.",
        if path.is_empty() { "empty" } else { &path }
    )))
}

/// `ObserveCheckout::run`: git in `cwd`, with the exit code and trimmed stdout. A git that
/// cannot start counts as a failed command.
fn git(cwd: &str, args: &[&str]) -> (i32, String) {
    match Command::new("git").args(args).current_dir(cwd).output() {
        Ok(output) => (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        ),
        Err(_) => (-1, String::new()),
    }
}

/// PHP's `escapeshellarg`.
fn escape_shell_arg(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// `ObserveCheckout::requireCheckout($path)`: the top level of the work tree that tracks `path`.
fn require_checkout(path: &str) -> Result<String, CodedError> {
    let not_git = || {
        CodedError::new(format!(
            "WORKSPACE_NOT_GIT: {path} is not a Git repository. Run git init and commit your work, then try again."
        ))
    };
    let (code, inside) = git(path, &["rev-parse", "--is-inside-work-tree"]);
    if code != 0 || inside != "true" {
        return Err(not_git());
    }
    let (code, root) = git(path, &["rev-parse", "--show-toplevel"]);
    if code != 0 || root.is_empty() {
        return Err(not_git());
    }
    // An ignored directory, such as vendor/, is not in the repository's commits.
    if git(path, &["check-ignore", "--quiet", "."]).0 == 0 {
        return Err(CodedError::new(format!(
            "WORKSPACE_NOT_GIT: {path} is ignored by the Git repository at {root}, so its files are not in any commit. Stop ignoring it and commit it, then try again."
        )));
    }

    Ok(root)
}

/// `ObserveCheckout::requireCommit($path)`: refuse a path that is not a Git checkout, has no
/// commit yet, or whose files are not in the HEAD commit. Returns the HEAD commit.
pub fn require_commit(path: &str) -> Result<String, CodedError> {
    let root = require_checkout(path)?;
    let head = git(path, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .1
        .to_ascii_lowercase();
    let is_sha = head.len() == 40
        && head
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !is_sha {
        return Err(CodedError::new(format!(
            "WORKSPACE_REVISION_MISSING: {path} has no commit yet. Commit your work, then try again."
        )));
    }
    let (code, files) = git(path, &["ls-tree", "--name-only", "HEAD", "--", "."]);
    if code != 0 || files.is_empty() {
        let (code, prefix) = git(path, &["rev-parse", "--show-prefix"]);
        let prefix = prefix.trim_end_matches('/');
        let prefix = if code == 0 && !prefix.is_empty() {
            prefix
        } else {
            "."
        };
        let message = if prefix == "." {
            "Start".to_owned()
        } else {
            format!("Add {prefix}")
        };
        let root_arg = escape_shell_arg(&root);

        return Err(CodedError::new(format!(
            "WORKSPACE_REVISION_MISSING: {path} has no files in the HEAD commit of the Git repository at {root}. Run git -C {root_arg} add {} && git -C {root_arg} commit -m {}. Then try again.",
            escape_shell_arg(prefix),
            escape_shell_arg(&message)
        )));
    }

    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_like_escapeshellarg() {
        assert_eq!(escape_shell_arg("a b"), "'a b'");
        assert_eq!(escape_shell_arg("it's"), "'it'\\''s'");
    }
}
