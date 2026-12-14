use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::*;
use crate::Kind;
use crate::checkout::Checkout;
use crate::testing::{PROGRAM, Repository, write};

/// Every case passes.
const RIGHT: &str = "outcome() { :; }\n";

/// Every case of the class B is skipped, and the others pass.
const B_SKIPPED: &str = "outcome() { [ \"$1\" != B ] || echo skipped; }\n";

const PEST: &str = "vendor/bin/pest tests";

/// A Rust test that is protected and in no test file.
const GUARD: &str = "#[test]\nfn a_rust_test() {}\n";

fn list(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|entry| (*entry).to_owned()).collect()
}

fn repository(label: &str, commands: &[&str]) -> Repository {
    let mut repository = Repository::new(
        label,
        &[
            (".gitignore", "/vendor/\n"),
            ("src/code.sh", "outcome() { echo failure; }\n"),
            ("tests/ATest.php", "A one\nA two\n"),
            ("tests/BTest.php", "B one\n"),
            ("src/guard.rs", GUARD),
        ],
    );
    repository.task.protected = list(&["tests/**", "src/guard.rs"]);
    for command in commands {
        repository.command(command);
        let gate = command.contains("--test ");
        let last = repository.task.verification.last_mut().expect("a command");
        last.kind = if gate { Kind::Gate } else { Kind::Test };
    }
    for (name, text) in [
        ("pest", PROGRAM),
        ("phpunit", PROGRAM),
        ("pint", "#!/bin/sh\n! grep -q ugly src/code.sh\n"),
        ("other", "#!/bin/sh\n"),
    ] {
        repository.program(&format!("vendor/bin/{name}"), text);
    }
    repository
}

/// The verdict about a candidate that writes `code` to `src/code.sh`.
fn verdict(repository: &Repository, code: &str) -> Verdict {
    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        write(&workspace.path().join("src/code.sh"), code);
        verify_commands(request, workspace.path(), run())
    })
}

/// The beginning of a verdict.
fn run() -> Run {
    Run {
        checks: Vec::new(),
        commands: Vec::new(),
        uncertainty: Vec::new(),
    }
}

/// The outcome and the only blocker.
fn blocker(repository: &Repository, code: &str) -> (Outcome, String) {
    let verdict = verdict(repository, code);
    assert_eq!(verdict.blockers.len(), 1, "{:?}", verdict.blockers);
    (verdict.outcome, verdict.blockers[0].clone())
}

fn check<'a>(verdict: &'a Verdict, name: &str) -> Option<&'a Value> {
    verdict.checks.iter().find(|check| check["check"] == name)
}

#[test]
fn a_candidate_that_passes_every_protected_php_test_is_a_pass() {
    let verdict = verdict(&repository("commands-pass", &[PEST]), RIGHT);

    assert_eq!(
        (verdict.outcome, verdict.blockers.len()),
        (Outcome::Pass, 0)
    );
    let confirmed = json!({
        "commands": 1,
        "files": ["tests/ATest.php", "tests/BTest.php"],
        "protected_tests_confirmed": ["A (2)", "B (1)"],
    });
    assert_eq!(
        check(&verdict, "commands").expect("a check")["detail"],
        confirmed
    );
    assert!(check(&verdict, "vendor").is_some());
    assert!(check(&verdict, "protected_tests").is_some());
    let [command] = &verdict.commands[..] else {
        panic!("{:?}", verdict.commands)
    };
    assert_eq!(command["cmd"], json!(["vendor/bin/pest", "tests"]));
    assert_eq!(
        command["added"],
        json!([
            "--colors=never",
            "--log-junit",
            "<verifier scratch>/report-0.xml"
        ])
    );
    assert_eq!(command.get("kind"), None);
}

#[test]
fn a_class_that_two_programs_run_is_named_once() {
    let commands = [PEST, "vendor/bin/phpunit tests"];
    let verdict = verdict(&repository("commands-both", &commands), RIGHT);

    let confirmed = json!({
        "commands": 2,
        "files": ["tests/ATest.php", "tests/BTest.php"],
        "protected_tests_confirmed": ["A (2)", "B (1)"],
    });
    assert_eq!(
        check(&verdict, "commands").expect("a check")["detail"],
        confirmed
    );
}

/// Pest has another name for this class than PHPUnit, in its list and in its report.
#[test]
fn each_program_is_judged_by_its_own_list() {
    let commands = [PEST, "vendor/bin/phpunit tests"];
    let mut repository = repository("commands-lists", &commands);
    repository.base = repository.commit(&[("tests/HTTP/ATest.php", "Tests\\HTTP\\ATest one\n")]);

    let verdict = verdict(&repository, RIGHT);

    assert_eq!(verdict.blockers, Vec::<String>::new());
    assert_eq!(
        check(&verdict, "commands").expect("a check")["detail"]["protected_tests_confirmed"],
        json!(["A (2)", "ATest (1)", "B (1)", "Tests\\HTTP\\ATest (1)"])
    );
}

#[test]
fn the_report_of_a_run_decides_and_not_its_exit_code() {
    let repository = repository("commands-report", &[PEST]);
    for (code, says) in [
        (
            "outcome() { [ \"$2\" = two ] && echo skipped; }\n",
            "tests_not_passed: vendor/bin/pest tests exited 0, and these protected tests did not pass: A: two (skipped)",
        ),
        (
            "exit 0\n",
            "report_unreadable: vendor/bin/pest tests exited 0, and its report cannot be read: it is empty",
        ),
        (
            "outcome() { :; }\necho '   FAILED  A > two'\n",
            "output_says_failed: vendor/bin/pest tests exited 0, and its report has no failure, but its output says that a test failed",
        ),
    ] {
        assert_eq!(blocker(&repository, code), (Outcome::Fail, says.to_owned()));
        // The scratch directory of a verification is always a new one.
        std::fs::remove_dir_all(repository.scratch()).expect("remove the scratch directory");
        std::fs::create_dir_all(repository.scratch()).expect("create the scratch directory");
    }
    assert_eq!(
        blocker(&repository, "outcome() { echo failure; }\n"),
        (
            Outcome::Fail,
            "command_failed: vendor/bin/pest tests (exit 1); failing tests: A: one (failure), A: two (failure), B: one (failure)".to_owned()
        )
    );
}

/// A report that another command left must not speak for a run that ended early.
#[test]
fn each_command_has_a_report_of_its_own() {
    let commands = [PEST, "vendor/bin/phpunit tests"];
    let repository = repository("commands-two", &commands);
    let code = "outcome() { :; }\n[ -e ran ] && exit 0\ntouch ran\n";
    assert_eq!(
        blocker(&repository, code),
        (
            Outcome::Fail,
            "report_unreadable: vendor/bin/phpunit tests exited 0, and its report cannot be read: it is empty".to_owned()
        )
    );
}

#[test]
fn a_command_has_to_run_every_protected_class() {
    let repository = repository("commands-class", &["vendor/bin/pest tests/ATest.php"]);
    assert_eq!(
        blocker(&repository, RIGHT),
        (
            Outcome::Fail,
            "test_classes_missing: vendor/bin/pest tests/ATest.php exited 0, and its report has no test of B".to_owned()
        )
    );
}

#[test]
fn pint_is_a_gate_next_to_the_tests() {
    let pint = "vendor/bin/pint --test src";
    let both = [pint, PEST];
    let passed = verdict(&repository("commands-gate", &both), RIGHT);
    assert_eq!(passed.outcome, Outcome::Pass, "{:?}", passed.blockers);
    assert_eq!(passed.commands[0]["kind"], "gate");
    assert_eq!(passed.commands[0].get("added"), None);

    let ugly = format!("{RIGHT}# ugly\n");
    assert_eq!(
        blocker(&repository("commands-ugly", &both), &ugly),
        (
            Outcome::Fail,
            "command_failed: vendor/bin/pint --test src (exit 1)".to_owned()
        )
    );
    let (outcome, says) = blocker(&repository("commands-only-gate", &[pint]), RIGHT);
    assert_eq!(outcome, Outcome::ReviewRequired);
    assert!(says.starts_with("no_test_command: "), "{says}");
}

#[test]
fn without_vendor_no_command_runs() {
    let repository = repository("commands-vendor", &["cargo --version", PEST]);
    std::fs::remove_dir_all(repository.path().join("vendor")).expect("remove vendor");

    let verdict = verdict(&repository, RIGHT);

    assert_eq!(verdict.outcome, Outcome::NotRun);
    assert!(verdict.blockers[0].starts_with("vendor_unavailable: "));
    assert_eq!(verdict.commands, Vec::<Value>::new());
    let last = verdict.checks.last().expect("a check");
    assert_eq!(
        (&last["check"], &last["result"]),
        (&json!("vendor"), &json!("NOT_RUN"))
    );
}

#[test]
fn protected_tests_that_git_cannot_list_stop_the_verification() {
    let mut repository = repository("commands-no-base", &["cargo --version"]);
    repository.base = "0123456789012345678901234567890123456789".to_owned();

    let verdict = repository.request(|request| verify_commands(request, request.scratch, run()));

    assert_eq!(verdict.outcome, Outcome::NotRun);
    let blocker = &verdict.blockers[0];
    assert!(blocker.starts_with("tests_not_listed: "), "{blocker}");
    assert_ne!(blocker, "tests_not_listed: ");
    assert_eq!(verdict.commands, Vec::<Value>::new());
    assert!(check(&verdict, "protected_tests").is_some());
}

#[test]
fn a_run_without_a_protected_php_test_needs_a_review() {
    let mut repository = repository("commands-unprotected", &[PEST]);
    repository.task.protected = list(&["src/guard.rs"]);
    assert_eq!(
        blocker(&repository, RIGHT),
        (
            Outcome::ReviewRequired,
            "no_protected_tests_identified: vendor/bin/pest tests".to_owned()
        )
    );
}

#[test]
fn a_program_that_nobody_can_read_needs_a_review() {
    let commands = [PEST, "vendor/bin/other"];
    let (outcome, says) = blocker(&repository("commands-other", &commands), RIGHT);
    assert_eq!(outcome, Outcome::ReviewRequired);
    assert!(
        says.starts_with("test_run_unconfirmed: vendor/bin/other exited 0"),
        "{says}"
    );
}

#[test]
fn every_command_runs_also_after_one_that_failed() {
    let commands = ["vendor/bin/other", "bin/missing", PEST];
    let repository = repository("commands-all", &commands);
    let verdict = verdict(&repository, "outcome() { echo failure; }\n");
    assert_eq!(verdict.outcome, Outcome::NotRun);
    assert!(verdict.blockers[0].starts_with("command_unavailable: bin/missing"));
    let names: Vec<&Value> = verdict
        .commands
        .iter()
        .map(|record| &record["cmd"][0])
        .collect();
    assert_eq!(
        names,
        ["vendor/bin/other", "bin/missing", "vendor/bin/pest"]
    );
}

/// `cargo test` confirms the Rust tests. A file is named only when one of its tests ran.
#[test]
fn the_files_of_the_confirmed_tests_are_named() {
    let mut repository = repository("commands-files", &["cargo test", PEST]);
    let mut tests = Tests {
        files: list(&["src/none.rs", "tests/ATest.php", "tests/z.rs"]),
        functions: BTreeMap::from([
            ("tests/z.rs".to_owned(), list(&["b", "a"])),
            ("src/guard.rs".to_owned(), list(&["a"])),
        ]),
        counts: Counts::from([(
            "vendor/bin/pest".to_owned(),
            BTreeMap::from([("A".to_owned(), 2)]),
        )]),
    };
    assert_eq!(
        confirmed(&repository.task, &tests),
        json!({
            "commands": 2,
            "files": ["src/guard.rs", "tests/ATest.php", "tests/z.rs"],
            "protected_tests_confirmed": ["A (2)", "a", "b"],
        })
    );
    repository.task.verification.pop();
    tests.counts.clear();
    assert_eq!(
        confirmed(&repository.task, &tests),
        json!({
            "commands": 1,
            "files": ["src/guard.rs", "tests/z.rs"],
            "protected_tests_confirmed": ["a", "b"],
        })
    );
}

/// The task protects both files and needs the tests of one.
#[test]
fn only_the_required_tests_have_to_pass() {
    let mut repository = repository("commands-required", &[PEST]);
    let (outcome, says) = blocker(&repository, B_SKIPPED);
    assert_eq!(outcome, Outcome::Fail);
    assert!(says.starts_with("tests_not_passed: "), "{says}");

    repository.task.required_tests = Some(list(&["tests/ATest.php"]));
    let verdict = verdict(&repository, B_SKIPPED);
    assert_eq!(
        (verdict.outcome, verdict.blockers),
        (Outcome::Pass, Vec::new())
    );
    let last = verdict.checks.last().expect("a check");
    let confirmed = json!({
        "commands": 1,
        "files": ["tests/ATest.php"],
        "protected_tests_confirmed": ["A (2)"],
    });
    assert_eq!(last["detail"], confirmed);
}

/// An empty list requires nothing, so nothing is confirmed.
#[test]
fn a_task_that_requires_no_test_needs_a_review() {
    let mut repository = repository("commands-empty", &[PEST]);
    repository.task.required_tests = Some(Vec::new());
    assert_eq!(
        blocker(&repository, RIGHT),
        (
            Outcome::ReviewRequired,
            "no_protected_tests_identified: vendor/bin/pest tests".to_owned()
        )
    );
}

/// A later commit of the repository has this test. Only the frozen base counts.
#[test]
fn a_required_test_that_the_base_does_not_have_stops_the_verification() {
    let mut repository = repository("commands-missing", &[PEST]);
    let later = repository.commit(&[("tests/No.php", "C one\n")]);
    assert_ne!(later, repository.base);
    repository.task.required_tests = Some(list(&["tests/ATest.php", "tests/No.php"]));
    let verdict = verdict(&repository, RIGHT);
    let blocker = "required_test_missing: tests/No.php (not in the frozen base)";
    assert_eq!(verdict.outcome, Outcome::NotRun);
    assert_eq!(verdict.blockers, [blocker]);
    assert_eq!(verdict.commands, Vec::<Value>::new());
    assert_eq!(verdict.checks.len(), 1, "nothing was copied for it");
    assert!(check(&verdict, "protected_tests").is_some());
}

/// Pest passes, and nobody has run the Rust test.
#[test]
fn a_protected_test_that_no_command_runs_needs_a_review() {
    let mut repository = repository("commands-other-language", &[PEST]);
    repository.base = repository.commit(&[("tests/one.rs", GUARD)]);
    let not_run = "required_tests_not_run: tests/one.rs (no command runs the Rust tests)";
    assert_eq!(
        blocker(&repository, RIGHT),
        (Outcome::ReviewRequired, not_run.to_owned())
    );
    assert!(
        check(&verdict(&repository, RIGHT), "commands")
            .is_some_and(|check| check["result"] == "REVIEW_REQUIRED")
    );

    // A candidate that is wrong is still wrong, and that is the one reason.
    let (outcome, says) = blocker(&repository, B_SKIPPED);
    assert_eq!(outcome, Outcome::Fail);
    assert!(says.starts_with("tests_not_passed: "), "{says}");

    repository.task.required_tests = Some(list(&["tests/ATest.php"]));
    assert_eq!(verdict(&repository, RIGHT).outcome, Outcome::Pass);
}

/// This program could have run it, so nobody says that no command did.
#[test]
fn a_command_that_nobody_can_read_is_the_only_reason_for_the_review() {
    let mut repository = repository("commands-unread", &[PEST, "vendor/bin/other"]);
    repository.base = repository.commit(&[("tests/one.rs", GUARD)]);
    let (outcome, says) = blocker(&repository, RIGHT);
    assert_eq!(outcome, Outcome::ReviewRequired);
    assert!(says.starts_with("test_run_unconfirmed: "), "{says}");
}
