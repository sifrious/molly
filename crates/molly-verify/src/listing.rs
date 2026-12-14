//! The tests of the frozen base, as Pest or PHPUnit lists them.

use std::collections::BTreeMap;
use std::path::Path;

use crate::Kind;
use crate::VerificationCommand;
use crate::cases::listed;
use crate::classes::Found;
use crate::command::{Scrubber, run_command};
use crate::finding::{Expected, Finding, classify};
use crate::runner::{Php, list_options};
use serde_json::Value;

/// What a program says about the tests in some files of the frozen base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listing {
    /// The number of cases of each class, with the names that the report of the program has.
    pub numbers: BTreeMap<String, usize>,
    /// What became of the test classes in the files, or why nobody knows.
    pub found: Result<Found, String>,
}

/// What the program of `command` says about `files` in the checkout `base`. Or the blocker that
/// says why there is no list.
pub(crate) fn list_cases(
    base: &Path,
    scratch: &Path,
    command: &VerificationCommand,
    program: Php,
    files: &[String],
    scrub: &Scrubber,
) -> Result<Listing, String> {
    let word = command.cmd.first().map(|s| s.as_str()).unwrap_or("");
    let list_file = scratch.join(format!("{}.xml", word.replace('/', "-")));
    let opts = list_options(program, list_file.to_str().unwrap_or(""));

    let run_cmd = VerificationCommand {
        cmd: std::iter::once(word.to_owned())
            .chain(files.iter().cloned())
            .collect(),
        timeout_s: command.timeout_s,
        kind: Kind::Test,
    };
    let record = run_command(base, scratch, &run_cmd, &opts, scrub).record;

    let reason = match classify(&run_cmd, &record, b"", &Expected::Unreadable) {
        Finding::Unavailable(why) | Finding::Blocked(why) => why,
        _ => {
            let list = std::fs::read(&list_file).unwrap_or_default();
            match listed(&list, program) {
                Ok(numbers) => {
                    return Ok(Listing {
                        numbers,
                        found: Err(String::new()),
                    });
                }
                Err(error) => format!("its list cannot be used: {error}"),
            }
        }
    };

    let end = end_of_output(&record);
    Err(format!(
        "tests_not_listed: {reason}. To count the protected tests, {word} has to know --list-tests-xml and --all: PHPUnit 12.5 or later, or Pest 4 or later. The end of its output:\n{end}"
    ))
}

fn end_of_output(record: &Value) -> String {
    let text = format!(
        "{}\n{}",
        record["stdout_tail"].as_str().unwrap_or_default(),
        record["stderr_tail"].as_str().unwrap_or_default(),
    );
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    let start = lines.len().saturating_sub(12);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests;
