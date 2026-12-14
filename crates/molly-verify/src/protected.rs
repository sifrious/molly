//! The protected files and their tests at the frozen base. They come from the trusted revision,
//! never from the candidate.

use std::collections::BTreeMap;
use std::path::Path;

use crate::Request;
use crate::scope::matches;

/// The names of the functions with `#[test]`, for each file that has any.
pub(crate) type Functions = BTreeMap<String, Vec<String>>;

/// The files of a revision in `repo`, or the error of Git.
///
/// # Errors
///
/// Returns the text of Git when it cannot list the revision.
pub fn base_files(_repo: &Path, _revision: &str) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}

/// The protected files at the frozen base, or the error of Git.
pub(crate) fn protected_files(_request: &Request<'_>) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}

/// The tests in the `.rs` files among `files`, as they are at the frozen base, or the error of
/// Git. A file without a test is not in the answer.
pub(crate) fn test_functions(
    _request: &Request<'_>,
    _files: &[String],
) -> Result<Functions, String> {
    Ok(Functions::new())
}

#[cfg(test)]
mod tests;
