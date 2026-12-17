//! The tests of the frozen base, as Pest or PHPUnit lists them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::Kind;
use crate::VerificationCommand;
use crate::cases::listed_classes;
use crate::classes::{Found, Loaded, compare, read, report_numbers};
use crate::command::{Scrubber, run_command};
use crate::contain::Containment;
use crate::finding::{Expected, Finding, classify};
use crate::runner::{Php, list_options};
use serde_json::{Value, json};

/// What a program says about the tests in some files of the frozen base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listing {
    /// The number of cases of each class, with the names that the report of the program has.
    pub numbers: BTreeMap<String, usize>,
    /// What became of the test classes in the files, or why nobody knows.
    pub found: Result<Found, String>,
}

/// The script that Pest or PHPUnit loads first, to write down which test classes it has loaded.
const SCRIPT: &str = include_str!("listing/classes.php");

/// The first line of a program that the verifier can start with `php` and a setting.
const FIRST_LINE: &str = "#!/usr/bin/env php";

/// What the program of `command` says about `files` in the checkout `base`. Or the blocker that
/// says why there is no list.
pub(crate) fn list_cases(
    base: &Path,
    scratch: &Path,
    command: &VerificationCommand,
    program: Php,
    files: &[String],
    scrub: &Scrubber,
    contain: &Containment,
) -> Result<Listing, String> {
    let word = command.cmd.first().map(|s| s.as_str()).unwrap_or("");
    let list_file = scratch.join(format!("{}.xml", word.replace('/', "-")));
    let script = scratch.join(format!("{}.php", word.replace('/', "-")));
    let opts = list_options(program, list_file.to_str().unwrap_or(""));

    let run_cmd = VerificationCommand {
        cmd: std::iter::once(word.to_owned())
            .chain(files.iter().cloned())
            .collect(),
        timeout_s: command.timeout_s,
        kind: Kind::Test,
    };
    let record = match start(base, scratch, &run_cmd, &opts, &script, scrub, contain) {
        Ok(record) => record,
        Err(error) => json!({"error": error}),
    };

    let reason = match classify(&run_cmd, &record, b"", &Expected::Unreadable) {
        Finding::Unavailable(why) | Finding::Blocked(why) => why,
        _ => {
            let list = std::fs::read(&list_file).unwrap_or_default();
            match listed_classes(&list) {
                Ok(listed) => {
                    return Ok(Listing {
                        numbers: report_numbers(&listed, program),
                        found: loaded(&script, base, files)
                            .and_then(|loaded| compare(&listed, &loaded, files, program)),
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

/// Start the program of `run` once, as its first line says, with the script before anything else.
/// Gives the record of the run, or why the program cannot be started like this.
fn start(
    base: &Path,
    scratch: &Path,
    run: &VerificationCommand,
    options: &[String],
    script: &Path,
    scrub: &Scrubber,
    contain: &Containment,
) -> Result<Value, String> {
    let word = run.cmd.first().map(|s| s.as_str()).unwrap_or("");
    let bytes = std::fs::read(base.join(word)).map_err(|error| error.to_string())?;
    let first = bytes.split(|byte| *byte == b'\n').next().unwrap_or(&[]);
    if first != FIRST_LINE.as_bytes() {
        return Err(format!("its first line is not `{FIRST_LINE}`"));
    }
    std::fs::write(script, SCRIPT).map_err(|error| error.to_string())?;
    let mut command = run.clone();
    command.cmd[0] = "/usr/bin/env".to_owned();
    let mut added = vec![
        format!("HOME={}", scratch.join("home").display()),
        "php".to_owned(),
        format!(
            "-d auto_prepend_file={}",
            ini_text(script.to_str().unwrap_or(""))
        ),
        word.to_owned(),
    ];
    added.extend(options.iter().cloned());
    Ok(run_command(base, scratch, &command, &added, scrub, contain).record)
}

/// `text` as a quoted value, as PHP reads it after `-d name=`. There `;`, `"` and `${...}` mean
/// something.
fn ini_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' | '"' | '$' => {
                escaped.push('\\');
                escaped.push(character);
            }
            other => escaped.push(other),
        }
    }
    format!("\"{escaped}\"")
}

/// The classes that the script wrote next to itself. A file is written as in `files` when it is
/// one of them.
fn loaded(script: &Path, base: &Path, files: &[String]) -> Result<Vec<Loaded>, String> {
    let mut answer_file = script.as_os_str().to_owned();
    answer_file.push(".json");
    let answer = std::fs::read(&answer_file).unwrap_or_default();
    let loaded = read(&answer)?;
    let mut known: BTreeMap<PathBuf, &String> = BTreeMap::new();
    for file in files {
        if let Ok(canonical) = base.join(file).canonicalize() {
            known.insert(canonical, file);
        }
    }
    let mut found = Vec::with_capacity(loaded.len());
    for class in loaded {
        let file = Path::new(&class.file)
            .canonicalize()
            .ok()
            .and_then(|canonical| known.get(&canonical).map(|file| (*file).clone()))
            .unwrap_or_else(|| class.file.clone());
        found.push(Loaded {
            class: class.class,
            file,
            tests: class.tests,
        });
    }
    Ok(found)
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
