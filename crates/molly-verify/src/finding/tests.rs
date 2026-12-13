use super::*;
use crate::{Kind, Outcome, VerificationCommand};
use serde_json::{Value, json};

#[test]
fn test_names_come_from_test_attributes() {
    let source = "#[test]\nfn a_b() {}\n#[test]\n#[should_panic]\npub fn c() {}\nfn helper() {}\n";
    assert_eq!(test_names(source), vec!["a_b".to_owned(), "c".to_owned()]);
}

#[test]
fn exit_zero_without_test_lines_is_not_confirmed() {
    let expected = vec!["add_works".to_owned(), "sub_works".to_owned()];
    assert_eq!(tests_not_confirmed("", &expected), expected);
    let half = "running 2 tests\ntest add_works ... ok\n";
    assert_eq!(tests_not_confirmed(half, &expected), expected);
    let ok = "running 2 tests\ntest add_works ... ok\ntest sub_works ... ok\n\ntest result: ok. 2 passed; 0 failed\n";
    assert!(tests_not_confirmed(ok, &expected).is_empty());
    let ignored = "test add_works ... ok\ntest sub_works ... ignored\ntest result: ok. 1 passed; 0 failed; 1 ignored\n";
    assert_eq!(
        tests_not_confirmed(ignored, &expected),
        vec!["sub_works".to_owned()]
    );
    let doubled = "test add_works ... ok\ntest add_works ... ok\ntest sub_works ... ok\ntest result: ok. 3 passed\n";
    assert_eq!(
        tests_not_confirmed(doubled, &expected),
        vec!["add_works".to_owned()]
    );
}

fn command(text: &str) -> VerificationCommand {
    VerificationCommand {
        cmd: text.split(' ').map(str::to_owned).collect(),
        timeout_s: 60,
        kind: Kind::Test,
    }
}

/// The record of a command that ran and exited with `exit`.
fn ended(exit: Option<i64>, stdout_tail: &str) -> Value {
    json!({"exit_code": exit, "timed_out": false, "escaped_group": false, "stdout_tail": stdout_tail})
}

fn expected() -> Vec<String> {
    vec!["add_works".to_owned(), "sub_works".to_owned()]
}

const BOTH_OK: &str =
    "test add_works ... ok\ntest sub_works ... ok\n\ntest result: ok. 2 passed; 0 failed\n";

#[test]
fn a_command_that_never_ran_is_unavailable() {
    let record = json!({"exit_code": null, "timed_out": false, "error": "not found"});
    assert_eq!(
        classify(&command("cargo test"), &record, b"", &expected()),
        Finding::Unavailable("command_unavailable: cargo test (not found)".to_owned())
    );
}

#[test]
fn a_command_that_was_stopped_is_blocked() {
    let mut record = ended(None, "");
    record["timed_out"] = json!(true);
    record["escaped_group"] = json!(true);
    assert_eq!(
        classify(&command("cargo test"), &record, b"", &expected()),
        Finding::Blocked("timeout: cargo test".to_owned()),
        "the timeout is named first"
    );
    record["timed_out"] = json!(false);
    record["exit_code"] = json!(0);
    assert_eq!(
        classify(&command("cargo test"), &record, BOTH_OK.as_bytes(), &expected()),
        Finding::Blocked(
            "process_escaped_group: cargo test (output was still held open after the group was killed)"
                .to_owned()
        ),
        "exit 0 does not help"
    );
}

#[test]
fn a_command_that_failed_is_blocked_and_names_the_failing_tests() {
    let tail = "test add_works ... FAILED\ntest sub_works ... ok\ntest other ... FAILED\n";
    for (record, says) in [
        (
            ended(Some(101), tail),
            "command_failed: cargo test (exit 101); failing tests: add_works, other",
        ),
        (
            ended(Some(2), "error: no such file"),
            "command_failed: cargo test (exit 2)",
        ),
        (ended(None, ""), "command_failed: cargo test (exit none)"),
    ] {
        assert_eq!(
            classify(&command("cargo test"), &record, b"", &expected()),
            Finding::Blocked(says.to_owned())
        );
    }
}

#[test]
fn cargo_test_is_confirmed_only_by_every_protected_test() {
    let run = |stdout: &str, expected: &[String]| {
        classify(
            &command("cargo test --offline"),
            &ended(Some(0), ""),
            stdout.as_bytes(),
            expected,
        )
    };
    assert_eq!(run(BOTH_OK, &expected()), Finding::Confirmed);
    assert_eq!(
        run("", &expected()),
        Finding::Blocked(
            "tests_not_confirmed: cargo test --offline exited 0 but did not report these protected tests as ok: add_works, sub_works"
                .to_owned()
        )
    );
    assert_eq!(
        run(BOTH_OK, &[]),
        Finding::Review("no_protected_tests_identified: cargo test --offline".to_owned())
    );
}

#[test]
fn another_command_that_exits_0_needs_a_review() {
    for text in ["cargo fmt --check", "vendor/bin/pest"] {
        assert_eq!(
            classify(&command(text), &ended(Some(0), ""), b"", &expected()),
            Finding::Review(format!(
                "test_run_unconfirmed: {text} exited 0; only cargo test output is checked per test so far"
            ))
        );
    }
}

#[test]
fn the_worst_finding_decides() {
    let unavailable = || Finding::Unavailable("u".to_owned());
    let blocked = |text: &str| Finding::Blocked(text.to_owned());
    let review = |text: &str| Finding::Review(text.to_owned());
    for (findings, outcome, says) in [
        (vec![Finding::Confirmed], Outcome::Pass, vec![]),
        (
            vec![review("r1"), Finding::Confirmed, review("r2")],
            Outcome::ReviewRequired,
            vec!["r1", "r2"],
        ),
        (
            vec![
                review("r"),
                blocked("b1"),
                Finding::Confirmed,
                blocked("b2"),
            ],
            Outcome::Fail,
            vec!["b1", "b2"],
        ),
        (
            vec![blocked("b"), unavailable(), review("r")],
            Outcome::NotRun,
            vec!["u"],
        ),
        (vec![], Outcome::NotRun, vec!["no_verification_commands"]),
    ] {
        let (decided, blockers) = decide(&findings);
        assert_eq!(decided, outcome, "{findings:?}");
        assert_eq!(blockers, says, "{findings:?}");
    }
}
