//! The commands of a task: what they need, how each one ran, and what that says about the
//! candidate.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::json;

use crate::command::{Scrubber, run_command};
use crate::finding::{Expected, Finding, classify, decide};
use crate::php::{Counts, prepare, read_report};
use crate::protected::test_functions;
use crate::runner::{TestRunner, report_options, test_runner};
use crate::{Kind, Outcome, Request, Run, Task, Verdict};

/// The protected tests at the frozen base.
struct Tests {
    /// The names of the Rust tests.
    names: Vec<String>,
    /// The number of cases of the PHP tests, for each program and class.
    counts: Counts,
}

/// Run every command of the task in the workspace, also after one that failed, and decide.
/// This is the first moment at which code of the candidate runs.
pub(crate) fn verify_commands(request: &Request<'_>, workspace: &Path, mut run: Run) -> Verdict {
    let names = match test_functions(request) {
        Ok(names) => names,
        Err(error) => {
            return run.finish(
                Outcome::NotRun,
                "protected_tests",
                vec![format!("tests_not_listed: {error}")],
            );
        }
    };
    let scrub = Scrubber::new(request.scratch, workspace);
    let counts = match prepare(request, workspace, &scrub, &mut run) {
        Ok(counts) => counts,
        Err((check, blocker)) => return run.finish(Outcome::NotRun, check, vec![blocker]),
    };
    let tests = Tests { names, counts };
    let findings = run_commands(request, workspace, &tests, &scrub, &mut run);
    let (outcome, blockers) = decide(&findings);
    if outcome == Outcome::Pass {
        run.pass(
            "commands",
            json!({"commands": request.task.verification.len(), "protected_tests_confirmed": confirmed(request.task, &tests)}),
        );
    }
    run.finish(outcome, "commands", blockers)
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
            Some(TestRunner::Cargo) => Expected::Names(&tests.names),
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

/// The confirmed tests: the Rust tests by name, the PHP classes with their number of cases.
fn confirmed(task: &Task, tests: &Tests) -> Vec<String> {
    let mut confirmed = BTreeSet::new();
    if task
        .verification
        .iter()
        .any(|command| matches!(test_runner(&command.cmd), Some(TestRunner::Cargo)))
    {
        for name in &tests.names {
            confirmed.insert(name.clone());
        }
    }
    for numbers in tests.counts.values() {
        for (class, number) in numbers {
            confirmed.insert(format!("{class} ({number})"));
        }
    }
    confirmed.into_iter().collect()
}

#[cfg(test)]
mod tests;
