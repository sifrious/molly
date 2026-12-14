//! Which tests of a task have to run. The task and the files of the frozen base say it, and
//! nothing else does.

use crate::scope::matches;

/// What a task asks for, worked out from the files of its frozen base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Required {
    /// The `.rs` and `.php` files whose tests have to run.
    pub files: Vec<String>,
    /// Why nobody can run what the task asks for, as blockers. Empty when nothing is wrong.
    pub blockers: Vec<String>,
}

/// A test file ends with `.rs` or `.php` and is below `tests/` or named `tests.rs`.
/// A fixture or snapshot is no test file.
#[must_use]
pub fn is_test_file(path: &str) -> bool {
    let below_tests = path.starts_with("tests/") || path.contains("/tests/");
    is_code(path) && (below_tests || path.ends_with("/tests.rs") || path == "tests.rs")
}

/// Whether a file can have tests that Molly knows.
fn is_code(path: &str) -> bool {
    path.ends_with(".rs") || path.ends_with(".php")
}

/// The entries of `required_tests` that no entry of `protected` covers. Their tests could
/// change, so a task with one is refused.
#[must_use]
pub fn uncovered<'a>(_protected: &[String], _required_tests: &'a [String]) -> Vec<&'a str> {
    Vec::new()
}

/// Whether this is a file whose tests have to run. With `required_tests` it is every `.rs` and
/// `.php` file that an entry selects, without it every protected test file.
#[must_use]
pub fn has_to_run(_protected: &[String], _required_tests: Option<&[String]>, _path: &str) -> bool {
    false
}

/// What the task asks for, in a base with these files. Without `required_tests` the tests in
/// every protected file count.
#[must_use]
pub fn required(
    _protected: &[String],
    _required_tests: Option<&[String]>,
    _base: &[String],
) -> Required {
    Required {
        files: Vec::new(),
        blockers: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
