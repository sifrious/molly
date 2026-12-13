//! The protected tests at the frozen base. They come from the trusted revision, never from the
//! candidate.

use crate::Request;

/// The protected files at the frozen base whose name has this ending.
pub(crate) fn protected_files(request: &Request<'_>, ending: &str) -> Vec<String> {
    let Ok(output) = crate::git(
        request.repo,
        &["ls-tree", "-r", "-z", "--name-only", request.frozen_base],
    ) else {
        return Vec::new();
    };
    output
        .split('\0')
        .filter(|path| {
            path.ends_with(ending)
                && request
                    .task
                    .protected
                    .iter()
                    .any(|pattern| crate::scope::matches(pattern, path))
        })
        .map(|path| path.to_string())
        .collect()
}

/// The names of the functions with `#[test]` in the protected `.rs` files.
pub(crate) fn test_functions(request: &Request<'_>) -> Vec<String> {
    let mut names = Vec::new();
    for path in protected_files(request, ".rs") {
        let spec = format!("{}:{}", request.frozen_base, path);
        let Ok(source) = crate::git(request.repo, &["show", spec.as_str()]) else {
            continue;
        };
        names.extend(crate::test_names(&source));
    }
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests;
