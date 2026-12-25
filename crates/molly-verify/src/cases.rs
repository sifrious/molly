//! The tests that a run of Pest or PHPUnit has to confirm, and what its report says about them.

use std::collections::BTreeMap;

use crate::finding::Finding;
use crate::xml::Element;

/// One case of a report. A test with a dataset has a case for each row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Case {
    pub class: String,
    pub name: String,
    /// Why it did not pass: `failure`, `error` or `skipped`.
    pub problem: Option<String>,
    /// The class of what was thrown, from the `type` of its `failure` or `error`.
    pub thrown: Option<String>,
    /// How long it ran, in seconds, as the report writes it.
    pub time: Option<String>,
}

impl Case {
    /// The case as the RED of a workflow reports it: `passed`, `failed`, `errored` or `skipped`,
    /// with what was thrown and how many milliseconds it ran, when the report says so.
    pub(crate) fn to_json(&self) -> serde_json::Value {
        let status = match self.problem.as_deref() {
            None => "passed",
            Some("failure") => "failed",
            Some("error") => "errored",
            Some(_) => "skipped",
        };
        serde_json::json!({
            "class": self.class,
            "name": self.name,
            "status": status,
            "failure_class": self.thrown,
            "message": null,
            "duration_ms": self.time.as_deref().and_then(milliseconds),
        })
    }
}

/// Seconds as a report writes them, such as `0.003`, in whole milliseconds.
fn milliseconds(seconds: &str) -> Option<u64> {
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    if whole.is_empty()
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let millis: String = fraction.chars().chain("000".chars()).take(3).collect();
    whole
        .parse::<u64>()
        .ok()?
        .checked_mul(1_000)?
        .checked_add(millis.parse::<u64>().ok()?)
}

/// The number of cases of each class in a list that `--list-tests-xml` wrote, or why the list
/// cannot be used.
pub(crate) fn listed_classes(list: &[u8]) -> Result<BTreeMap<String, usize>, String> {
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
        let parent = element
            .parent
            .and_then(|at| elements.get(at))
            .filter(|parent| parent.name == "testClass")
            .ok_or("a <testMethod> is not in a <testClass>")?;
        let class = parent
            .attribute("name")
            .ok_or_else(|| "a <testClass> has no name".to_owned())?;
        *counts.entry(class.to_owned()).or_default() += 1;
    }
    if counts.is_empty() {
        return Err("it names no test".to_owned());
    }
    Ok(counts)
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
    let mut cases: BTreeMap<usize, Case> = BTreeMap::new();
    for (index, element) in elements.iter().enumerate() {
        match element.name.as_str() {
            "testcase" => {
                cases.insert(index, case(element)?);
            }
            "failure" | "error" | "skipped" => {
                let Some(case) = element.parent.and_then(|at| cases.get_mut(&at)) else {
                    return Err(format!("a <{}> is not in a <testcase>", element.name));
                };
                if case.problem.is_none() {
                    case.problem = Some(element.name.clone());
                    case.thrown = element.attribute("type").map(str::to_owned);
                }
            }
            _ => {}
        }
    }
    Ok(cases.into_values().collect())
}

/// The case that a `testcase` element stands for. Nothing is known about a problem yet.
fn case(element: &Element) -> Result<Case, String> {
    let class = element
        .attribute("class")
        .ok_or_else(|| "a <testcase> has no class".to_owned())?;
    let name = element
        .attribute("name")
        .ok_or_else(|| "a <testcase> has no name".to_owned())?;
    Ok(Case {
        class: class.to_owned(),
        name: name.to_owned(),
        time: element.attribute("time").map(str::to_owned),
        ..Case::default()
    })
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
    let found = count_cases(cases);
    if let Some((code, what)) = failure(stdout, cases, expected, &found) {
        return Finding::Blocked(format!("{code}: {name} exited 0, and {what}"));
    }
    let more = classes(
        expected,
        &found,
        |f, n| f > n,
        |c, f, n| format!("{c} ({f} instead of {n})"),
    );
    if !more.is_empty() {
        // A dataset can come from code that the candidate changed, so a person has to look.
        return Finding::Review(format!(
            "more_tests_than_listed: {name} exited 0, and its report has more tests than the frozen base: {more}"
        ));
    }
    Finding::Confirmed
}

/// The number of cases of each class in the report.
fn count_cases(cases: &[Case]) -> BTreeMap<String, usize> {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for case in cases {
        *found.entry(case.class.clone()).or_default() += 1;
    }
    found
}

/// The classes whose number of cases is wrong, as one text. Empty when there is none.
fn classes(
    expected: &BTreeMap<String, usize>,
    found: &BTreeMap<String, usize>,
    is_wrong: fn(usize, usize) -> bool,
    text: fn(&str, usize, usize) -> String,
) -> String {
    expected
        .iter()
        .filter_map(|(class, number)| {
            let found_count = found.get(class).copied().unwrap_or_default();
            is_wrong(found_count, *number).then(|| text(class, found_count, *number))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What speaks against a run whose report can be read: a code, and what is wrong.
fn failure(
    stdout: &str,
    cases: &[Case],
    expected: &BTreeMap<String, usize>,
    found: &BTreeMap<String, usize>,
) -> Option<(&'static str, String)> {
    let missing = classes(expected, found, |f, _| f == 0, |c, _, _| c.to_owned());
    if !missing.is_empty() {
        return Some((
            "test_classes_missing",
            format!("its report has no test of {missing}"),
        ));
    }
    let fewer = classes(
        expected,
        found,
        |f, n| f < n,
        |c, f, n| format!("{c} ({f} of {n})"),
    );
    if !fewer.is_empty() {
        return Some((
            "tests_missing",
            format!("its report has fewer tests than the frozen base: {fewer}"),
        ));
    }
    let not_passed = not_passed(cases, expected);
    if !not_passed.is_empty() {
        return Some((
            "tests_not_passed",
            format!("these protected tests did not pass: {not_passed}"),
        ));
    }
    if says_failed(stdout) {
        return Some((
            "output_says_failed",
            "its report has no failure, but its output says that a test failed".to_owned(),
        ));
    }
    None
}

/// The cases of an expected class that did not pass, as one text. Empty when there is none.
fn not_passed(cases: &[Case], expected: &BTreeMap<String, usize>) -> String {
    named(
        cases
            .iter()
            .filter(|case| expected.contains_key(&case.class)),
    )
}

/// The first ten of these texts, and how many more there are. A blocker stays readable this way.
pub(crate) fn first_ten(mut texts: impl Iterator<Item = String>) -> String {
    let first: Vec<String> = texts.by_ref().take(10).collect();
    let more = texts.count();
    let mut text = first.join(", ");
    if more > 0 {
        text.push_str(&format!(" and {more} more"));
    }
    text
}

/// Ten of these cases at most, each with what became of it, and how many more there are.
fn named<'a>(cases: impl Iterator<Item = &'a Case>) -> String {
    first_ten(cases.filter_map(|case| {
        case.problem
            .as_ref()
            .map(|problem| format!("{}: {} ({problem})", case.class, case.name))
    }))
}

/// The cases that failed or had an error, protected or not, as one text. Empty when there is none.
pub(crate) fn failing(cases: &[Case]) -> String {
    named(
        cases
            .iter()
            .filter(|case| matches!(case.problem.as_deref(), Some("failure") | Some("error"))),
    )
}

/// Whether the output says that a test failed.
fn says_failed(stdout: &str) -> bool {
    stdout.lines().any(line_says_failed)
}

/// Whether one line of the output says that a test failed.
fn line_says_failed(line: &str) -> bool {
    if line == "FAILURES!" || line == "ERRORS!" {
        return true;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    let Some(first) = words.first() else {
        return false;
    };
    if !line.starts_with(|c: char| c.is_whitespace()) {
        return false;
    }
    if (*first == "FAIL" || *first == "FAILED") && words.len() > 1 {
        return true;
    }
    if *first == "Tests:" {
        return words
            .windows(2)
            .any(|pair| is_number(pair[0]) && pair[1].trim_end_matches(',') == "failed");
    }
    false
}

/// Whether a word is a whole number.
fn is_number(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests;
