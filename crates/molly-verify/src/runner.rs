//! The commands that the verifier knows: the gates, and the test runner whose output it can
//! read.

use std::path::Path;

use crate::{Kind, VerificationCommand};

/// What `cargo fmt` accepts as a gate before `--`. An option is in this list only when the
/// command with it still looks at the code, ends with an error when something is wrong, writes
/// no file and takes no settings from the task.
const FMT: &[&str] = &["--all", "--check", "-p <package>", "--package <package>"];
/// The only words that it accepts after `--`.
const FMT_PASSED_ON: &[&str] = &["--check"];

/// The same for `cargo clippy`.
const CLIPPY: &[&str] = &[
    "--workspace",
    "--all-targets",
    "--all-features",
    "--no-default-features",
    "--features <list>",
    "--no-deps",
    "--offline",
    "--locked",
    "-p <package>",
    "--package <package>",
    "-j <number>",
];
/// Clippy only warns about a lint that it does not know, so no other name is accepted here.
const CLIPPY_PASSED_ON: &[&str] = &["-D", "warnings"];

/// What is wrong with the verification list of a task: one text for each gate that is
/// refused.
#[must_use]
pub fn verification_problems(verification: &[VerificationCommand]) -> Vec<String> {
    verification
        .iter()
        .filter(|command| command.kind == Kind::Gate)
        .filter_map(|command| {
            gate_problem(&command.cmd)
                .map(|problem| format!("gate_refused: {} ({problem})", command.cmd.join(" ")))
        })
        .collect()
}

/// Why a command is no gate, or `None` when it is one.
fn gate_problem(cmd: &[String]) -> Option<String> {
    let words: Vec<&str> = cmd.iter().map(String::as_str).collect();
    let (accepted, passed_on, options) = match words.as_slice() {
        ["cargo", "fmt", options @ ..] => (FMT, FMT_PASSED_ON, options),
        ["cargo", "clippy", options @ ..] => (CLIPPY, CLIPPY_PASSED_ON, options),
        _ => return Some("a gate begins with the words cargo fmt or cargo clippy".to_owned()),
    };
    let mut parts = options.splitn(2, |word| *word == "--");
    let before = parts.next().unwrap_or_default();
    let after = parts.next().unwrap_or_default();
    let writes = words[1] == "fmt" && !options.contains(&"--check");
    let unknown = !after.is_empty() && after != passed_on;
    refused_option(before, accepted)
        .or_else(|| unknown.then(|| format!("after -- only {} is accepted", passed_on.join(" "))))
        .or_else(|| writes.then(|| "cargo fmt without --check writes files".to_owned()))
}

/// The first word that is not accepted, with the reason.
fn refused_option(words: &[&str], accepted: &[&str]) -> Option<String> {
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let Some(option) = accepted
            .iter()
            .find(|option| option.split(' ').next() == Some(*word))
        else {
            return Some(format!("{word} is not one of {}", accepted.join(", ")));
        };
        if option.contains(' ') && !words.next().is_some_and(|value| is_value(value)) {
            return Some(format!(
                "{option} needs a value of letters, digits and _-,/"
            ));
        }
    }
    None
}

/// Whether a word can be the value of an option. A word that begins with a dash is another
/// option.
fn is_value(word: &str) -> bool {
    !word.is_empty()
        && !word.starts_with('-')
        && word
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || "_-,/".contains(letter))
}

/// A program that runs tests, and whose result the verifier can read test by test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TestRunner {
    Cargo,
    Php(Php),
}

/// The test runners of PHP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Php {
    Pest,
    PhpUnit,
}

/// The test runner of a command, or `None` when nobody can read what became of each test.
pub(crate) fn test_runner(_cmd: &[String]) -> Option<TestRunner> {
    None
}

/// Whether a command runs a program from `vendor/`.
pub(crate) fn needs_vendor(_cmd: &[String]) -> bool {
    false
}

/// The options that make a program write the list of its tests to `file` and run none.
pub(crate) fn list_options(_program: Php, _file: &str) -> Vec<String> {
    Vec::new()
}

/// The options that make a program write a report about the tests to `file`.
pub(crate) fn report_options(_file: &str) -> Vec<String> {
    Vec::new()
}

/// Whether a command is `cargo test`, whose output says what became of each test.
pub(crate) fn is_cargo_test(cmd: &[String]) -> bool {
    cmd.first()
        .and_then(|program| Path::new(program).file_name())
        .is_some_and(|name| name == "cargo")
        && cmd.iter().skip(1).any(|arg| arg == "test")
}

#[cfg(test)]
mod tests;
