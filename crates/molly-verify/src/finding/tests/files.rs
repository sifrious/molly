//! What `cargo test` says about the tests of each Rust file.

use super::*;

/// What `cargo test --offline` says alone when it exits 0 and these are the results of its tests.
fn cargo_test(expected: Result<BTreeMap<String, Ran>, String>) -> Finding {
    let alone = classify(
        &command("cargo test --offline"),
        &ended(Some(0), ""),
        BOTH_OK.as_bytes(),
        &Expected::Files(expected),
    );
    combine(&[alone]).pop().expect("a finding")
}

/// What these `cargo test` commands say together, each with the results of its tests.
fn together(commands: &[(&str, BTreeMap<String, Ran>)]) -> Vec<Finding> {
    let findings: Vec<Finding> = commands
        .iter()
        .map(|(words, found)| {
            classify(
                &command(words),
                &ended(Some(0), ""),
                BOTH_OK.as_bytes(),
                &Expected::Files(Ok(found.clone())),
            )
        })
        .collect();
    combine(&findings)
}

/// A file that one command passed counts for the run, also when another command says that it
/// did not run. Two commands that both leave a file out give `tests_not_confirmed`.
#[test]
fn a_file_that_one_cargo_command_passed_is_confirmed_for_the_run() {
    let arith = files(&[("tests/arith.rs", passed_tests())]);
    let b = files(&[
        ("tests/arith.rs", Ran::Nowhere),
        ("tests/b.rs", passed_tests()),
    ]);
    let found = together(&[
        ("cargo test --offline --test arith", arith.clone()),
        ("cargo test --offline --test b", b),
    ]);
    assert_eq!(found, [Finding::Confirmed]);

    let not_arith = files(&[("tests/arith.rs", Ran::Not(names(&["add_works"])))]);
    let found = together(&[
        ("cargo test --offline --test arith", arith.clone()),
        ("cargo test --offline --test b", not_arith),
    ]);
    assert_eq!(
        found,
        [Finding::Confirmed],
        "a passed file is not hurt by another command"
    );

    let not_b = files(&[
        ("tests/arith.rs", Ran::Nowhere),
        ("tests/b.rs", Ran::Not(names(&["m_works"]))),
    ]);
    let found = together(&[
        ("cargo test --offline --test arith", arith.clone()),
        ("cargo test --offline --test b", not_b),
    ]);
    assert_eq!(
        found,
        [Finding::Blocked(
            "tests_not_confirmed: no cargo test command reported these protected tests as ok: m_works"
                .to_owned()
        )],
        "a file that no command passed still fails"
    );

    let none = files(&[("tests/arith.rs", Ran::Unknown("left out".to_owned()))]);
    let found = together(&[
        ("cargo test --offline --test arith", none),
        (
            "cargo test --offline --test b",
            files(&[("tests/arith.rs", Ran::Nowhere)]),
        ),
    ]);
    assert_eq!(
        found,
        [Finding::Blocked(
            "tests_not_confirmed: no cargo test command reported these protected tests as ok: tests/arith.rs"
                .to_owned()
        )]
    );
}

/// A file that no command passed decides by the worst answer: `Not` before `Unknown`.
#[test]
fn a_file_that_no_cargo_command_passed_is_decided_by_the_worst_answer() {
    let unknown = files(&[("tests/a.rs", Ran::Unknown("left out".to_owned()))]);
    let review = together(&[
        ("cargo test --offline --test a -- add", unknown.clone()),
        (
            "cargo test --offline --test c",
            files(&[("tests/c.rs", passed_tests())]),
        ),
    ]);
    assert_eq!(
        review,
        [Finding::Review(
            "tests_unknown: cargo test commands exited 0, and nobody knows whether all protected tests ran: tests/a.rs (left out)"
                .to_owned()
        )]
    );

    let not = files(&[("tests/a.rs", Ran::Not(names(&["sub_works"])))]);
    let blocked = together(&[
        ("cargo test --offline --test a -- add", unknown),
        ("cargo test --offline --test a", not),
    ]);
    assert_eq!(
        blocked,
        [Finding::Blocked(
            "tests_not_confirmed: no cargo test command reported these protected tests as ok: sub_works"
                .to_owned()
        )]
    );
}

/// A command that the other commands do not need still keeps its place among the findings.
#[test]
fn a_cargo_command_keeps_its_place_among_the_other_findings() {
    let gate = Finding::GatePassed;
    let half = classify(
        &command("cargo test --offline --test a"),
        &ended(Some(0), ""),
        BOTH_OK.as_bytes(),
        &Expected::Files(Ok(files(&[("tests/a.rs", passed_tests())]))),
    );
    let other = Finding::Review("test_run_unconfirmed: php".to_owned());
    let found = combine(&[gate.clone(), half, other.clone()]);
    assert_eq!(found, [gate, Finding::Confirmed, other]);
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

/// A command that runs no test of a file names all of them, and one that runs it names only the
/// ignored ones. The blocker names the ones that every answer names.
#[test]
fn the_blocker_names_what_every_answer_names() {
    let not_run = files(&[("tests/a.rs", Ran::Not(names(&["later", "zero_is_zero"])))]);
    let ignored = files(&[("tests/a.rs", Ran::Not(names(&["later"])))]);
    let found = together(&[
        ("cargo test --offline --test first", not_run),
        ("cargo test --offline --test a", ignored),
    ]);
    assert_eq!(
        found,
        [Finding::Blocked(
            "tests_not_confirmed: no cargo test command reported these protected tests as ok: later"
                .to_owned()
        )]
    );
}
