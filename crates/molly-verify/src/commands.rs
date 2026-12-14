//! The commands of a task: what they need, how each one ran, and what that says about the
//! candidate.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::command::{Scrubber, run_command};
use crate::finding::{Expected, Finding, classify, decide};
use crate::php::{Counts, prepare, read_report};
use crate::protected::{Functions, base_files, test_functions};
use crate::required::{not_run, required, runs};
use crate::runner::{TestRunner, report_options, test_runner};
use crate::{Kind, Outcome, Request, Run, Task, Verdict};

/// The tests that have to run, at the frozen base.
struct Tests {
    /// The `.rs` and `.php` files that they are in.
    files: Vec<String>,
    /// The names of the tests in each `.rs` file that has any.
    functions: Functions,
    /// The number of cases of the PHP tests, for each program and class.
    counts: Counts,
}

/// Run every command of the task in the workspace, also after one that failed, and decide.
/// This is the first moment at which code of the candidate runs.
pub(crate) fn verify_commands(request: &Request<'_>, workspace: &Path, mut run: Run) -> Verdict {
    let (files, functions) = match tests_to_run(request) {
        Ok(tests) => tests,
        Err(blockers) => return run.finish(Outcome::NotRun, "protected_tests", blockers),
    };
    let scrub = Scrubber::new(request.scratch, workspace);
    let counts = match prepare(request, &files, workspace, &scrub, &mut run) {
        Ok(counts) => counts,
        Err((check, blocker)) => return run.finish(Outcome::NotRun, check, vec![blocker]),
    };
    let tests = Tests {
        files,
        functions,
        counts,
    };
    let findings = run_commands(request, workspace, &tests, &scrub, &mut run);
    let (mut outcome, mut blockers) = decide(&findings);
    if outcome == Outcome::Pass {
        let left = not_run(request.task, &tests.files, &tests.functions);
        if left.is_empty() {
            run.pass("commands", confirmed(request.task, &tests));
        } else {
            outcome = Outcome::ReviewRequired;
            blockers = left;
        }
    }
    run.finish(outcome, "commands", blockers)
}

/// The files whose tests have to run, with the Rust tests in them, or why the task cannot be
/// verified.
fn tests_to_run(request: &Request<'_>) -> Result<(Vec<String>, Functions), Vec<String>> {
    let base = match base_files(request.repo, request.frozen_base) {
        Ok(base) => base,
        Err(error) => return Err(vec![format!("tests_not_listed: {error}")]),
    };
    let required = required(
        &request.task.protected,
        request.task.required_tests.as_deref(),
        &base,
    );
    if !required.blockers.is_empty() {
        return Err(required.blockers);
    }
    let functions = match test_functions(request, &required.files) {
        Ok(functions) => functions,
        Err(error) => return Err(vec![format!("tests_not_listed: {error}")]),
    };
    Ok((required.files, functions))
}

/// What each command says about the candidate, in the order of the task.
fn run_commands(
    request: &Request<'_>,
    workspace: &Path,
    tests: &Tests,
    scrub: &Scrubber,
    run: &mut Run,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let names = names(&tests.functions);
    for (number, command) in request.task.verification.iter().enumerate() {
        let report = request.scratch.join(format!("report-{number}.xml"));
        let runner = test_runner(&command.cmd);
        let added = if matches!(runner, Some(TestRunner::Php(_))) {
            report_options(&report.to_string_lossy())
        } else {
            Vec::new()
        };
        let (mut record, stdout) = run_command(workspace, request.scratch, command, &added, scrub);
        if command.kind == Kind::Gate {
            record["kind"] = json!("gate");
        }
        let expected = match runner {
            None => Expected::Unreadable,
            Some(TestRunner::Cargo) => Expected::Names(&names),
            Some(TestRunner::Php(_)) => {
                match command.cmd.first().and_then(|word| tests.counts.get(word)) {
                    Some(numbers) => Expected::Cases(numbers, read_report(&report, scrub)),
                    None => Expected::Names(&[]),
                }
            }
        };
        findings.push(classify(command, &record, &stdout, &expected));
        run.commands.push(record);
    }
    findings
}

/// The names of the Rust tests of all files, sorted and each once.
fn names(functions: &Functions) -> Vec<String> {
    let names: BTreeSet<&String> = functions.values().flatten().collect();
    names.into_iter().cloned().collect()
}

/// What the commands of a PASS confirmed: the files, and the tests in them. A Rust test has its
/// name, a PHP class its name and its number of cases.
fn confirmed(task: &Task, tests: &Tests) -> Value {
    let mut files = BTreeSet::new();
    if runs(task, ".rs") {
        for key in tests.functions.keys() {
            files.insert(key);
        }
    }
    if !tests.counts.is_empty() {
        for file in &tests.files {
            if file.ends_with(".php") {
                files.insert(file);
            }
        }
    }
    let mut confirmed = BTreeSet::new();
    if runs(task, ".rs") {
        confirmed.extend(names(&tests.functions));
    }
    for numbers in tests.counts.values() {
        for (class, number) in numbers {
            confirmed.insert(format!("{class} ({number})"));
        }
    }
    json!({
        "commands": task.verification.len(),
        "files": files,
        "protected_tests_confirmed": confirmed,
    })
}

#[cfg(test)]
mod tests;
