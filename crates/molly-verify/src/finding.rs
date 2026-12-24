//! What the output of a verification command says about the candidate.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::cases::{Case, confirm_cases};
use crate::ran::Ran;
use crate::{Kind, Outcome, VerificationCommand};

/// What one command's result says about the candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Finding {
    /// Every protected test was reported as run and ok.
    Confirmed,
    /// A gate exited 0, which says nothing about the tests.
    GatePassed,
    /// The command never ran, or the sandbox kept it from a connection that its tests need. Either
    /// says nothing about the candidate.
    Unavailable(String),
    /// The candidate did not pass this command.
    Blocked(String),
    /// The command exited 0, and nobody confirmed the tests.
    Review(String),
}

/// The protected tests that a command has to confirm, and where it says what became of them.
pub(crate) enum Expected<'a> {
    /// Nobody can read what became of each test.
    Unreadable,
    /// What became of the tests in each Rust file that has any, or why nobody knows it.
    Files(Result<BTreeMap<String, Ran>, String>),
    /// The number of cases of each class, and the cases in the report of Pest or PHPUnit.
    Cases(&'a BTreeMap<String, usize>, Result<Vec<Case>, String>),
}

/// What the result of one command says about the candidate.
pub(crate) fn classify(
    command: &VerificationCommand,
    record: &Value,
    stdout: &[u8],
    expected: &Expected<'_>,
) -> Finding {
    let name = command.cmd.join(" ");

    if let Some(error) = record["error"].as_str() {
        return Finding::Unavailable(format!("command_unavailable: {name} ({error})"));
    }
    if let Some(error) = record["resource_watchdog_error"].as_str() {
        return Finding::Unavailable(format!(
            "isolation_unavailable: {name} (the resource watchdog failed: {error})"
        ));
    }
    if let Some(limit) = record["resource_limit_exceeded"]["limit"].as_str() {
        let maximum = &record["resource_limit_exceeded"]["maximum"];
        let observed = &record["resource_limit_exceeded"]["observed"];
        let unit = record["resource_limit_exceeded"]["unit"]
            .as_str()
            .unwrap_or("units");
        return Finding::Blocked(format!(
            "resource_limit_exceeded: {name} exceeded {limit} (maximum {maximum} {unit}, observed {observed} {unit})"
        ));
    }
    // Nobody knows then whether a process of the sandbox is still running.
    if let Some(error) = record["sweep"]["error"].as_str() {
        return Finding::Unavailable(format!("isolation_unavailable: {name} ({error})"));
    }
    if let Some(left) = record["sweep"]["left_running"]
        .as_u64()
        .filter(|left| *left > 0)
    {
        return Finding::Blocked(format!(
            "process_escaped_sandbox: {name} ({} of its sandbox still running after the sweep)",
            processes(left)
        ));
    }
    if record["timed_out"] == true {
        return Finding::Blocked(format!("timeout: {name}"));
    }
    if record["escaped_group"] == true {
        let killed = record["sweep"]["killed_outside_group"]
            .as_u64()
            .unwrap_or(0);
        let why = if killed > 0 {
            format!(
                "{} left the process group and had to be killed after the command",
                processes(killed)
            )
        } else {
            "output was still held open after the group was killed".to_owned()
        };
        return Finding::Blocked(format!("process_escaped_group: {name} ({why})"));
    }
    if record["exit_code"].as_i64() != Some(0) {
        // The sandbox kept the tests from what they need, so they say nothing about the
        // candidate. An assertion that failed still does.
        if let Some(line) = record["network_denied"].as_str() {
            if !assertion_failed(expected) {
                return Finding::Unavailable(format!(
                    "infrastructure_unavailable: {name} could not connect because the macOS sandbox denies the network (exit {}; {line})",
                    exit(record)
                ));
            }
        }
        return Finding::Blocked(failed(&name, record, expected));
    }
    if command.kind == Kind::Gate {
        return Finding::GatePassed;
    }
    confirm(&name, stdout, expected)
}

/// "1 process" or "2 processes".
fn processes(count: u64) -> String {
    if count == 1 {
        "1 process".to_owned()
    } else {
        format!("{count} processes")
    }
}

/// The exit code of a command, or `none` when a signal ended it.
fn exit(record: &Value) -> String {
    match record["exit_code"].as_i64() {
        Some(exit) => exit.to_string(),
        None => "none".to_owned(),
    }
}

/// Whether the report of Pest or PHPUnit has a case whose assertion failed. An error, such as an
/// exception about a connection, is no failed assertion.
fn assertion_failed(expected: &Expected<'_>) -> bool {
    match expected {
        Expected::Cases(_, Ok(cases)) => cases
            .iter()
            .any(|case| case.problem.as_deref() == Some("failure")),
        _ => false,
    }
}

/// The blocker about a command that did not exit 0, with the tests that failed.
fn failed(name: &str, record: &Value, expected: &Expected<'_>) -> String {
    let mut message = format!("command_failed: {name} (exit {})", exit(record));
    let names = match expected {
        Expected::Cases(_, Ok(cases)) => crate::cases::failing(cases),
        _ => failing_tests(record["stdout_tail"].as_str().unwrap_or_default()).join(", "),
    };
    if !names.is_empty() {
        message.push_str("; failing tests: ");
        message.push_str(&names);
    }
    message
}

fn confirm(name: &str, stdout: &[u8], expected: &Expected<'_>) -> Finding {
    // The command exited 0, which is not enough, because `std::process::exit(0)` in the
    // candidate also exits 0.
    let nothing_expected = match expected {
        Expected::Unreadable => false,
        Expected::Files(Ok(files)) => files.is_empty(),
        Expected::Files(Err(_)) => false,
        Expected::Cases(numbers, _) => numbers.is_empty(),
    };
    if nothing_expected {
        return Finding::Review(format!("no_protected_tests_identified: {name}"));
    }
    match expected {
        Expected::Unreadable => Finding::Review(format!(
            "test_run_unconfirmed: {name} exited 0; the verifier reads the result of each test only from cargo test, and from vendor/bin/pest and vendor/bin/phpunit with nothing but paths"
        )),
        Expected::Files(Err(reason)) => Finding::Review(format!(
            "tests_unknown: {name} exited 0, and nobody knows which tests ran: {reason}"
        )),
        Expected::Files(Ok(files)) => confirm_files(name, files),
        Expected::Cases(numbers, report) => {
            let stdout = String::from_utf8_lossy(stdout);
            confirm_cases(name, &stdout, report, numbers)
        }
    }
}

/// What the tests in these files say about the candidate. One that did not run is worse than one
/// that nobody knows about.
fn confirm_files(name: &str, files: &BTreeMap<String, Ran>) -> Finding {
    let mut not_confirmed: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for (file, ran) in files {
        match ran {
            Ran::Not(names) => {
                for test_name in names {
                    not_confirmed.push(test_name.clone());
                }
                if names.is_empty() {
                    not_confirmed.push(file.clone());
                }
            }
            Ran::Nowhere => not_confirmed.push(file.clone()),
            Ran::Unknown(reason) => unknown.push(format!("{file} ({reason})")),
            Ran::Passed(_) => {}
        }
    }
    not_confirmed.sort();
    not_confirmed.dedup();
    if !not_confirmed.is_empty() {
        return Finding::Blocked(format!(
            "tests_not_confirmed: {name} exited 0 but did not report these protected tests as ok: {}",
            not_confirmed.join(", ")
        ));
    }
    if !unknown.is_empty() {
        return Finding::Review(format!(
            "tests_unknown: {name} exited 0, and nobody knows whether all protected tests ran: {}",
            unknown.join(", ")
        ));
    }
    Finding::Confirmed
}

/// The outcome of all commands with its blockers: the worst kind of finding decides. A PASS
/// needs a command that confirmed the tests.
pub(crate) fn decide(findings: &[Finding]) -> (Outcome, Vec<String>) {
    let mut unavailable: Vec<String> = Vec::new();
    let mut blocked: Vec<String> = Vec::new();
    let mut review: Vec<String> = Vec::new();

    for finding in findings {
        match finding {
            Finding::Confirmed | Finding::GatePassed => {}
            Finding::Unavailable(text) => unavailable.push(text.clone()),
            Finding::Blocked(text) => blocked.push(text.clone()),
            Finding::Review(text) => review.push(text.clone()),
        }
    }

    if findings.is_empty() {
        return (Outcome::NotRun, vec!["no_verification_commands".to_owned()]);
    }
    if !unavailable.is_empty() {
        return (Outcome::NotRun, unavailable);
    }
    if !blocked.is_empty() {
        return (Outcome::Fail, blocked);
    }
    if !review.is_empty() {
        return (Outcome::ReviewRequired, review);
    }
    if !findings.contains(&Finding::Confirmed) {
        return (
            Outcome::ReviewRequired,
            vec![
                "no_test_command: every command is a gate, so no command ran the tests".to_owned(),
            ],
        );
    }
    (Outcome::Pass, Vec::new())
}

/// Test names from cargo's `test <name> ... FAILED` lines.
pub(crate) fn failing_tests(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|line| {
            line.strip_prefix("test ")
                .and_then(|rest| rest.strip_suffix(" ... FAILED"))
                .map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests;
