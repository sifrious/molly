//! The protected tests at the frozen base. They come from the trusted revision, never from the
//! candidate.

use crate::Request;

/// The protected files at the frozen base whose name ends with `ending`, or the error of Git. An
/// empty `ending` gives all of them.
pub(crate) fn protected_files(request: &Request<'_>, ending: &str) -> Result<Vec<String>, String> {
    let output = crate::git(
        request.repo,
        &["ls-tree", "-r", "-z", "--name-only", request.frozen_base],
    )?;
    Ok(output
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
        .collect())
}

/// The names of the functions with `#[test]` in the protected `.rs` files, or the error of Git.
pub(crate) fn test_functions(request: &Request<'_>) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for path in protected_files(request, ".rs")? {
        let spec = format!("{}:{}", request.frozen_base, path);
        let source = crate::git(request.repo, &["show", spec.as_str()])?;
        names.extend(crate::test_names(&source));
    }
    names.sort();
    names.dedup();
    Ok(names)
}

#[cfg(test)]
mod tests;
