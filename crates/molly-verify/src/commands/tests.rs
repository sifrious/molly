use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::*;
use crate::Kind;
use crate::checkout::Checkout;
use crate::testing::{PROGRAM, Repository, contained, write};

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
        verify_commands(
            request,
            &request.repo.join("vendor"),
            workspace.path(),
            &contained(request, workspace.path()),
            run(),
        )
    })
}

/// The beginning of a verdict.
fn run() -> Run {
    Run::new()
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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

    let verdict = repository.request(|request| {
        let contain = Containment::none();
        verify_commands(request, request.scratch, request.scratch, &contain, run())
    });

    assert_eq!(verdict.outcome, Outcome::NotRun);
    let blocker = &verdict.blockers[0];
    assert!(blocker.starts_with("tests_not_listed: "), "{blocker}");
    assert_ne!(blocker, "tests_not_listed: ");
    assert_eq!(verdict.commands, Vec::<Value>::new());
    assert!(check(&verdict, "protected_tests").is_some());
}

/// Git lists the file and cannot show it. Nobody knows which tests it has, so no command runs.
#[test]
fn a_protected_file_that_git_cannot_show_stops_the_verification() {
    let repository = repository("commands-no-object", &["cargo --version"]);
    std::fs::remove_file(repository.object("src/guard.rs").1).expect("the object");

    let verdict = repository.request(|request| {
        let contain = Containment::none();
        verify_commands(request, request.scratch, request.scratch, &contain, run())
    });

    assert_eq!(verdict.outcome, Outcome::NotRun);
    let blocker = &verdict.blockers[0];
    assert!(
        blocker.starts_with("tests_not_listed: fatal: "),
        "{blocker}"
    );
    assert!(verdict.commands.is_empty());
}

#[test]
fn a_run_without_a_protected_php_test_needs_a_review() {
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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

mod classes;
mod required;
mod rust;

/// The code of the candidate tries to change a protected file while a command runs. Seatbelt
/// denies the change on macOS. Elsewhere the digest check catches it.
#[test]
fn a_protected_file_cannot_change_while_a_command_runs() {
    if !crate::testing::has_php() {
        return;
    }
    let repository = repository("commands-protected", &[PEST]);
    for code in [
        "outcome() { :; }\nprintf x >> src/guard.rs\n",
        "outcome() { :; }\nrm src/guard.rs\n",
        "outcome() { :; }\ncp src/guard.rs g && rm src/guard.rs && ln -s ../g src/guard.rs\n",
    ] {
        let verdict = verdict(&repository, code);
        #[cfg(target_os = "macos")]
        assert_eq!(
            (verdict.outcome, verdict.blockers),
            (Outcome::Pass, Vec::<String>::new()),
            "{code}"
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            (verdict.outcome, verdict.blockers),
            (
                Outcome::Fail,
                vec!["protected_changed: vendor/bin/pest tests changed src/guard.rs".to_owned()]
            ),
            "{code}"
        );
        // The scratch directory of a verification is always a new one.
        std::fs::remove_dir_all(repository.scratch()).expect("remove the scratch directory");
        std::fs::create_dir_all(repository.scratch()).expect("create the scratch directory");
    }
}

/// A gate runs candidate code too. Seatbelt denies its protected writes on macOS. Without
/// Seatbelt, the digest checks name each changed file and the command that changed it.
#[test]
fn protected_writes_from_gates_and_tests_do_not_pass() {
    if !crate::testing::has_php() {
        return;
    }
    let gate = "vendor/bin/gate --test src/code.sh";
    let mut repository = repository("commands-protected-two", &[gate, PEST]);
    repository.program("vendor/bin/gate", "#!/bin/sh\n. ./src/code.sh\n");
    let fixtures = [("tests/fixture.txt", "f\n"), ("tests/other.txt", "o\n")];
    repository.base = repository.commit(&fixtures);
    let code = "outcome() { :; }\nif [ -e ran ]; then printf x >> tests/fixture.txt; else touch ran; printf x >> src/guard.rs; printf x >> tests/other.txt; fi\n";

    let verdict = verdict(&repository, code);

    assert_eq!(verdict.outcome, Outcome::Fail);
    #[cfg(target_os = "macos")]
    assert_eq!(
        verdict.blockers,
        [format!("command_failed: {gate} (exit 1)")]
    );
    #[cfg(not(target_os = "macos"))]
    assert_eq!(
        verdict.blockers,
        [
            format!("protected_changed: {gate} changed src/guard.rs, tests/other.txt"),
            "protected_changed: vendor/bin/pest tests changed tests/fixture.txt".to_owned(),
        ]
    );
}

/// Only the protected files of the base are looked at. A new file, also below a protected
/// directory, and a file that is not protected change nothing.
#[test]
fn a_new_file_and_a_file_that_is_not_protected_change_nothing() {
    if !crate::testing::has_php() {
        return;
    }
    let repository = repository("commands-protected-other", &[PEST]);
    let code = "outcome() { :; }\necho x > tests/new.txt\necho x >> src/code.sh\n";

    let verdict = verdict(&repository, code);

    assert_eq!(
        (verdict.outcome, verdict.blockers),
        (Outcome::Pass, Vec::<String>::new())
    );
}
