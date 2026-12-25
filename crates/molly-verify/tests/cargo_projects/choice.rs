//! Which tests a task requires, and which a command chooses.

use super::*;

/// No sign of a test is in this file, so the command alone would be a PASS.
#[test]
fn a_required_file_needs_a_test_that_ran() {
    let made = with_macro(WRONG);
    let hidden = "mod deep {\n    calc::cases!(made);\n}\n";
    let mut project = Project::new("cargo-required", &[(LIB, &made), (SECOND, hidden)]);
    project.task.required_tests = Some(vec!["tests/first.rs".to_owned(), SECOND.to_owned()]);
    let right = with_macro(RIGHT);
    let all = project.verdict(&[(LIB, &right)]);
    assert_eq!(confirmed(&all).1, ["adds", "deep::made"]);
    let project = project.with(&format!("{TEST} --test first"));
    let (outcome, says) = says(&project.verdict(&[(LIB, &right)]));
    assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
    assert_eq!(
        says,
        "required_tests_not_run: tests/second.rs (no command reported a test in it)"
    );
}

/// A library with a macro that makes one test.
fn with_macro(code: &str) -> String {
    format!(
        "{code}#[macro_export]\nmacro_rules! cases {{\n    ($n:ident) => {{\n        #[test]\n        fn $n() {{}}\n    }};\n}}\n"
    )
}

/// A filter chooses the tests by their names, and the module is a part of each name.
#[test]
fn a_filter_has_to_choose_every_test_of_the_file() {
    let wrong = with_module(WRONG);
    let files = [(LIB, &*wrong), ("src/tests.rs", MODULE)];
    let right = with_module(RIGHT);
    let module = |label: &str, words: &str| {
        let mut project = Project::new(label, &files).with(&format!("{TEST} {words}"));
        project.task.required_tests = Some(vec!["src/tests.rs".to_owned()]);
        project.verdict(&[(LIB, &right)])
    };
    let all = module("cargo-filter", "--lib tests::");
    let tests = vec!["tests::adds_one", "tests::adds_two"];
    assert_eq!(confirmed(&all), (vec!["src/tests.rs"], tests));

    for (label, words) in [
        ("cargo-filter-name", "--lib adds_one"),
        ("cargo-filter-skip", "--lib tests:: -- --skip adds_two"),
        ("cargo-filter-exact", "--lib -- --exact tests::adds_one"),
    ] {
        let (outcome, says) = says(&module(label, words));
        assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
        assert!(
            says.ends_with("src/tests.rs (tests left out in its program: 1)"),
            "{says}"
        );
    }
}

/// The candidate writes the file again and forgets the tests in it, or brings its own.
#[test]
fn a_candidate_that_takes_the_protected_tests_out_gets_no_pass() {
    let wrong = with_module(WRONG);
    let project = Project::new(
        "cargo-taken-out",
        &[(LIB, &wrong), ("src/tests.rs", MODULE)],
    );
    let own = format!(
        "{RIGHT}#[cfg(test)]\nmod tests {{\n    #[test]\n    fn adds_one() {{}}\n    #[test]\n    fn adds_two() {{}}\n}}\n"
    );
    for code in [RIGHT, &own] {
        let (outcome, says) = says(&project.verdict(&[(LIB, code)]));
        assert_eq!(outcome, Outcome::Fail, "{says}");
        assert!(says.ends_with("as ok: adds_one, adds_two"), "{says}");
    }
}

#[test]
fn a_test_for_another_machine_needs_a_review() {
    let one = "#[test]\n#[cfg(windows)]\nfn there() {}\n#[test]\nfn here() {}\n";
    let project = Project::new("cargo-condition", &[(SECOND, one)]);
    needs_a_review(&project, "tests/second.rs (no test program has there)");
    let all = "#![cfg(windows)]\n#[test]\nfn there() {}\n";
    let project = Project::new("cargo-condition-all", &[(SECOND, all)]);
    needs_a_review(
        &project,
        "tests/second.rs (no test ran under the name of its module)",
    );
}

/// A `harness = false` program and the doc tests alone say nothing about each test.
#[test]
fn a_run_whose_tests_nobody_can_name_needs_a_review() {
    let manifest =
        format!("{MANIFEST}[[test]]\nname = \"own\"\npath = \"own/main.rs\"\nharness = false\n");
    let own = [
        ("Cargo.toml", &*manifest),
        ("own/main.rs", "fn main() {}\n"),
    ];
    let project = Project::new("cargo-harness", &own);
    needs_a_review(
        &project,
        "the parts of the output do not fit the test programs",
    );

    let project = Project::new("cargo-only-doc", &[]).with("cargo test --offline --doc");
    needs_a_review(&project, "Cargo does not list doc tests");
}
