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

fn gate(text: &str) -> VerificationCommand {
    VerificationCommand {
        kind: Kind::Gate,
        ..command(text)
    }
}

/// Also when a gate prints what `cargo test` prints, or has the word `test` in it.
#[test]
fn a_gate_that_exits_0_never_confirms_a_test() {
    for text in ["cargo fmt --check", "cargo clippy -p test", "cargo test"] {
        for expected in [&expected()[..], &[]] {
            assert_eq!(
                classify(
                    &gate(text),
                    &ended(Some(0), BOTH_OK),
                    BOTH_OK.as_bytes(),
                    expected
                ),
                Finding::GatePassed,
                "{text}"
            );
        }
    }
}

#[test]
fn a_gate_that_does_not_exit_0_says_the_same_as_a_test_command() {
    let mut stopped = ended(Some(0), "");
    stopped["timed_out"] = json!(true);
    let mut escaped = ended(Some(0), "");
    escaped["escaped_group"] = json!(true);
    for record in [
        ended(Some(1), "Diff in src/lib.rs:8:"),
        ended(Some(101), ""),
        ended(None, ""),
        stopped,
        escaped,
        json!({"exit_code": null, "timed_out": false, "error": "not found"}),
    ] {
        let text = "cargo fmt --check";
        let found = classify(&gate(text), &record, b"", &expected());
        assert_eq!(
            found,
            classify(&command(text), &record, b"", &expected()),
            "{record}"
        );
        assert!(
            matches!(found, Finding::Blocked(_) | Finding::Unavailable(_)),
            "{found:?}"
        );
    }
}

/// Every list of up to three findings: a PASS has a confirmed test command and nothing else
/// but gates that passed.
#[test]
fn only_a_confirmed_test_command_gives_a_pass() {
    let kinds = [
        Finding::Confirmed,
        Finding::GatePassed,
        Finding::Review("r".to_owned()),
        Finding::Blocked("b".to_owned()),
        Finding::Unavailable("u".to_owned()),
    ];
    let mut lists: Vec<Vec<Finding>> = vec![Vec::new()];
    for _ in 0..3 {
        let longer = lists.iter().flat_map(|list| {
            kinds
                .iter()
                .map(|kind| list.iter().chain([kind]).cloned().collect())
        });
        lists = std::iter::once(Vec::new()).chain(longer).collect();
    }
    assert_eq!(lists.len(), 1 + 5 + 25 + 125);
    for list in &lists {
        let pass =
            list.contains(&kinds[0]) && list.iter().all(|finding| kinds[..2].contains(finding));
        let (outcome, blockers) = decide(list);
        assert_eq!(outcome == Outcome::Pass, pass, "{list:?}");
        assert_eq!(blockers.is_empty(), pass, "{list:?}");
    }
}

const NO_TEST_COMMAND: &str =
    "no_test_command: every command is a gate, so no command ran the tests";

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
        (
            vec![Finding::GatePassed, Finding::Confirmed, Finding::GatePassed],
            Outcome::Pass,
            vec![],
        ),
        (
            vec![Finding::GatePassed, Finding::GatePassed],
            Outcome::ReviewRequired,
            vec![NO_TEST_COMMAND],
        ),
        (
            vec![Finding::GatePassed, review("r")],
            Outcome::ReviewRequired,
            vec!["r"],
        ),
        (
            vec![Finding::Confirmed, blocked("b"), Finding::GatePassed],
            Outcome::Fail,
            vec!["b"],
        ),
        (
            vec![Finding::GatePassed, unavailable()],
            Outcome::NotRun,
            vec!["u"],
        ),
    ] {
        let (decided, blockers) = decide(&findings);
        assert_eq!(decided, outcome, "{findings:?}");
        assert_eq!(blockers, says, "{findings:?}");
    }
}
