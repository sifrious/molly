//! The commands that the verifier knows: the gates, and the test runners whose result it can
//! read.

use std::path::Path;

// This belongs in `lib.rs` with the other modules. It moves there when the open changes to that file
// have landed (MME-9313).
#[path = "go.rs"]
pub(crate) mod go;

use crate::scope::escapes;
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
    /// Whether it looks at nothing without a path.
    needs_a_path: bool,
}

const GATES: [Gate; 5] = [
    Gate {
        program: "cargo fmt",
        options: &["--all", "--check", "-p <package>", "--package <package>"],
        passed_on: &["--check"],
        only_checks_with: Some("--check"),
        needs_a_path: false,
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
        needs_a_path: false,
    },
    Gate {
        program: "vendor/bin/pint",
        options: &["--test", "<path>"],
        passed_on: &[],
        only_checks_with: Some("--test"),
        needs_a_path: false,
    },
    // `gofmt -l` exits 0 also when it names a file. `commands` reads what it prints.
    Gate {
        program: "gofmt",
        options: &["-l", "-s", GO_PATH],
        passed_on: &[],
        only_checks_with: Some("-l"),
        needs_a_path: true,
    },
    Gate {
        program: "go vet",
        options: &[GO_PACKAGES],
        passed_on: &[],
        only_checks_with: None,
        needs_a_path: false,
    },
];

/// Stands for a path from the root of the repository, or `.` for all of it.
const GO_PATH: &str = "<path-or-dot>";

/// Stands for packages below the root of the repository, as Go names them.
const GO_PACKAGES: &str = "<./packages>";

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
    let Some((gate, options)) = GATES.iter().find_map(|gate| {
        let program: Vec<&str> = gate.program.split(' ').collect();
        words
            .strip_prefix(program.as_slice())
            .map(|options| (gate, options))
    }) else {
        return Some(
            "a gate begins with the words cargo fmt, cargo clippy, vendor/bin/pint, gofmt or go vet".to_owned(),
        );
    };
    option_problem(gate, options)
}

/// Why a gate with these options is refused, or `None` when it is accepted.
fn option_problem(gate: &Gate, options: &[&str]) -> Option<String> {
    let mut parts = options.splitn(2, |word| *word == "--");
    let before = parts.next().unwrap_or_default();
    let after = parts.next().unwrap_or_default();
    refused_option(before, gate.options)
        .or_else(|| {
            (!after.is_empty() && after != gate.passed_on).then(|| {
                if gate.passed_on.is_empty() {
                    "nothing is accepted after --".to_owned()
                } else {
                    format!("after -- only {} is accepted", gate.passed_on.join(" "))
                }
            })
        })
        .or_else(|| {
            let option = gate.only_checks_with?;
            if !before.contains(&option) && !after.contains(&option) {
                Some(format!("{} without {option} writes files", gate.program))
            } else {
                None
            }
        })
        .or_else(|| {
            let has_a_path = before.iter().any(|word| !word.starts_with('-'));
            (gate.needs_a_path && !has_a_path)
                .then(|| format!("{} without a path looks at nothing", gate.program))
        })
}

/// The first word that is not accepted, with the reason.
fn refused_option(words: &[&str], accepted: &[&str]) -> Option<String> {
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let option = match accepted.iter().find(|option| {
            let first = option.split(' ').next();
            match first {
                Some("<path>") => is_path(word),
                Some(GO_PATH) => *word == "." || is_path(word),
                Some(GO_PACKAGES) => is_go_packages(word),
                _ => first == Some(*word),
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
    !word.is_empty() && !word.starts_with('-') && !escapes(word)
}

/// Whether a word names packages below the root of the repository: `.`, `./calc`, `./...` or
/// `./calc/...`. The name of a module could be code from somewhere else.
fn is_go_packages(word: &str) -> bool {
    if word == "." || word == "./..." {
        return true;
    }
    word.strip_prefix("./").is_some_and(|path| {
        let path = path.strip_suffix("/...").unwrap_or(path);
        is_path(path) && !path.contains("...")
    })
}

/// Whether a command is a `go test` whose words change neither the tests that run nor the code that
/// is built. The verifier adds `-json` and `-count=1` itself.
fn is_go_test(cmd: &[String]) -> bool {
    let words: Vec<&str> = cmd.iter().map(String::as_str).collect();
    words.strip_prefix(&["go", "test"]).is_some_and(|words| {
        words
            .iter()
            .all(|word| matches!(*word, "-v" | "-race" | "-count=1") || is_go_packages(word))
    })
}

/// A program that runs tests, and whose result the verifier can read test by test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TestRunner {
    Cargo,
    Php(Php),
    Go,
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
    if is_go_test(cmd) {
        return Some(TestRunner::Go);
    }
    let mut words = cmd.iter().map(String::as_str);
    let first = words.next()?;
    let program = match first {
        "vendor/bin/pest" => Php::Pest,
        "vendor/bin/phpunit" => Php::PhpUnit,
        _ => return None,
    };
    words.all(is_path).then_some(TestRunner::Php(program))
}

/// Whether a command runs a program from `vendor/`.
#[must_use]
pub fn needs_vendor(cmd: &[String]) -> bool {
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
