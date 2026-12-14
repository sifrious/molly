//! How the verifier and the loop start Git.

use std::fmt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// What keeps git from reading a file outside the repository: the settings of the person and of
/// the computer, and their lists of ignored files and attributes. The last one keeps it from
/// reading another object than the one that a name stands for.
const OWN_SETTINGS_ONLY: [(&str, &str); 5] = [
    // A Git before 2.32 does not know GIT_CONFIG_GLOBAL, but every Git looks for its file here.
    ("HOME", "/dev/null"),
    // Apple's git has a settings file of its own, and reads it whatever GIT_CONFIG_SYSTEM names.
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("XDG_CONFIG_HOME", "/dev/null"),
    // `git replace` can put another commit, tree or file in the place of one of the base.
    ("GIT_NO_REPLACE_OBJECTS", "1"),
];

/// Whether git gets this variable. The ones that begin with `GIT_` can lead a command away from
/// its own directory, to another repository, index, hook or author, and git gets new ones. So
/// none of them passes, except the dates of a commit, which name nothing.
fn git_may_see(variable: &str) -> bool {
    !variable.starts_with("GIT_") || variable.ends_with("_DATE")
}

/// How long one command of Git may take. A checkout of 60,000 files takes 15 seconds, so this
/// only ends a command that would never end.
const LIMIT: Duration = Duration::from_secs(300);

/// Why Git gave no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    /// Git ended with an error, and this is what it wrote.
    Refused(String),
    /// Git did not start, or it was stopped before it could end.
    NoAnswer(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::Refused(text) | GitError::NoAnswer(text) => f.write_str(text),
        }
    }
}

impl From<GitError> for String {
    fn from(error: GitError) -> String {
        error.to_string()
    }
}

/// Run git in `dir` as [`git_bytes`] does, and return stdout as text, or the error.
///
/// # Errors
///
/// Returns [`GitError::Refused`] with git's stderr when git exits non-zero, and
/// [`GitError::NoAnswer`] when git cannot start or is stopped for taking too long.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, GitError> {
    git_bytes(dir, args).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Run git in `dir`, with the settings of the repository alone and without hooks, whatever the
/// environment names, and return raw stdout, or the error.
///
/// # Errors
///
/// Returns [`GitError::Refused`] with git's stderr when git exits non-zero, and
/// [`GitError::NoAnswer`] when git cannot start or is stopped for taking too long.
pub fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if !git_may_see(&name.to_string_lossy()) {
            command.env_remove(&name);
        }
    }
    command
        .envs(OWN_SETTINGS_ONLY)
        // A hook of the repository itself is in no settings file. It would run outside the sandbox.
        .args(["-c", "core.hooksPath=/dev/null"])
        // A name is what it is on the disk. On a Mac, Git makes one character of a letter that is
        // two there, and everywhere it writes letters such as `ü` as numbers.
        .args(["-c", "core.precomposeunicode=false"])
        .args(["-c", "core.quotepath=off"])
        .arg("-C")
        .arg(dir)
        .args(args);
    output_within(command, LIMIT)
}

/// Give the stdout of a command that ends with exit code 0 before `limit` is over.
fn output_within(mut command: Command, limit: Duration) -> Result<Vec<u8>, GitError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let child = command
        .spawn()
        .map_err(|error| GitError::NoAnswer(error.to_string()))?;
    let id = child.id();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    match receiver.recv_timeout(limit) {
        Ok(Ok(output)) if output.status.success() => Ok(output.stdout),
        Ok(Ok(output)) => {
            if let Some(signal) = output.status.signal() {
                Err(GitError::NoAnswer(format!(
                    "Git was stopped by signal {signal}"
                )))
            } else {
                Err(GitError::Refused(
                    String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                ))
            }
        }
        Ok(Err(error)) => Err(GitError::NoAnswer(error.to_string())),
        Err(_) => {
            crate::command::kill_group(id);
            Err(GitError::NoAnswer(format!(
                "Git took longer than {} seconds and was stopped",
                limit.as_secs()
            )))
        }
    }
}

#[cfg(test)]
mod tests;
