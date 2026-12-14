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

/// A file whose tests passed.
fn all_passed() -> Expected<'static> {
    Expected::Files(Ok(files(&[("tests/a.rs", passed_tests())])))
}

fn passed_tests() -> Ran {
    Ran::Passed(names(&["add_works", "sub_works"]))
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn files(files: &[(&str, Ran)]) -> BTreeMap<String, Ran> {
    files
        .iter()
        .map(|(file, ran)| ((*file).to_owned(), ran.clone()))
        .collect()
}

/// The number of cases of each class.
fn classes(numbers: &[(&str, usize)]) -> BTreeMap<String, usize> {
    numbers
        .iter()
        .map(|(class, number)| ((*class).to_owned(), *number))
        .collect()
}

/// The report of a run in which these classes had one case each, and all passed.
fn passed(classes: &[&str]) -> Result<Vec<Case>, String> {
    let case = |class: &&str| Case {
        class: (*class).to_owned(),
        name: "it works".to_owned(),
        problem: None,
    };
    Ok(classes.iter().map(case).collect())
}

const BOTH_OK: &str =
    "test add_works ... ok\ntest sub_works ... ok\n\ntest result: ok. 2 passed; 0 failed\n";

#[test]
fn a_command_that_never_ran_is_unavailable() {
    let record = json!({"exit_code": null, "timed_out": false, "error": "not found"});
    assert_eq!(
        classify(&command("cargo test"), &record, b"", &all_passed()),
        Finding::Unavailable("command_unavailable: cargo test (not found)".to_owned())
    );
}

#[test]
fn a_command_that_was_stopped_is_blocked() {
    let mut record = ended(None, "");
    record["timed_out"] = json!(true);
    record["escaped_group"] = json!(true);
    assert_eq!(
        classify(&command("cargo test"), &record, b"", &all_passed()),
        Finding::Blocked("timeout: cargo test".to_owned()),
        "the timeout is named first"
    );
    record["timed_out"] = json!(false);
    record["exit_code"] = json!(0);
    assert_eq!(
        classify(&command("cargo test"), &record, BOTH_OK.as_bytes(), &all_passed()),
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
            classify(&command("cargo test"), &record, b"", &all_passed()),
            Finding::Blocked(says.to_owned())
        );
    }
}

/// What `cargo test --offline` says when it exits 0 and these are the results of its tests.
fn cargo_test(expected: Result<BTreeMap<String, Ran>, String>) -> Finding {
    classify(
        &command("cargo test --offline"),
        &ended(Some(0), ""),
        BOTH_OK.as_bytes(),
        &Expected::Files(expected),
    )
}

#[test]
fn cargo_test_is_confirmed_when_the_tests_of_every_file_passed() {
    let confirmed = files(&[("src/b.rs", passed_tests()), ("tests/a.rs", passed_tests())]);
    assert_eq!(cargo_test(Ok(confirmed)), Finding::Confirmed);
    assert_eq!(
        cargo_test(Ok(BTreeMap::new())),
        Finding::Review("no_protected_tests_identified: cargo test --offline".to_owned())
    );
    assert_eq!(
        cargo_test(Err("Cargo named no test program".to_owned())),
        Finding::Review(
            "tests_unknown: cargo test --offline exited 0, and nobody knows which tests ran: Cargo named no test program"
                .to_owned()
        )
    );
}

/// Each name once and in the order of the alphabet. A file without a known name stands for its
/// tests.
#[test]
fn tests_that_did_not_pass_are_named() {
    let found = files(&[
        ("src/a.rs", Ran::Not(names(&["sub_works", "m::late"]))),
        ("src/b.rs", passed_tests()),
        ("src/c.rs", Ran::Not(Vec::new())),
        ("src/d.rs", Ran::Nowhere),
        ("src/e.rs", Ran::Unknown("why".to_owned())),
        ("tests/f.rs", Ran::Not(names(&["add_works", "sub_works"]))),
    ]);
    assert_eq!(
        cargo_test(Ok(found)),
        Finding::Blocked(
            "tests_not_confirmed: cargo test --offline exited 0 but did not report these protected tests as ok: add_works, m::late, src/c.rs, src/d.rs, sub_works"
                .to_owned()
        )
    );
}

#[test]
fn tests_that_nobody_knows_about_need_a_review() {
    let found = files(&[
        (
            "src/a.rs",
            Ran::Unknown("it is in no test program".to_owned()),
        ),
        ("src/b.rs", passed_tests()),
        (
            "tests/c.rs",
            Ran::Unknown("no test program has x".to_owned()),
        ),
    ]);
    assert_eq!(
        cargo_test(Ok(found)),
        Finding::Review(
            "tests_unknown: cargo test --offline exited 0, and nobody knows whether all protected tests ran: src/a.rs (it is in no test program), tests/c.rs (no test program has x)"
                .to_owned()
        )
    );
}

/// The caller decides who reads the output, and not the word `cargo` in the command.
#[test]
fn a_command_that_nobody_can_read_needs_a_review() {
    for text in [
        "cargo fmt --check",
        "vendor/bin/pest --parallel",
        "cargo test",
    ] {
        assert_eq!(
            classify(
                &command(text),
                &ended(Some(0), ""),
                BOTH_OK.as_bytes(),
                &Expected::Unreadable
            ),
            Finding::Review(format!(
                "test_run_unconfirmed: {text} exited 0; the verifier reads the result of each test only from cargo test, and from vendor/bin/pest and vendor/bin/phpunit with nothing but paths"
            ))
        );
    }
}

#[test]
fn a_run_of_php_tests_is_confirmed_by_its_report() {
    let run = |stdout: &str, numbers: &[(&str, usize)], report| {
        classify(
            &command("vendor/bin/pest tests"),
            &ended(Some(0), ""),
            stdout.as_bytes(),
            &Expected::Cases(&classes(numbers), report),
        )
    };
    assert_eq!(
        run("", &[("A", 1), ("B", 1)], passed(&["B", "A"])),
        Finding::Confirmed
    );
    assert_eq!(
        run("", &[("A", 1), ("B", 1)], passed(&["A"])),
        Finding::Blocked(
            "test_classes_missing: vendor/bin/pest tests exited 0, and its report has no test of B"
                .to_owned()
        )
    );
    assert_eq!(
        run("", &[("A", 1)], Err("it is empty".to_owned())),
        Finding::Blocked(
            "report_unreadable: vendor/bin/pest tests exited 0, and its report cannot be read: it is empty"
                .to_owned()
        )
    );
    assert_eq!(
        run("\nERRORS!\n", &[("A", 1)], passed(&["A"])),
        Finding::Blocked(
            "output_says_failed: vendor/bin/pest tests exited 0, and its report has no failure, but its output says that a test failed"
                .to_owned()
        )
    );
    assert_eq!(
        run("", &[], passed(&["A"])),
        Finding::Review("no_protected_tests_identified: vendor/bin/pest tests".to_owned())
    );
}

/// A report about passed tests does not help a command that failed. A report about failed ones
/// says which.
#[test]
fn a_run_of_php_tests_that_failed_is_blocked_and_names_the_failing_tests() {
    let mut failed = passed(&["A", "B"]);
    if let Ok(cases) = &mut failed {
        cases[1].problem = Some("failure".to_owned());
    }
    assert_eq!(
        classify(
            &command("vendor/bin/pest tests"),
            &ended(Some(1), "test x ... FAILED\n"),
            b"",
            &Expected::Cases(&classes(&[("A", 1)]), failed)
        ),
        Finding::Blocked(
            "command_failed: vendor/bin/pest tests (exit 1); failing tests: B: it works (failure)"
                .to_owned()
        )
    );
    for report in [passed(&["A"]), Err("it is empty".to_owned())] {
        assert_eq!(
            classify(
                &command("vendor/bin/phpunit tests"),
                &ended(Some(2), ""),
                b"",
                &Expected::Cases(&classes(&[("A", 1)]), report)
            ),
            Finding::Blocked("command_failed: vendor/bin/phpunit tests (exit 2)".to_owned())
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
        for expected in [
            all_passed(),
            Expected::Files(Ok(BTreeMap::new())),
            Expected::Files(Err("why".to_owned())),
            Expected::Cases(&classes(&[("A", 1)]), passed(&["A"])),
            Expected::Unreadable,
        ] {
            assert_eq!(
                classify(
                    &gate(text),
                    &ended(Some(0), BOTH_OK),
                    BOTH_OK.as_bytes(),
                    &expected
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
        let found = classify(&gate(text), &record, b"", &all_passed());
        assert_eq!(
            found,
            classify(&command(text), &record, b"", &all_passed()),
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
