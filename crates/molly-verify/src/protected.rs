//! The protected files and their tests at the frozen base. They come from the trusted revision,
//! never from the candidate.

use std::collections::BTreeMap;
use std::path::Path;

use crate::Request;
use crate::scope::matches;

/// The names of the functions with `#[test]`, for each file that has any.
pub(crate) type Functions = BTreeMap<String, Vec<String>>;

/// The text of each file.
pub(crate) type Sources = BTreeMap<String, String>;

/// The files of a revision in `repo`, or the error of Git.
///
/// # Errors
///
/// Returns the text of Git when it cannot list the revision.
pub fn base_files(repo: &Path, revision: &str) -> Result<Vec<String>, String> {
    let output = crate::git(repo, &["ls-tree", "-r", "-z", "--name-only", revision])?;
    Ok(output
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(|name| name.to_owned())
        .collect())
}

/// The protected files at the frozen base, or the error of Git.
pub(crate) fn protected_files(request: &Request<'_>) -> Result<Vec<String>, String> {
    let files = base_files(request.repo, request.frozen_base)?;
    Ok(files
        .into_iter()
        .filter(|file| {
            request
                .task
                .protected
                .iter()
                .any(|pattern| matches(pattern, file))
        })
        .collect())
}

/// The tests in the `.rs` files among `files`, as they are at the frozen base, or the error of
/// Git. A file without a test is not in the answer.
pub(crate) fn test_functions(request: &Request<'_>, files: &[String]) -> Result<Functions, String> {
    let mut result = Functions::new();
    for file in files {
        if file.ends_with(".rs") {
            let reference = format!("{}:{}", request.frozen_base, file);
            let text = crate::git(request.repo, &["show", &reference])?;
            let names = crate::test_names(&text);
            if !names.is_empty() {
                result.insert(file.clone(), names);
            }
        }
    }
    Ok(result)
}

/// The `.rs` files among `files`, as they are at the frozen base, or the error of Git.
pub(crate) fn rust_sources(request: &Request<'_>, files: &[String]) -> Result<Sources, String> {
    let mut result = Sources::new();
    for file in files {
        if file.ends_with(".rs") {
            let reference = format!("{}:{}", request.frozen_base, file);
            let text = crate::git(request.repo, &["show", &reference])?;
            result.insert(file.clone(), text);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
