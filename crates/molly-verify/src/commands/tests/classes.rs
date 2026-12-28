//! The test classes that a program leaves out, and what the verdict says about them.

use super::*;
use crate::classes::Found;
use crate::listing::Listing;

/// The program of these tests with this code at its end. `$answer` is the file in which it says
/// what it has loaded.
fn program(end: &str) -> String {
    format!(
        "{PROGRAM}\nregister_shutdown_function(function () use ($argv, $at) {{\n$answer = substr($argv[$at + 1], 0, -4).'.php.json';\n{end};\n}});\n"
    )
}

/// The list is there each time, and the answer about the classes is not. The candidate is right.
#[test]
fn a_right_candidate_needs_a_review_when_nobody_knows_the_test_classes() {
    if !crate::testing::has_php() {
        return;
    }
    let mut repository = repository("commands-unknown", &[PEST]);
    repository.task.required_tests = Some(list(&["tests/**"]));
    for (end, says) in [
        ("unlink($answer)", "it is empty"),
        ("file_put_contents($answer, '')", "it is empty"),
        (
            "file_put_contents($answer, substr(file_get_contents($answer), 0, -1))",
            "it cannot be read: EOF",
        ),
        (
            "file_put_contents($answer, 'Killed')",
            "it cannot be read: ",
        ),
        (
            "file_put_contents($answer, '[]')",
            "it does not say which file A, B is in. Molly does not know this version of Pest",
        ),
    ] {
        repository.program("vendor/bin/pest", &program(end));
        let (outcome, blocker) = blocker(&repository, RIGHT);
        assert_eq!(outcome, Outcome::ReviewRequired, "{end}: {blocker}");
        let says = format!(
            "test_classes_unknown: vendor/bin/pest did not say which test classes it has loaded: {says}"
        );
        assert!(blocker.starts_with(&says), "{end}: {blocker}");
        std::fs::remove_dir_all(repository.scratch()).expect("remove the scratch directory");
        std::fs::create_dir_all(repository.scratch()).expect("create the scratch directory");
    }
    repository.program("vendor/bin/pest", &program("touch($answer)"));
    assert_eq!(verdict(&repository, RIGHT).outcome, Outcome::Pass);
}

/// Each program answers for itself.
#[test]
fn every_program_that_leaves_a_class_out_is_named() {
    if !crate::testing::has_php() {
        return;
    }
    let commands = [PEST, "vendor/bin/phpunit tests"];
    let repository = repository("commands-left-out", &commands);
    let more = "$GLOBALS['loaded'] = json_decode(file_get_contents($answer), true);
        $GLOBALS['loaded'][] = ['class' => 'C', 'file' => realpath('tests/BTest.php'), 'tests' => true];
        file_put_contents($answer, json_encode($GLOBALS['loaded']))";
    for name in ["pest", "phpunit"] {
        repository.program(&format!("vendor/bin/{name}"), &program(more));
    }
    let verdict = verdict(&repository, RIGHT);
    let says = |word: &str| {
        format!(
            "required_tests_not_run: C in tests/BTest.php ({word} runs only one test class of a file)"
        )
    };
    assert_eq!(
        (verdict.outcome, verdict.blockers),
        (
            Outcome::ReviewRequired,
            vec![says("vendor/bin/pest"), says("vendor/bin/phpunit")]
        )
    );
}

/// A question about the classes is for tests that all passed. The model can try again after a
/// `FAIL`, so that one has no other reason in it.
#[test]
fn a_wrong_candidate_fails_whatever_the_programs_leave_out() {
    if !crate::testing::has_php() {
        return;
    }
    let mut repository = repository("commands-wrong", &[PEST]);
    repository.task.required_tests = Some(list(&["tests/**"]));
    for end in [
        "unlink($answer)",
        "file_put_contents($answer, '[]')",
        "file_put_contents($answer, str_replace('\"B\"', '\"C\"', file_get_contents($answer)))",
    ] {
        repository.program("vendor/bin/pest", &program(end));
        let (outcome, blocker) = blocker(&repository, B_SKIPPED);
        assert_eq!(outcome, Outcome::Fail, "{end}: {blocker}");
        assert!(
            blocker.starts_with("tests_not_passed: "),
            "{end}: {blocker}"
        );
        assert_eq!(
            super::blocker(&repository, RIGHT).0,
            Outcome::ReviewRequired,
            "{end}"
        );
    }
}

/// What is asked about a task with one Rust and one PHP file, for these files with a Rust test
/// that ran and this answer of Pest.
fn asked(rust: &[&str], found: Result<Found, String>) -> Vec<String> {
    let mut repository = repository("commands-asked", &["cargo test", PEST]);
    repository.task.required_tests = Some(list(&["src/guard.rs", "tests/ATest.php"]));
    let tests = Tests {
        go: BTreeMap::new(),
        plans: BTreeMap::new(),
        files: list(&["src/guard.rs", "tests/ATest.php"]),
        sources: Sources::new(),
        listings: Listings::from([(
            "vendor/bin/pest".to_owned(),
            Listing {
                numbers: BTreeMap::new(),
                found,
            },
        )]),
        protected: Vec::new(),
    };
    let passed = rust.iter().map(|file| ((*file).to_owned(), list(&["a"])));
    questions(&repository.task, &tests, &passed.collect())
}

/// Both languages have their own answer, and an unknown one says nothing about the other.
#[test]
fn each_language_is_asked_about_its_own_files() {
    let no_test =
        |file: &str| format!("required_tests_not_run: {file} (no command reported a test in it)");
    let found = |files: &[&str]| {
        Ok(Found {
            files: list(files).into_iter().collect(),
            left_out: BTreeSet::new(),
            classes: BTreeMap::new(),
        })
    };
    let unknown =
        "test_classes_unknown: vendor/bin/pest did not say which test classes it has loaded: why";
    let (rust, php) = (&["src/guard.rs"], &["tests/ATest.php"]);
    for (ran, found, questions) in [
        (&rust[..], found(php), vec![]),
        (&[], found(php), vec![no_test("src/guard.rs")]),
        (rust, Err("why".to_owned()), vec![unknown.to_owned()]),
        (
            &[],
            Err("why".to_owned()),
            vec![unknown.to_owned(), no_test("src/guard.rs")],
        ),
    ] {
        assert_eq!(asked(ran, found), questions);
    }
}

/// A question can only take a PASS away.
#[test]
fn a_question_never_makes_a_verdict_better() {
    let texts = |texts: &[&str]| list(texts);
    for outcome in [
        Outcome::Pass,
        Outcome::Fail,
        Outcome::ReviewRequired,
        Outcome::NotRun,
    ] {
        let blockers = if outcome == Outcome::Pass {
            texts(&[])
        } else {
            texts(&["a"])
        };
        for questions in [texts(&[]), texts(&["b"]), texts(&["b", "c"])] {
            let after = with_questions((outcome, blockers.clone()), questions.clone());
            if outcome == Outcome::Pass && !questions.is_empty() {
                assert_eq!(after, (Outcome::ReviewRequired, questions));
            } else {
                assert_eq!(after, (outcome, blockers.clone()), "{questions:?}");
            }
        }
    }
}
