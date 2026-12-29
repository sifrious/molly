//! The commands of a task: what they need, how each one ran, and what that says about the
//! candidate.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value, json};

use crate::cargo::{Roots, roots, run_cargo_test};
use crate::cases::Case;
use crate::command::{Output, Scrubber, run_command};
use crate::contain::Containment;
use crate::finding::{Expected, Finding, classify, decide};
use crate::listing::Listing;
use crate::php::{Listings, prepare, read_report};
use crate::protected::{Sources, base_files, changed, digests, protected_files, rust_sources};
use crate::ran::{Program, Ran, chosen, doubt, ran};
use crate::required::{has_to_run, not_run, required};
use crate::runner::{TestRunner, go, report_options, test_runner};
use crate::{Kind, Outcome, Request, Run, Task, Verdict, VerificationCommand};

/// The tests that have to run, at the frozen base.
struct Tests {
    /// The `.rs`, `.php` and `_test.go` files that they are in.
    files: Vec<String>,
    /// The text of each `.rs` file.
    sources: Sources,
    /// What each PHP program says about the PHP tests.
    listings: Listings,
    /// The names of the tests in each Go file, and what each `go test` of the task has to confirm.
    go: BTreeMap<String, Vec<String>>,
    plans: go::Plans,
    /// The protected files at the frozen base, and for Go the files of its modules. No command may
    /// change them.
    protected: Vec<String>,
}

/// The names of the Rust tests that passed, for each file.
type Passed = BTreeMap<String, Vec<String>>;

/// Run every command of the task in the workspace and in `contain`, also after one that failed,
/// and decide. This is the first moment at which code of the candidate runs.
/// The packages of PHP come from `vendor`.
pub(crate) fn verify_commands(
    request: &Request<'_>,
    vendor: &Path,
    workspace: &Path,
    contain: &Containment,
    mut run: Run,
) -> Verdict {
    let (files, sources, protected) = match tests_to_run(request) {
        Ok(tests) => tests,
        Err(blockers) => return run.finish(Outcome::NotRun, "protected_tests", blockers),
    };
    let go = match go::declared(request, &files) {
        Ok(go) => go,
        Err(error) => {
            let blockers = vec![format!("tests_not_listed: {error}")];
            return run.finish(Outcome::NotRun, "protected_tests", blockers);
        }
    };
    let go_changes = match go::changes(request, workspace) {
        Ok(changes) => changes,
        Err(error) => {
            let blockers = vec![format!("changes_not_read: {error}")];
            return run.finish(Outcome::NotRun, "output_forgery", blockers);
        }
    };
    let scrub = Scrubber::new(request.scratch, workspace);
    let listings = match prepare(
        request, vendor, &files, workspace, &scrub, contain, &mut run,
    ) {
        Ok(listings) => listings,
        Err((check, blocker)) => return run.finish(Outcome::NotRun, check, vec![blocker]),
    };
    let plans = go::plans(request, workspace, &go, &scrub, contain);
    let tests = Tests {
        files,
        sources,
        listings,
        go,
        plans,
        protected,
    };
    let (findings, passed) = run_commands(request, workspace, &tests, &scrub, contain, &mut run);
    let (outcome, blockers) =
        with_questions(decide(&findings), questions(request.task, &tests, &passed));
    if outcome == Outcome::Pass {
        run.pass("commands", confirmed(request.task, &tests, &passed));
        // The candidate ran inside the test programs: a line of it that could print their
        // pass, or end them early, goes to a person.
        let mut suspects = crate::forgery::suspects(request.diff);
        suspects.extend(go::suspects(&go_changes));
        if !suspects.is_empty() {
            return run.finish(Outcome::ReviewRequired, "output_forgery", suspects);
        }
    }
    run.finish(outcome, "commands", blockers)
}

/// The files whose tests have to run, with the text of the Rust files, and the protected
/// files, or why the task cannot be verified.
fn tests_to_run(request: &Request<'_>) -> Result<(Vec<String>, Sources, Vec<String>), Vec<String>> {
    let not_listed = |error: String| vec![format!("tests_not_listed: {error}")];
    let base = base_files(request.repo, request.frozen_base).map_err(not_listed)?;
    let required = required(
        &request.task.protected,
        request.task.required_tests.as_deref(),
        &base,
    );
    if !required.blockers.is_empty() {
        return Err(required.blockers);
    }
    let sources = rust_sources(request, &required.files).map_err(not_listed)?;
    let mut protected = protected_files(request).map_err(not_listed)?;
    if request
        .task
        .verification
        .iter()
        .any(|command| go::is_go(&command.cmd))
    {
        protected.extend(go::module_files(&base));
        protected.sort();
        protected.dedup();
    }
    Ok((required.files, sources, protected))
}

/// What each command says about the candidate, in the order of the task, and the Rust tests that
/// passed, for each file. A command that changed a protected file makes the candidate fail.
fn run_commands(
    request: &Request<'_>,
    workspace: &Path,
    tests: &Tests,
    scrub: &Scrubber,
    contain: &Containment,
    run: &mut Run,
) -> (Vec<Finding>, Passed) {
    let mut findings = Vec::new();
    let mut passed = Passed::new();
    let mut before = digests(workspace, &tests.protected);
    let roots = roots(request, workspace, scrub, contain);
    for (number, command) in request.task.verification.iter().enumerate() {
        let (mut output, expected) = run_one(
            request, workspace, tests, &roots, scrub, contain, number, command,
        );
        if command.kind == Kind::Gate {
            output.record["kind"] = json!("gate");
        }
        if let Some((started, finished)) = output.times.as_ref().filter(|_| run.times) {
            output.record["started_at"] = json!(started);
            output.record["finished_at"] = json!(finished);
        }
        findings.push(
            match go::not_formatted(command, &output).filter(|_| command.kind == Kind::Gate) {
                Some(blocker) => Finding::Blocked(blocker),
                None => classify(command, &output.record, &output.stdout, &expected),
            },
        );
        let after = digests(workspace, &tests.protected);
        findings.extend(changed_by(command, &changed(&before, &after)));
        before = after;
        run.commands.push(output.record);
        let Expected::Files(Ok(files)) = expected else {
            continue;
        };
        for (file, answer) in files {
            let entry = passed.entry(file).or_default();
            if let Ran::Passed(names) = answer {
                entry.extend(names);
            }
        }
    }
    (findings, passed)
}

/// What it says about the candidate that a command changed these protected files: they have to
/// stay as they are in the frozen base. `None` when it changed none.
fn changed_by(command: &VerificationCommand, files: &[String]) -> Option<Finding> {
    if files.is_empty() {
        return None;
    }
    let words = command.cmd.join(" ");
    let listed = files.join(", ");
    Some(Finding::Blocked(format!(
        "protected_changed: {words} changed {listed}"
    )))
}

/// Run one command of the task, with what its tests have to say.
// Each argument is one thing that the command needs. A struct for them would only carry them here.
#[allow(clippy::too_many_arguments)]
fn run_one<'a>(
    request: &Request<'_>,
    workspace: &Path,
    tests: &'a Tests,
    roots: &Roots,
    scrub: &Scrubber,
    contain: &Containment,
    number: usize,
    command: &VerificationCommand,
) -> (Output, Expected<'a>) {
    match test_runner(&command.cmd) {
        None => {
            let output = go::vet_unavailable(command, &tests.plans).unwrap_or_else(|| {
                run_command(workspace, request.scratch, command, &[], scrub, contain)
            });
            (output, Expected::Unreadable)
        }
        Some(TestRunner::Cargo) => {
            let (output, programs) =
                run_cargo_test(request, workspace, command, roots, scrub, contain);
            (
                output,
                Expected::Files(
                    programs.map(|programs| {
                        became(request.task, &tests.sources, &programs, &command.cmd)
                    }),
                ),
            )
        }
        Some(TestRunner::Go) => {
            let Some(plan) = tests.plans.get(&number) else {
                unreachable!("every go test has a plan");
            };
            let (output, cases) =
                go::run_go_test(request, workspace, command, plan, scrub, contain);
            (output, Expected::Cases(&plan.numbers, cases))
        }
        Some(TestRunner::Php(_)) => {
            let report = request.scratch.join(format!("report-{number}.xml"));
            let added = report_options(&report.to_string_lossy());
            let mut output =
                run_command(workspace, request.scratch, command, &added, scrub, contain);
            let listing = command
                .cmd
                .first()
                .and_then(|word| tests.listings.get(word));
            let cases = read_report(&report, scrub);
            if let Ok(cases) = &cases {
                output.record["cases"] = with_files(cases, listing);
            }
            let expected = match listing {
                Some(listing) => Expected::Cases(&listing.numbers, cases),
                None => Expected::Files(Ok(BTreeMap::new())),
            };
            (output, expected)
        }
    }
}

/// The cases of a report, each with the file of its class when the listing knows it.
fn with_files(cases: &[Case], listing: Option<&Listing>) -> Value {
    let classes = listing.and_then(|listing| listing.found.as_ref().ok());
    cases
        .iter()
        .map(|case| {
            let mut value = case.to_json();
            value["file"] = json!(classes.and_then(|found| found.classes.get(&case.class)));
            value
        })
        .collect()
}

/// What became of the tests in each Rust file, in the programs of one command. A file without a
/// test that anybody can see is not in the answer.
fn became(
    task: &Task,
    sources: &Sources,
    programs: &[Program],
    cmd: &[String],
) -> BTreeMap<String, Ran> {
    let words = chosen(cmd);
    let mut answer = BTreeMap::new();
    for (file, source) in sources {
        let has_to_run = has_to_run(&task.protected, task.required_tests.as_deref(), file);
        let r = ran(file, programs, words.as_deref());
        if let Some(d) = doubt(r, source, has_to_run) {
            answer.insert(file.clone(), d);
        }
    }
    answer
}

/// What a person has to look at, when every command passed: the test classes the programs say
/// nothing about, and the files that no command ran a test in.
fn questions(task: &Task, tests: &Tests, passed: &Passed) -> Vec<String> {
    let mut answer = Vec::new();
    for (word, listing) in &tests.listings {
        answer.extend(crate::classes::question(word, &listing.found));
    }
    let mut with_a_test: BTreeSet<&str> = passed.keys().map(String::as_str).collect();
    let php_files: Vec<&str> = tests
        .files
        .iter()
        .filter(|file| file.ends_with(".php"))
        .map(String::as_str)
        .collect();
    for listing in tests.listings.values() {
        match &listing.found {
            Ok(found) => with_a_test.extend(found.files.iter().map(String::as_str)),
            Err(_) => with_a_test.extend(php_files.iter().copied()),
        }
    }
    for plan in tests.plans.values() {
        with_a_test.extend(plan.numbers.keys().map(String::as_str));
    }
    answer.extend(not_run(task, &tests.files, &with_a_test));
    answer.extend(go::questions(&tests.plans, &tests.go));
    answer
}

/// The verdict about commands that leave these questions to a person: a PASS with questions
/// becomes REVIEW_REQUIRED, and the questions are its blockers.
fn with_questions(
    verdict: (Outcome, Vec<String>),
    questions: Vec<String>,
) -> (Outcome, Vec<String>) {
    let (outcome, blockers) = verdict;
    if outcome == Outcome::Pass && !questions.is_empty() {
        (Outcome::ReviewRequired, questions)
    } else {
        (outcome, blockers)
    }
}

/// What the commands of a PASS confirmed: the files, and the tests in them. A Rust test has its
/// name, a PHP class its name and its number of cases.
fn confirmed(task: &Task, tests: &Tests, passed: &Passed) -> Value {
    let mut files = BTreeSet::new();
    let mut confirmed = BTreeSet::new();
    files.extend(passed.keys().cloned());
    confirmed.extend(passed.values().flatten().cloned());
    for listing in tests.listings.values() {
        if let Ok(found) = &listing.found {
            files.extend(found.files.iter().cloned());
        }
        for (class, number) in &listing.numbers {
            confirmed.insert(format!("{class} ({number})"));
        }
    }
    let (go_files, go_tests) = go::confirmed(&tests.plans);
    files.extend(go_files);
    confirmed.extend(go_tests);
    json!({
        "commands": task.verification.len(),
        "files": files,
        "protected_tests_confirmed": confirmed,
    })
}

#[cfg(test)]
mod tests;
