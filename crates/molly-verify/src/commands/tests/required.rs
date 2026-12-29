//! Which tests have to run, and what the verdict says about them.

use super::*;
use crate::classes::Found;
use crate::listing::Listing;

/// A Rust file is named when one of its tests ran, and a PHP file when the program found a test in
/// it.
#[test]
fn the_files_of_the_confirmed_tests_are_named() {
    let mut repository = repository("commands-files", &["cargo test", PEST]);
    let passed = Passed::from([
        ("tests/z.rs".to_owned(), list(&["b", "a"])),
        ("src/guard.rs".to_owned(), list(&["a"])),
    ]);
    let mut tests = Tests {
        go: BTreeMap::new(),
        plans: BTreeMap::new(),
        files: list(&[
            "src/none.rs",
            "tests/ATest.php",
            "tests/TestCase.php",
            "tests/z.rs",
        ]),
        sources: Sources::new(),
        listings: Listings::from([(
            "vendor/bin/pest".to_owned(),
            Listing {
                numbers: BTreeMap::from([("A".to_owned(), 2)]),
                found: Ok(Found {
                    files: ["tests/ATest.php".to_owned()].into(),
                    left_out: BTreeSet::new(),
                    classes: BTreeMap::new(),
                }),
            },
        )]),
        protected: Vec::new(),
    };
    assert_eq!(
        confirmed(&repository.task, &tests, &passed),
        json!({
            "commands": 2,
            "files": ["src/guard.rs", "tests/ATest.php", "tests/z.rs"],
            "protected_tests_confirmed": ["A (2)", "a", "b"],
        })
    );
    repository.task.verification.pop();
    tests.listings.clear();
    assert_eq!(
        confirmed(&repository.task, &tests, &passed),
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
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
    if !crate::testing::has_php() {
        return;
    }
    let mut repository = repository("commands-unread", &[PEST, "vendor/bin/other"]);
    repository.base = repository.commit(&[("tests/one.rs", GUARD)]);
    let (outcome, says) = blocker(&repository, RIGHT);
    assert_eq!(outcome, Outcome::ReviewRequired);
    assert!(says.starts_with("test_run_unconfirmed: "), "{says}");
}

/// The program takes a file without a test and says nothing about it.
#[test]
fn an_entry_without_a_php_test_needs_a_review() {
    if !crate::testing::has_php() {
        return;
    }
    let mut repository = repository("commands-no-test", &[PEST]);
    repository.base = repository.commit(&[("tests/Help/Empty.php", "")]);
    for (entries, left) in [
        (&["tests/**"][..], None),
        (&["tests/ATest.php"], None),
        (
            &["tests/ATest.php", "tests/Help/Empty.php"],
            Some("tests/Help/Empty.php"),
        ),
        (&["tests/Help/**", "tests/BTest.php"], Some("tests/Help/**")),
    ] {
        repository.task.required_tests = Some(list(entries));
        let verdict = verdict(&repository, RIGHT);
        let blockers: Vec<String> = left
            .iter()
            .map(|entry| {
                format!("required_tests_not_run: {entry} (no command reported a test in it)")
            })
            .collect();
        let outcome = if left.is_some() {
            Outcome::ReviewRequired
        } else {
            Outcome::Pass
        };
        assert_eq!((verdict.outcome, verdict.blockers), (outcome, blockers));
    }
}
