//! The tests of the frozen base, as Pest or PHPUnit lists them.

use std::collections::BTreeMap;
use std::path::Path;

use crate::Kind;
use crate::VerificationCommand;
use crate::cases::listed;
use crate::command::{Scrubber, run_command};
use crate::finding::{Expected, Finding, classify};
use crate::runner::{Php, list_options};
use serde_json::Value;

/// The number of cases of each class in `files`, as the program of `command` lists them in the
/// checkout `base`. Or the blocker that says why there is no such list.
pub(crate) fn list_cases(
    base: &Path,
    scratch: &Path,
    command: &VerificationCommand,
    program: Php,
    files: &[String],
    scrub: &Scrubber,
) -> Result<BTreeMap<String, usize>, String> {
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
                Ok(map) => return Ok(map),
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
