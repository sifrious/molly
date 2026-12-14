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
    let file_set: BTreeSet<&str> = files.iter().map(|file| file.as_str()).collect();
    let mut found_files = BTreeSet::new();
    let mut left_out = BTreeSet::new();
    let mut known = BTreeSet::new();

    for class in loaded {
        if !file_set.contains(class.file.as_str()) {
            continue;
        }
        if listed.contains_key(class.class.as_str()) {
            found_files.insert(class.file.clone());
            known.insert(class.class.as_str());
        } else if class.tests {
            left_out.insert(format!("{} in {}", class.class, class.file));
        }
    }

    let unknown: Vec<String> = listed
        .keys()
        .filter(|class| !known.contains(class.as_str()))
        .map(|class| class.clone())
        .collect();

    if !unknown.is_empty() {
        let program_name = match program {
            Php::Pest => "Pest",
            Php::PhpUnit => "PHPUnit",
        };
        return Err(format!(
            "it does not say which file {} is in. Molly does not know this version of {program_name}",
            first_ten(unknown.into_iter()),
        ));
    }

    Ok(Found {
        files: found_files,
        left_out,
    })
}

/// The number of cases of each class in the list, with the names that the report has.
pub(crate) fn report_numbers(
    listed: &BTreeMap<String, usize>,
    program: Php,
) -> BTreeMap<String, usize> {
    let strip_pest = matches!(program, Php::Pest);
    let mut report = BTreeMap::new();
    for (class, number) in listed {
        let name = if strip_pest {
            match class.split_once("P\\") {
                Some((_, after)) => after.to_owned(),
                None => class.clone(),
            }
        } else {
            class.clone()
        };
        *report.entry(name).or_insert(0) += number;
    }
    report
}

#[cfg(test)]
mod tests;
