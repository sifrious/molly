//! Which tests of a task have to run. The task and the files of the frozen base say it, and
//! nothing else does.

use crate::Task;
use crate::cases::first_ten;
use crate::protected::Functions;
use crate::runner::{TestRunner, test_runner};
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
pub fn uncovered<'a>(protected: &[String], required_tests: &'a [String]) -> Vec<&'a str> {
    required_tests
        .iter()
        .filter_map(|entry| {
            (!protected.iter().any(|pattern| matches(pattern, entry))).then_some(entry.as_str())
        })
        .collect()
}

/// Whether this is a file whose tests have to run. With `required_tests` it is every `.rs` and
/// `.php` file that an entry selects, without it every protected test file.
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
    let mut blockers: Vec<String> = Vec::new();
    let not_protected = uncovered(protected, entries);
    for entry in &not_protected {
        blockers.push(format!("required_test_not_protected: {entry}"));
    }
    for entry in entries {
        if not_protected.contains(&entry.as_str()) {
            continue;
        }
        if !base.iter().any(|path| matches(entry, path)) {
            blockers.push(format!(
                "required_test_missing: {entry} (not in the frozen base)"
            ));
        } else if !files.iter().any(|file| matches(entry, file)) {
            blockers.push(format!(
                "required_test_missing: {entry} (no .rs or .php file)"
            ));
        }
    }
    for path in protected {
        if is_test_file(path) && !base.iter().any(|base_path| base_path == path) {
            let blocker = format!("required_test_missing: {path} (not in the frozen base)");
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
    match ending {
        ".rs" => task
            .verification
            .iter()
            .any(|command| matches!(test_runner(&command.cmd), Some(TestRunner::Cargo))),
        ".php" => task
            .verification
            .iter()
            .any(|command| matches!(test_runner(&command.cmd), Some(TestRunner::Php(_)))),
        _ => false,
    }
}

/// The tests that have to run and that nothing ran, as blockers, for a task whose commands all
/// passed. `files` are those of [`required`], and `functions` has the Rust tests in them.
pub(crate) fn not_run(task: &Task, files: &[String], functions: &Functions) -> Vec<String> {
    let mut blockers: Vec<String> = Vec::new();
    for ending in [".rs", ".php"] {
        if runs(task, ending) {
            continue;
        }
        let language = if ending == ".rs" { "Rust" } else { "PHP" };
        let named: Vec<String> = files
            .iter()
            .filter(|file| file.ends_with(ending))
            .filter(|file| has_to_run(&task.protected, task.required_tests.as_deref(), file))
            .cloned()
            .collect();
        if !named.is_empty() {
            let names = first_ten(named.into_iter());
            blockers.push(format!(
                "required_tests_not_run: {names} (no command runs the {language} tests)"
            ));
        }
    }
    if runs(task, ".rs") {
        if let Some(entries) = task.required_tests.as_deref() {
            for entry in entries {
                let matched: Vec<String> = files
                    .iter()
                    .filter(|file| matches(entry, file))
                    .cloned()
                    .collect();
                if matched.iter().all(|file| file.ends_with(".rs"))
                    && matched.iter().all(|file| !functions.contains_key(file))
                {
                    blockers.push(format!(
                        "required_tests_not_run: {entry} (no #[test] function in it)"
                    ));
                }
            }
        }
    }
    blockers
}

#[cfg(test)]
mod tests;
