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
pub(crate) fn listed(list: &[u8], program: Php) -> Result<BTreeMap<String, usize>, String> {
    let elements = crate::xml::elements(
        list,
        &[
            "testSuite",
            "tests",
            "testClass",
            "testMethod",
            "groups",
            "group",
            "test",
        ],
    )?;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for element in &elements {
        if element.name != "testMethod" {
            continue;
        }
        let Some(parent_index) = element.parent else {
            return Err("a <testMethod> is not in a <testClass>".to_owned());
        };
        let parent = elements
            .get(parent_index)
            .ok_or_else(|| "a <testMethod> is not in a <testClass>".to_owned())?;
        if parent.name != "testClass" {
            return Err("a <testMethod> is not in a <testClass>".to_owned());
        }
        let class = parent
            .attribute("name")
            .ok_or_else(|| "a <testClass> has no name".to_owned())?;
        // Php::Pest writes another class name into the report than into the list: it leaves out
        // everything up to and including the first `P\` in the name. Php::PhpUnit keeps the name.
        let class = match program {
            Php::Pest => pest_class_name(class),
            Php::PhpUnit => class.to_owned(),
        };
        *counts.entry(class).or_default() += 1;
    }
    if counts.is_empty() {
        return Err("it names no test".to_owned());
    }
    Ok(counts)
}

/// Pest writes the class name without everything up to and including the first `P\`.
fn pest_class_name(name: &str) -> String {
    if let Some(position) = name.find("P\\") {
        name[position + 2..].to_owned()
    } else {
        name.to_owned()
    }
}

/// The cases in a report that `--log-junit` wrote, or why it cannot be read.
pub(crate) fn reported(report: &[u8]) -> Result<Vec<Case>, String> {
    let elements = crate::xml::elements(
        report,
        &[
            "testsuites",
            "testsuite",
            "testcase",
            "failure",
            "error",
            "skipped",
            "system-out",
        ],
    )?;
    let is_problem = |name: &str| matches!(name, "failure" | "error" | "skipped");
    for element in &elements {
        if is_problem(&element.name) {
            let Some(parent_index) = element.parent else {
                return Err(format!("a <{}> is not in a <testcase>", element.name));
            };
            let parent = elements
                .get(parent_index)
                .ok_or_else(|| format!("a <{}> is not in a <testcase>", element.name))?;
            if parent.name != "testcase" {
                return Err(format!("a <{}> is not in a <testcase>", element.name));
            }
        }
    }
    let mut cases = Vec::new();
    for (index, element) in elements.iter().enumerate() {
        if element.name != "testcase" {
            continue;
        }
        let class = element
            .attribute("class")
            .ok_or_else(|| "a <testcase> has no class".to_owned())?;
        let name = element
            .attribute("name")
            .ok_or_else(|| "a <testcase> has no name".to_owned())?;
        let problem = elements
            .iter()
            .filter(|other| other.parent == Some(index) && is_problem(&other.name))
            .map(|other| other.name.clone())
            .next();
        cases.push(Case {
            class: class.to_owned(),
            name: name.to_owned(),
            problem,
        });
    }
    Ok(cases)
}

/// What a run says about the tests of the frozen base, when the command exited 0. `expected`
/// is the number of cases of each class.
pub(crate) fn confirm_cases(
    name: &str,
    stdout: &str,
    report: &Result<Vec<Case>, String>,
    expected: &BTreeMap<String, usize>,
) -> Finding {
    let cases = match report {
        Ok(cases) => cases,
        Err(error) => {
            return Finding::Blocked(format!(
                "report_unreadable: {name} exited 0, and its report cannot be read: {error}"
            ));
        }
    };
    let found = count_cases(cases, expected);
    if let Some(classes) = filter_classes(expected, &found, |f, n| f == 0, |c, _, _| c.to_owned()) {
        return Finding::Blocked(format!(
            "test_classes_missing: {name} exited 0, and its report has no test of {classes}"
        ));
    }
    if let Some(classes) = filter_classes(
        expected,
        &found,
        |f, n| f < n,
        |c, f, n| format!("{c} ({f} of {n})"),
    ) {
        return Finding::Blocked(format!(
            "tests_missing: {name} exited 0, and its report has fewer tests than the frozen base: {classes}"
        ));
    }
    let mut problems = Vec::new();
    for case in cases {
        if expected.contains_key(&case.class) {
            if let Some(problem) = &case.problem {
                problems.push(format!("{}: {} ({})", case.class, case.name, problem));
            }
        }
    }
    if !problems.is_empty() {
        return Finding::Blocked(format!(
            "tests_not_passed: {name} exited 0, and these protected tests did not pass: {}",
            problems.join(", ")
        ));
    }
    if says_failed(stdout) {
        return Finding::Blocked(format!(
            "output_says_failed: {name} exited 0, and its report has no failure, but its output says that a test failed"
        ));
    }
    if let Some(classes) = filter_classes(
        expected,
        &found,
        |f, n| f > n,
        |c, f, n| format!("{c} ({f} instead of {n})"),
    ) {
        return Finding::Review(format!(
            "more_tests_than_listed: {name} exited 0, and its report has more tests than the frozen base: {classes}"
        ));
    }
    Finding::Confirmed
}

/// The number of cases of each expected class found in the report.
fn count_cases(cases: &[Case], expected: &BTreeMap<String, usize>) -> BTreeMap<String, usize> {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for case in cases {
        if expected.contains_key(&case.class) {
            *found.entry(case.class.clone()).or_default() += 1;
        }
    }
    found
}

/// The classes of `expected` whose counts match `cmp`, each rendered by `render` and joined
/// with `, `.
fn filter_classes<F, R>(
    expected: &BTreeMap<String, usize>,
    found: &BTreeMap<String, usize>,
    cmp: F,
    render: R,
) -> Option<String>
where
    F: Fn(usize, usize) -> bool,
    R: Fn(&str, usize, usize) -> String,
{
    let mut parts = Vec::new();
    for (class, number) in expected {
        let found_count = found.get(class).copied().unwrap_or(0);
        if cmp(found_count, *number) {
            parts.push(render(class, found_count, *number));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

/// Whether a line of the output says that a test failed.
fn says_failed(stdout: &str) -> bool {
    for line in stdout.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(first) = words.first() else {
            continue;
        };
        if line == "FAILURES!" || line == "ERRORS!" {
            return true;
        }
        if !line.starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        if (*first == "FAIL" || *first == "FAILED") && words.len() > 1 {
            return true;
        }
        if *first == "Tests:" {
            for (i, word) in words.iter().enumerate() {
                if is_number(word) {
                    if let Some(next) = words.get(i + 1) {
                        if matches!(
                            *next,
                            "failed" | "failed," | "error" | "error," | "errors" | "errors,"
                        ) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

/// Whether a word is a whole number.
fn is_number(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests;
