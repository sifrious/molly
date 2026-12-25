//! What Pest or PHPUnit says about the test classes in some files: those in its list, and those
//! that it has loaded. A program runs one test class of a file and says nothing about the
//! others, so the two are compared here.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::cases::first_ten;
use crate::runner::Php;

/// A class below `TestCase` that a program has loaded and that is not abstract.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Loaded {
    /// Its name, as the list has it.
    pub class: String,
    /// The file that it is in.
    pub file: String,
    /// Whether it has a test.
    pub tests: bool,
}

/// What became of the test classes in the files that a program was asked about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// The files with a class in the list.
    pub files: BTreeSet<String>,
    /// The test classes that the program leaves out, each with its file.
    pub left_out: BTreeSet<String>,
    /// The file of each class in the list, by the name that the report gives the class.
    pub classes: BTreeMap<String, String>,
}

/// The classes in the answer that a program gave at its end, or why it cannot be used.
pub(crate) fn read(answer: &[u8]) -> Result<Vec<Loaded>, String> {
    if answer.is_empty() {
        return Err("it is empty".to_owned());
    }
    serde_json::from_slice(answer).map_err(|error| format!("it cannot be read: {error}"))
}

/// Compare the classes in the list with those that the program has `loaded` from `files`.
///
/// # Errors
///
/// Returns why nobody can compare them, when the file of a class in the list is not known.
pub(crate) fn compare(
    listed: &BTreeMap<String, usize>,
    loaded: &[Loaded],
    files: &[String],
    program: Php,
) -> Result<Found, String> {
    let mut found = Found::default();
    let mut known = BTreeSet::new();
    for class in loaded.iter().filter(|class| files.contains(&class.file)) {
        if listed.contains_key(&class.class) {
            found.files.insert(class.file.clone());
            found.classes.insert(
                report_name(&class.class, program).to_owned(),
                class.file.clone(),
            );
            known.insert(&class.class);
        } else if class.tests {
            found
                .left_out
                .insert(format!("{} in {}", class.class, class.file));
        }
    }

    let unknown = first_ten(
        listed
            .keys()
            .filter(|class| !known.contains(class))
            .cloned(),
    );
    if unknown.is_empty() {
        return Ok(found);
    }
    let name = match program {
        Php::Pest => "Pest",
        Php::PhpUnit => "PHPUnit",
    };
    Err(format!(
        "it does not say which file {unknown} is in. Molly does not know this version of {name}"
    ))
}

/// The number of cases of each class in the list, with the names that the report has.
pub(crate) fn report_numbers(
    listed: &BTreeMap<String, usize>,
    program: Php,
) -> BTreeMap<String, usize> {
    let mut report = BTreeMap::new();
    for (class, number) in listed {
        *report
            .entry(report_name(class, program).to_owned())
            .or_insert(0) += number;
    }
    report
}

/// The name that the report of a program gives a class of its list. Pest leaves out everything up
/// to the first `P\`.
fn report_name(class: &str, program: Php) -> &str {
    match (program, class.split_once("P\\")) {
        (Php::Pest, Some((_, after))) => after,
        _ => class,
    }
}

/// What a person has to look at, when the commands passed and the program `word` says this
/// about its test classes.
pub(crate) fn question(word: &str, found: &Result<Found, String>) -> Option<String> {
    match found {
        Err(reason) => Some(format!(
            "test_classes_unknown: {word} did not say which test classes it has loaded: {reason}"
        )),
        Ok(found) if !found.left_out.is_empty() => Some(format!(
            "required_tests_not_run: {} ({word} runs only one test class of a file)",
            first_ten(found.left_out.iter().cloned())
        )),
        Ok(_) => None,
    }
}

#[cfg(test)]
mod tests;
