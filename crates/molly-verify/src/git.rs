//! How the verifier and the loop start Git.

use std::path::Path;
use std::process::Command;

/// What keeps git from reading a file outside the repository: the settings of the person and of
/// the computer, and their lists of ignored files and attributes. The last one keeps it from
/// reading another object than the one that a name stands for.
const OWN_SETTINGS_ONLY: [(&str, &str); 5] = [
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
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

/// Run git in `dir` as [`git_bytes`] does, and return stdout as text, or stderr as the error.
///
/// # Errors
///
/// Returns git's stderr when git exits non-zero or cannot start.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_bytes(dir, args).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Run git in `dir`, with the settings of the repository alone and without hooks, whatever the
/// environment names, and return raw stdout, or stderr as the error.
///
/// # Errors
///
/// Returns git's stderr when git exits non-zero or cannot start.
pub fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if !git_may_see(&name.to_string_lossy()) {
            command.env_remove(&name);
        }
    }
    let output = command
        .envs(OWN_SETTINGS_ONLY)
        // A hook of the repository itself is in no settings file. It would run outside the sandbox.
        .args(["-c", "core.hooksPath=/dev/null"])
        // A name is what it is on the disk. On a Mac, Git makes one character of a letter that is
        // two there, and everywhere it writes letters such as `ü` as numbers.
        .args(["-c", "core.precomposeunicode=false"])
        .args(["-c", "core.quotepath=off"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;

    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(test)]
mod tests;
