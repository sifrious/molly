//! The tests that a run of Pest or PHPUnit has to confirm, and what its report says about them.

use std::collections::BTreeMap;

use crate::finding::Finding;
use crate::runner::Php;

/// One case of a report. A test with a dataset has a case for each row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Case {
    pub class: String,
    pub name: String,
    /// Why it did not pass: `failure`, `error` or `skipped`.
    pub problem: Option<String>,
}

/// The number of cases of each class in a list that `--list-tests-xml` wrote, or why the list
/// cannot be used.
pub(crate) fn listed(_list: &[u8], _program: Php) -> Result<BTreeMap<String, usize>, String> {
    Err("the list is not read yet".to_owned())
}

/// The cases in a report that `--log-junit` wrote, or why it cannot be read.
pub(crate) fn reported(_report: &[u8]) -> Result<Vec<Case>, String> {
    Err("the report is not read yet".to_owned())
}

/// What a run says about the tests of the frozen base, when the command exited 0. `expected`
/// is the number of cases of each class.
pub(crate) fn confirm_cases(
    name: &str,
    _stdout: &str,
    _report: &Result<Vec<Case>, String>,
    _expected: &BTreeMap<String, usize>,
) -> Finding {
    Finding::Blocked(format!("report_unreadable: {name}"))
}

#[cfg(test)]
mod tests;
