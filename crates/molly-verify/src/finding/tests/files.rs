//! What `cargo test` says about the tests of each Rust file.

use super::*;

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
