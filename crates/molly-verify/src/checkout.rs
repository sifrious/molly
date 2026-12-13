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
    pub(crate) fn new(request: &Request<'a>, _name: &str) -> Result<Self, String> {
        let _ = Self {
            repo: request.repo,
            path: PathBuf::new(),
        };
        Err("the checkout is not written yet".to_owned())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Checkout<'_> {
    fn drop(&mut self) {
        let _ = self.repo;
    }
}

#[cfg(test)]
mod tests;
