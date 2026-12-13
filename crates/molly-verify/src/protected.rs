//! The protected tests at the frozen base. They come from the trusted revision, never from the
//! candidate.

use crate::Request;

/// The protected files at the frozen base whose name has this ending.
pub(crate) fn protected_files(_request: &Request<'_>, _ending: &str) -> Vec<String> {
    Vec::new()
}

/// The names of the functions with `#[test]` in the protected `.rs` files.
pub(crate) fn test_functions(_request: &Request<'_>) -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests;
