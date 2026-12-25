//! The frozen base, in a repository that belongs to the verifier.

use std::path::{Path, PathBuf};

use crate::git;

/// A bare repository with one commit: the frozen base. Git copies it there and computes the name
/// of every object from its bytes on the way. So no setting, hook or index of the repository that
/// the base comes from has a say in a verdict, and nothing is written into that repository.
pub struct Base {
    pub repository: PathBuf,
    pub commit: String,
}

impl Base {
    /// Make the bare repository `to`, and copy the commit into it that `revision` names in the
    /// repository at `from`.
    ///
    /// `revision` can be any name that Git knows there, and `from` any directory of the
    /// repository. A caller that needs the id of a commit, or the top of the repository, asks
    /// for that itself.
    ///
    /// # Errors
    ///
    /// Returns what Git said, or the disk, when the commit cannot be copied.
    pub fn copy(from: &Path, revision: &str, to: PathBuf) -> Result<Self, String> {
        let unreadable = |error| format!("the base {revision} cannot be read: {error}");
        // Only the name. To look at the commit, Git could fetch it and start a program for that.
        let name = git(
            from,
            &["rev-parse", "--verify", "--end-of-options", revision],
        )
        .map_err(unreadable)?;
        let directory = git(from, &["rev-parse", "--absolute-git-dir"]).map_err(unreadable)?;
        let directory = directory.strip_suffix('\n').unwrap_or(&directory);
        let format = git(from, &["rev-parse", "--show-object-format"]).map_err(unreadable)?;
        let object_format = format!("--object-format={}", format.trim());

        std::fs::create_dir_all(&to).map_err(|error| error.to_string())?;
        git(
            &to,
            &["init", "-q", "--bare", "--template=", &object_format],
        )?;
        git(
            &to,
            &[
                "fetch",
                "-q",
                "--depth=1",
                "--no-tags",
                "--no-auto-maintenance",
                directory,
                name.trim(),
            ],
        )
        .map_err(unreadable)?;
        let commit = git(&to, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"])
            .map_err(unreadable)?
            .trim()
            .to_owned();
        Ok(Self {
            repository: to,
            commit,
        })
    }
}

/// Whether `text` is the full id of a commit: 40 or 64 lowercase hex bytes.
#[must_use]
pub fn is_full_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests;
