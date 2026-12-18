//! A checkout of the frozen base, in the scratch directory of the verifier.

use std::path::{Path, PathBuf};

use crate::Request;

/// Git removes the checkout when this value is dropped.
pub(crate) struct Checkout<'a> {
    repo: &'a Path,
    path: PathBuf,
}

impl<'a> Checkout<'a> {
    /// Check out the frozen base into the directory `name` of the scratch directory, or say
    /// why Git cannot.
    pub(crate) fn new(request: &Request<'a>, name: &str) -> Result<Self, String> {
        let checkout = Self {
            repo: request.repo,
            path: request.scratch.join(name),
        };
        crate::git(
            request.repo,
            &[
                "worktree",
                "add",
                "--detach",
                &*checkout.path.to_string_lossy(),
                request.frozen_base,
            ],
        )?;
        Ok(checkout)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Checkout<'_> {
    fn drop(&mut self) {
        let _ = crate::git(
            self.repo,
            &[
                "worktree",
                "remove",
                "--force",
                &*self.path.to_string_lossy(),
            ],
        );
    }
}

#[cfg(test)]
mod tests;
