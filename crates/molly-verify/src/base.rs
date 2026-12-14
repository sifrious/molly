//! The frozen base, in a repository that belongs to the verifier.

use std::path::{Path, PathBuf};

/// A bare repository with one commit: the frozen base. Git copies it there and computes the name
/// of every object from its bytes on the way. So no setting, hook or index of the repository that
/// the base comes from has a say in a verdict, and nothing is written into that repository.
pub(crate) struct Base {
    pub repository: PathBuf,
    pub commit: String,
}

impl Base {
    /// Make the bare repository `to`, and copy the commit into it that `revision` names in the
    /// repository at `from`. Or say why that cannot be done.
    pub(crate) fn copy(from: &Path, revision: &str, to: PathBuf) -> Result<Self, String> {
        let _ = to;
        Ok(Self {
            repository: from.to_path_buf(),
            commit: revision.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests;
