//! The commands that the verifier knows: the gates, and the test runners whose result it can
//! read.

use std::path::{Component, Path};

use crate::{Kind, VerificationCommand};

/// A command that can be a gate.
struct Gate {
    /// The words that it begins with.
    program: &'static str,
    /// What it accepts before `--`. An option is in this list only when the command with it
    /// still looks at the code, ends with an error when something is wrong, writes no file and
    /// takes no settings from the task.
    options: &'static [&'static str],
    /// The only words that it accepts after `--`.
    passed_on: &'static [&'static str],
    /// The option without which it writes files.
    only_checks_with: Option<&'static str>,
}

const GATES: [Gate; 3] = [
    Gate {
        program: "cargo fmt",
        options: &["--all", "--check", "-p <package>", "--package <package>"],
        passed_on: &["--check"],
        only_checks_with: Some("--check"),
    },
    Gate {
        program: "cargo clippy",
        options: &[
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
        ],
        // Clippy only warns about a lint that it does not know, so no other name is accepted here.
        passed_on: &["-D", "warnings"],
        only_checks_with: None,
    },
    Gate {
        program: "vendor/bin/pint",
        options: &["--test", "<path>"],
        passed_on: &[],
        only_checks_with: Some("--test"),
    },
];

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
    let gate = match GATES.iter().find(|gate| {
        let program: Vec<&str> = gate.program.split(' ').collect();
        words.len() >= program.len()
            && words
                .iter()
                .zip(program.iter())
                .all(|(word, program_word)| *word == *program_word)
    }) {
        Some(gate) => gate,
        None => {
            return Some(
                "a gate begins with the words cargo fmt, cargo clippy or vendor/bin/pint"
                    .to_owned(),
            );
        }
    };
    let program: Vec<&str> = gate.program.split(' ').collect();
    let options = &words[program.len()..];
    let mut parts = options.splitn(2, |word| *word == "--");
    let before = parts.next().unwrap_or_default();
    let after = parts.next().unwrap_or_default();
    refused_option(before, gate.options)
        .or_else(|| {
            if after.is_empty() {
                None
            } else if gate.passed_on.is_empty() {
                Some("nothing is accepted after --".to_owned())
            } else {
                (after != gate.passed_on)
                    .then(|| format!("after -- only {} is accepted", gate.passed_on.join(" ")))
            }
        })
        .or_else(|| {
            let option = gate.only_checks_with?;
            if !before.contains(&option) && !after.contains(&option) {
                Some(format!("{} without {option} writes files", gate.program))
            } else {
                None
            }
        })
}

/// The first word that is not accepted, with the reason.
fn refused_option(words: &[&str], accepted: &[&str]) -> Option<String> {
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let option = match accepted.iter().find(|option| {
            let first = option.split(' ').next();
            if first == Some("<path>") {
                is_path(word)
            } else {
                first == Some(*word)
            }
        }) {
            Some(option) => option,
            None => return Some(format!("{word} is not one of {}", accepted.join(", "))),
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

/// Whether a word is a path inside of the repository.
fn is_path(word: &str) -> bool {
    !word.is_empty()
        && !word.starts_with('-')
        && Path::new(word)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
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
pub(crate) fn test_runner(cmd: &[String]) -> Option<TestRunner> {
    if is_cargo_test(cmd) {
        return Some(TestRunner::Cargo);
    }
    let mut words = cmd.iter().map(String::as_str);
    let first = words.next()?;
    let runner = match first {
        "vendor/bin/pest" => Php::Pest,
        "vendor/bin/phpunit" => Php::PhpUnit,
        _ => return None,
    };
    for word in words {
        if !is_path(word) {
            return None;
        }
    }
    Some(TestRunner::Php(runner))
}

/// Whether a command runs a program from `vendor/`.
pub(crate) fn needs_vendor(cmd: &[String]) -> bool {
    cmd.first()
        .is_some_and(|program| program.starts_with("vendor/bin/"))
}

/// The options that make a program write the list of its tests to `file` and run none.
///
/// `--all` makes both programs ignore the groups in `phpunit.xml`, and `--ci` makes Pest
/// ignore `->only()`. So the list has every test of the files.
pub(crate) fn list_options(program: Php, file: &str) -> Vec<String> {
    let mut options = vec!["--all".to_owned()];
    if program == Php::Pest {
        options.push("--ci".to_owned());
    }
    options.push("--colors=never".to_owned());
    options.push("--list-tests-xml".to_owned());
    options.push(file.to_owned());
    options
}

/// The options that make a program write a report about the tests to `file`.
pub(crate) fn report_options(file: &str) -> Vec<String> {
    vec![
        "--colors=never".to_owned(),
        "--log-junit".to_owned(),
        file.to_owned(),
    ]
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
