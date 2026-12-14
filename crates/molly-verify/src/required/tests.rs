use super::*;

/// The files of the base in these tests.
const BASE: [&str; 11] = [
    "Cargo.toml",
    "src/guard.rs",
    "src/lib.rs",
    "src/parser/tests.rs",
    "tests/Feature/ATest.php",
    "tests/TestCase.php",
    "tests/Unit/BTest.php",
    "tests/Unit/data.json",
    "tests/arith.rs",
    "tests/data/one.json",
    "testsuite/c.rs",
];

fn list(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|entry| (*entry).to_owned()).collect()
}

/// `required` for the base above.
fn asked(protected: &[&str], required_tests: Option<&[&str]>) -> Required {
    let entries = required_tests.map(list);
    required(&list(protected), entries.as_deref(), &list(&BASE))
}

/// The blockers of `asked`.
fn blockers(protected: &[&str], required_tests: Option<&[&str]>) -> Vec<String> {
    asked(protected, required_tests).blockers
}

#[test]
fn a_test_file_is_known_by_its_path() {
    for path in [
        "tests.rs",
        "tests/a.rs",
        "tests/Feature/ATest.php",
        "tests/TestCase.php",
        "src/parser/tests.rs",
        "crates/a/tests/deep/two.rs",
    ] {
        assert!(is_test_file(path), "{path}");
    }
    for path in [
        "src/lib.rs",
        "src/contests.rs",
        "contests/a.rs",
        "src/tests.php",
        "tests/golden.tsv",
        "tests/a.rs.txt",
        "tests",
    ] {
        assert!(!is_test_file(path), "{path}");
    }
}

/// A test that is not protected could be changed by the candidate.
#[test]
fn an_entry_needs_a_protected_entry_that_covers_it() {
    let protected = list(&["tests/**", "src/guard.rs", "web", "crates/a/tests/one.rs"]);
    let covered = list(&[
        "tests/arith.rs",
        "tests/Unit/BTest.php",
        "tests/Unit/**",
        "tests/**",
        "src/guard.rs",
        "web",
    ]);
    assert_eq!(uncovered(&protected, &covered), Vec::<&str>::new());

    let open = list(&[
        "src/lib.rs",
        "web/**",
        "web/a.php",
        "src/**",
        // The one file below it is protected, but a second one would not be.
        "crates/a/tests/**",
        "testsuite/c.rs",
        "tests",
        "",
    ]);
    let names: Vec<&str> = open.iter().map(String::as_str).collect();
    assert_eq!(uncovered(&protected, &open), names);
    assert_eq!(uncovered(&[], &covered).len(), covered.len());
}

#[test]
fn without_the_list_every_protected_test_file_has_to_run() {
    let protected = list(&["tests/**", "src/guard.rs", "src/parser/tests.rs"]);
    let runs = |path: &&&str| has_to_run(&protected, None, path);
    let files: Vec<&&str> = BASE.iter().filter(runs).collect();
    assert_eq!(
        files,
        [
            &"src/parser/tests.rs",
            &"tests/Feature/ATest.php",
            &"tests/TestCase.php",
            &"tests/Unit/BTest.php",
            &"tests/arith.rs",
        ]
    );
}

/// A test can be in any file. One that the list names has to run, wherever it is.
#[test]
fn with_the_list_the_files_that_it_selects_have_to_run() {
    let protected = list(&["tests/**", "src/**"]);
    let entries = list(&["tests/Unit/**", "src/guard.rs"]);
    let runs = |path: &&&str| has_to_run(&protected, Some(&entries), path);
    let files: Vec<&&str> = BASE.iter().filter(runs).collect();
    assert_eq!(files, [&"src/guard.rs", &"tests/Unit/BTest.php"]);
    assert!(!has_to_run(&protected, Some(&[]), "tests/arith.rs"));
}

/// A protected `.rs` file outside of `tests/` can have tests too, and they count as before.
#[test]
fn without_the_list_the_tests_of_every_protected_file_count() {
    assert_eq!(
        asked(&["tests/**", "src/guard.rs", "Cargo.toml"], None),
        Required {
            files: list(&[
                "src/guard.rs",
                "tests/Feature/ATest.php",
                "tests/TestCase.php",
                "tests/Unit/BTest.php",
                "tests/arith.rs",
            ]),
            blockers: Vec::new(),
        }
    );
}

#[test]
fn with_the_list_only_the_tests_of_its_files_count() {
    let protected = ["tests/**", "src/guard.rs"];
    let files = |entries: &[&str]| {
        let required = asked(&protected, Some(entries));
        assert_eq!(required.blockers, Vec::<String>::new(), "{entries:?}");
        required.files
    };
    assert_eq!(files(&["tests/arith.rs"]), ["tests/arith.rs"]);
    assert_eq!(files(&["tests/Unit/**"]), ["tests/Unit/BTest.php"]);
    assert_eq!(
        files(&["tests/arith.rs", "src/guard.rs", "tests/arith.rs"]),
        ["src/guard.rs", "tests/arith.rs"],
        "in the order of the base, and each once"
    );
    assert_eq!(
        files(&[]),
        Vec::<String>::new(),
        "none is not the same as no list"
    );
}

/// The base is the one place that says which tests there are.
#[test]
fn a_test_that_the_base_does_not_have_is_a_blocker() {
    let missing = |path: &str| format!("required_test_missing: {path} (not in the frozen base)");
    let protected = ["tests/**", "tests/Unit/CTest.php", "src/tests.rs"];
    let by_name = [missing("tests/Unit/CTest.php"), missing("src/tests.rs")];
    assert_eq!(blockers(&protected, None), by_name);
    // A list says which tests have to run. It does not bring back a protected test.
    assert_eq!(blockers(&protected, Some(&[])), by_name);
    assert_eq!(
        blockers(
            &["tests/**", "src/later.rs"],
            Some(&["tests/no.rs", "tests/Later/**", "src/later.rs"])
        ),
        [
            missing("tests/no.rs"),
            missing("tests/Later/**"),
            missing("src/later.rs"),
        ]
    );
}

/// A file that both lists name is missing once. The entries of `required_tests` come first.
#[test]
fn a_missing_test_is_named_once() {
    let protected = ["tests/a.rs", "tests/b.rs"];
    let expected = [
        "required_test_missing: tests/b.rs (not in the frozen base)",
        "required_test_missing: tests/a.rs (not in the frozen base)",
    ];
    assert_eq!(blockers(&protected, Some(&["tests/b.rs"])), expected);
}

/// `Cargo.lock` can be protected and not there, so that nobody adds it. A pattern selects what
/// the base has, and nothing more.
#[test]
fn a_protected_entry_that_is_no_test_can_select_nothing() {
    let protected = ["Cargo.lock", "docs/**", "tests/data/two.json", "src/new.rs"];
    assert_eq!(blockers(&protected, None), Vec::<String>::new());
    assert_eq!(blockers(&protected, Some(&[])), Vec::<String>::new());
}

/// The base has these files, but none that can have a test.
#[test]
fn an_entry_without_a_file_that_can_have_tests_is_a_blocker() {
    assert_eq!(
        blockers(
            &["tests/**"],
            Some(&["tests/data/**", "tests/Unit/data.json"])
        ),
        [
            "required_test_missing: tests/data/** (no .rs or .php file)",
            "required_test_missing: tests/Unit/data.json (no .rs or .php file)",
        ]
    );
}

/// `load_task` refuses such a task. The verifier can be called without it.
#[test]
fn an_entry_that_is_not_protected_is_a_blocker() {
    assert_eq!(
        blockers(&["tests/**"], Some(&["tests/arith.rs", "src/guard.rs"])),
        ["required_test_not_protected: src/guard.rs"]
    );
    // It is not there either, and one reason is enough.
    assert_eq!(
        blockers(&["tests/**"], Some(&["src/no.rs"])),
        ["required_test_not_protected: src/no.rs"]
    );
}
