//! What Pest or PHPUnit says about the test classes in some files: those in its list, and those
//! that it has loaded. A program runs one test class of a file and says nothing about the
//! others, so the two are compared here.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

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
pub(crate) fn read(_answer: &[u8]) -> Result<Vec<Loaded>, String> {
    Err(String::new())
}

/// Compare the classes in the list with those that the program has `loaded` from `files`.
///
/// # Errors
///
/// Returns why nobody can compare them, when the file of a class in the list is not known.
pub(crate) fn compare(
    _listed: &BTreeMap<String, usize>,
    _loaded: &[Loaded],
    _files: &[String],
    _program: Php,
) -> Result<Found, String> {
    Err(String::new())
}

/// The number of cases of each class in the list, with the names that the report has.
pub(crate) fn report_numbers(
    _listed: &BTreeMap<String, usize>,
    _program: Php,
) -> BTreeMap<String, usize> {
    BTreeMap::new()
}
