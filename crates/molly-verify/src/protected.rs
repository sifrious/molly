//! The protected files and their tests at the frozen base. They come from the trusted revision,
//! never from the candidate.

use std::collections::BTreeMap;
use std::path::Path;

use crate::Request;
use crate::scope::matches;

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

/// The digest of each protected file in the workspace, by its path. A file that is no regular
/// file there has none.
pub(crate) type Digests = BTreeMap<String, Option<String>>;

/// The digest of each of `files` below `workspace`: the SHA-256 of its bytes as hex. A link is
/// never followed, so it has none, and neither has a directory or a file that is missing or
/// cannot be read.
pub(crate) fn digests(workspace: &Path, files: &[String]) -> Digests {
    let mut result = Digests::new();
    for file in files {
        let digest = std::fs::symlink_metadata(workspace.join(file))
            .ok()
            .filter(|meta| meta.file_type().is_file())
            .and_then(|_| std::fs::read(workspace.join(file)).ok())
            .map(|bytes| crate::sha256_hex(&bytes));
        result.insert(file.clone(), digest);
    }
    result
}

/// The files of `before` whose digest in `after` is another one, or missing there, in
/// the order of their paths.
pub(crate) fn changed(before: &Digests, after: &Digests) -> Vec<String> {
    let mut result = Vec::new();
    for (path, digest) in before {
        if after.get(path) != Some(digest) {
            result.push(path.clone());
        }
    }
    result
}

#[cfg(test)]
mod tests;
