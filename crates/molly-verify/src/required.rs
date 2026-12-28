//! Which tests of a task have to run. The task and the files of the frozen base say it, and
//! nothing else does.

use std::collections::BTreeSet;

use crate::Task;
use crate::cases::first_ten;
use crate::runner::{TestRunner, go, test_runner};
use crate::scope::matches;

/// What a task asks for, worked out from the files of its frozen base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Required {
    /// The `.rs`, `.php` and `_test.go` files whose tests have to run.
    pub files: Vec<String>,
    /// Why nobody can run what the task asks for, as blockers. Empty when nothing is wrong.
    pub blockers: Vec<String>,
}

/// A test file ends with `.rs` or `.php` and is below `tests/` or named `tests.rs`, or it is a
/// `_test.go` file that Go looks at. A fixture or snapshot is no test file.
fn is_test_file(path: &str) -> bool {
    if go::is_test_file(path) {
        return true;
    }
    let below_tests = path.starts_with("tests/") || path.contains("/tests/");
    is_code(path) && (below_tests || path.ends_with("/tests.rs") || path == "tests.rs")
}

/// Whether a file can have tests that Molly knows.
fn is_code(path: &str) -> bool {
    path.ends_with(".rs") || path.ends_with(".php") || go::is_test_file(path)
}

/// The entries of `required_tests` that no entry of `protected` covers. Their tests could
/// change, so a task with one is refused.
#[must_use]
pub fn uncovered<'a>(protected: &[String], required_tests: &'a [String]) -> Vec<&'a str> {
    required_tests
        .iter()
        .filter_map(|entry| {
            (!protected.iter().any(|pattern| matches(pattern, entry))).then_some(entry.as_str())
        })
        .collect()
}

/// Whether this is a file whose tests have to run. With `required_tests` it is every `.rs`,
/// `.php` and `_test.go` file that an entry selects, without it every protected test file.
#[must_use]
pub fn has_to_run(protected: &[String], required_tests: Option<&[String]>, path: &str) -> bool {
    match required_tests {
        Some(entries) => is_code(path) && entries.iter().any(|entry| matches(entry, path)),
        None => is_test_file(path) && protected.iter().any(|pattern| matches(pattern, path)),
    }
}

/// What the task asks for, in a base with these files. Without `required_tests` the tests in
/// every protected file count.
#[must_use]
pub fn required(
    protected: &[String],
    required_tests: Option<&[String]>,
    base: &[String],
) -> Required {
    let entries: &[String] = required_tests.unwrap_or_default();
    let select: &[String] = required_tests.unwrap_or(protected);
    let files: Vec<String> = base
        .iter()
        .filter(|path| is_code(path) && select.iter().any(|entry| matches(entry, path)))
        .cloned()
        .collect();
    let not_protected = uncovered(protected, entries);
    let mut blockers: Vec<String> = not_protected
        .iter()
        .map(|entry| format!("required_test_not_protected: {entry}"))
        .collect();
    let missing = |name: &str| format!("required_test_missing: {name} (not in the frozen base)");
    for entry in entries {
        if not_protected.contains(&entry.as_str()) {
            continue;
        }
        if !base.iter().any(|path| matches(entry, path)) {
            blockers.push(missing(entry));
        } else if !files.iter().any(|file| matches(entry, file)) {
            blockers.push(format!(
                "required_test_missing: {entry} (no .rs, .php or _test.go file)"
            ));
        }
    }
    for path in protected {
        if is_test_file(path) && !base.iter().any(|base_path| base_path == path) {
            let blocker = missing(path);
            if !blockers.contains(&blocker) {
                blockers.push(blocker);
            }
        }
    }
    Required { files, blockers }
}

/// Whether a command of the task runs the tests in files with this ending and says what became
/// of each.
pub(crate) fn runs(task: &Task, ending: &str) -> bool {
    task.verification
        .iter()
        .any(|command| match test_runner(&command.cmd) {
            Some(TestRunner::Cargo) => ending == ".rs",
            Some(TestRunner::Php(_)) => ending == ".php",
            Some(TestRunner::Go) => ending == "_test.go",
            None => false,
        })
}

/// The tests that have to run and that nothing ran, as blockers, for a task whose commands all
/// passed. `files` are those of [`required`], and `with_a_test` has the files with a test that
/// ran.
pub(crate) fn not_run(task: &Task, files: &[String], with_a_test: &BTreeSet<&str>) -> Vec<String> {
    let mut blockers: Vec<String> = Vec::new();
    for (ending, language) in [(".rs", "Rust"), (".php", "PHP"), ("_test.go", "Go")] {
        if runs(task, ending) {
            continue;
        }
        let names = first_ten(
            files
                .iter()
                .filter(|file| file.ends_with(ending))
                .filter(|file| has_to_run(&task.protected, task.required_tests.as_deref(), file))
                .cloned(),
        );
        if !names.is_empty() {
            blockers.push(format!(
                "required_tests_not_run: {names} (no command runs the {language} tests)"
            ));
        }
    }
    for entry in task.required_tests.iter().flatten() {
        if files
            .iter()
            .filter(|file| matches(entry, file))
            .all(|file| {
                let runs_language = [".rs", ".php", "_test.go"]
                    .iter()
                    .any(|ending| file.ends_with(ending) && runs(task, ending));
                runs_language && !with_a_test.contains(file.as_str())
            })
        {
            blockers.push(format!(
                "required_tests_not_run: {entry} (no command reported a test in it)"
            ));
        }
    }
    blockers
}

#[cfg(test)]
mod tests;
