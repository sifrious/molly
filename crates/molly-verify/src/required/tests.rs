use super::*;
use crate::{Kind, VerificationCommand};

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
            "required_test_missing: tests/data/** (no .rs, .php or _test.go file)",
            "required_test_missing: tests/Unit/data.json (no .rs, .php or _test.go file)",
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

/// A task with these commands, all of which passed.
fn task(protected: &[&str], required_tests: Option<&[&str]>, commands: &[&str]) -> Task {
    let command = |words: &&str| VerificationCommand {
        cmd: list(&words.split(' ').collect::<Vec<_>>()),
        timeout_s: 60,
        kind: Kind::Test,
    };
    Task {
        id: "t".to_owned(),
        authorized_files: Vec::new(),
        protected: list(protected),
        required_tests: required_tests.map(list),
        verification: commands.iter().map(command).collect(),
    }
}

/// What `not_run` says about the task and the base above, when a test in each of these files ran.
fn left(task: &Task, with_a_test: &[&str]) -> Vec<String> {
    let base = [&BASE[..], &["tests/common.rs"]].concat();
    let entries = task.required_tests.as_deref();
    let files = required(&task.protected, entries, &list(&base)).files;
    not_run(task, &files, &with_a_test.iter().copied().collect())
}

const PEST: &str = "vendor/bin/pest tests";
const RAN: [&str; 3] = ["tests/arith.rs", "src/guard.rs", "tests/Unit/BTest.php"];

#[test]
fn a_command_runs_the_tests_of_its_language() {
    for (command, rust, php) in [
        ("cargo test --offline", true, false),
        (PEST, false, true),
        ("vendor/bin/phpunit tests", false, true),
        ("cargo clippy", false, false),
        ("vendor/bin/pint --test", false, false),
        ("composer test", false, false),
    ] {
        let task = task(&[], None, &["vendor/bin/other", command]);
        assert_eq!(
            (runs(&task, ".rs"), runs(&task, ".php")),
            (rust, php),
            "{command}"
        );
        assert!(!runs(&task, ".json"), "{command}");
    }
    assert!(!runs(&task(&[], None, &[]), ".rs"));
}

#[test]
fn nothing_is_left_when_a_command_runs_each_language() {
    for required_tests in [None, Some(&["tests/arith.rs", "tests/Unit/**"][..])] {
        let both = task(&["tests/**"], required_tests, &["cargo test", PEST]);
        assert_eq!(left(&both, &RAN), Vec::<String>::new());
    }
}

#[test]
fn a_test_file_whose_language_no_command_runs_is_named() {
    let php = "required_tests_not_run: tests/Feature/ATest.php, tests/TestCase.php, tests/Unit/BTest.php (no command runs the PHP tests)";
    let only_cargo = task(&["tests/**"], None, &["cargo test"]);
    assert_eq!(left(&only_cargo, &RAN), [php]);

    let rust =
        "required_tests_not_run: tests/arith.rs, tests/common.rs (no command runs the Rust tests)";
    let only_pest = task(&["tests/**"], None, &[PEST]);
    assert_eq!(left(&only_pest, &RAN), [rust]);

    let neither = task(&["tests/**"], None, &["composer test"]);
    assert_eq!(left(&neither, &RAN), [rust, php]);
}

/// A protected file that is no test file says nothing about what has to run. One that the list
/// names does.
#[test]
fn another_protected_file_matters_only_when_the_list_names_it() {
    let protected = ["src/**", "tests/Unit/**"];
    let mut only_pest = task(&["src/guard.rs", "tests/Unit/**"], None, &[PEST]);
    assert_eq!(left(&only_pest, &RAN), Vec::<String>::new());

    only_pest = task(
        &protected,
        Some(&["src/guard.rs", "tests/Unit/**"]),
        &[PEST],
    );
    assert_eq!(
        left(&only_pest, &RAN),
        ["required_tests_not_run: src/guard.rs (no command runs the Rust tests)"]
    );
    only_pest = task(&protected, Some(&["tests/Unit/BTest.php"]), &[PEST]);
    assert_eq!(left(&only_pest, &RAN), Vec::<String>::new());
}

#[test]
fn ten_files_are_named_and_the_others_counted() {
    let files: Vec<String> = (10..22).map(|file| format!("tests/T{file}.php")).collect();
    let only_cargo = task(&["tests/**"], None, &["cargo test"]);
    let blockers = not_run(&only_cargo, &files, &BTreeSet::new());
    let [blocker] = &blockers[..] else {
        panic!("{blockers:?}")
    };
    assert!(
        blocker
            .ends_with("tests/T18.php, tests/T19.php and 2 more (no command runs the PHP tests)"),
        "{blocker}"
    );
}

/// The list asks for a file, and no command said anything about a test in it.
#[test]
fn an_entry_without_a_test_that_ran_is_named() {
    let check = |entries: &[&str]| {
        let commands = ["cargo test", PEST];
        left(
            &task(&["tests/**", "src/**"], Some(entries), &commands),
            &RAN,
        )
    };
    for entry in [
        "tests/common.rs",
        "src/parser/**",
        "tests/TestCase.php",
        "tests/Feature/**",
    ] {
        let no_test = format!("required_tests_not_run: {entry} (no command reported a test in it)");
        assert_eq!(check(&[entry]), [no_test.as_str()]);
        assert_eq!(
            check(&["tests/arith.rs", entry, "tests/Unit/**"]),
            [no_test]
        );
    }
    // One file of the directory has a test, so another one can be a helper.
    assert_eq!(check(&["src/**", "tests/**"]), Vec::<String>::new());
}

/// A pattern can select files of two languages.
#[test]
fn a_test_in_one_language_is_enough_for_an_entry() {
    let both = task(&["tests/**"], Some(&["tests/**"]), &["cargo test", PEST]);
    for ran in ["tests/arith.rs", "tests/Unit/BTest.php"] {
        assert_eq!(left(&both, &[ran]), Vec::<String>::new(), "{ran}");
    }
    assert_eq!(
        left(&both, &[]),
        ["required_tests_not_run: tests/** (no command reported a test in it)"]
    );
}

/// Without the list nobody asked for this file, and without a command one reason is enough.
#[test]
fn a_file_without_a_test_is_named_only_for_the_list_and_a_command() {
    for (file, language, command, other) in [
        ("tests/common.rs", "Rust", "cargo test", PEST),
        ("tests/TestCase.php", "PHP", PEST, "cargo test"),
    ] {
        let without_list = task(&[file], None, &[command]);
        assert_eq!(left(&without_list, &[]), Vec::<String>::new());
        let without_command = task(&[file], Some(&[file]), &[other]);
        assert_eq!(
            left(&without_command, &[]),
            [format!(
                "required_tests_not_run: {file} (no command runs the {language} tests)"
            )]
        );
    }
    // A file of a language that no command runs is named for itself, and its entry not again.
    let both = task(&["tests/**"], Some(&["tests/**"]), &[PEST]);
    assert_eq!(
        left(&both, &[]),
        [
            "required_tests_not_run: tests/arith.rs, tests/common.rs (no command runs the Rust tests)"
        ]
    );
}

/// `required` refuses such an entry before. Here it is named as well: no command reported a test
/// in it.
#[test]
fn an_entry_that_selects_none_of_the_files_is_named() {
    for command in ["cargo test", PEST] {
        let task = task(&["tests/**"], Some(&["tests/Gone/**"]), &[command]);
        assert_eq!(
            not_run(&task, &list(&["tests/arith.rs"]), &BTreeSet::new()),
            ["required_tests_not_run: tests/Gone/** (no command reported a test in it)"]
        );
    }
}

/// Go looks for tests in every `_test.go` file, wherever it is, except in `testdata`.
#[test]
fn a_protected_go_test_has_to_run_with_go_test() {
    let base = list(&["calc/a_test.go", "calc/a.go", "calc/testdata/b_test.go"]);
    let protected = list(&["calc/**"]);
    let required = required(&protected, None, &base);
    assert_eq!(
        (required.files, required.blockers),
        (list(&["calc/a_test.go"]), Vec::new())
    );
    let mut task = Task {
        id: "t".to_owned(),
        authorized_files: Vec::new(),
        protected,
        required_tests: Some(list(&["calc/a_test.go"])),
        verification: vec![VerificationCommand {
            cmd: list(&["cargo", "test"]),
            timeout_s: 1,
            kind: Kind::Test,
        }],
    };
    let files = list(&["calc/a_test.go"]);
    assert_eq!(
        not_run(&task, &files, &BTreeSet::new()),
        ["required_tests_not_run: calc/a_test.go (no command runs the Go tests)"]
    );
    task.verification[0].cmd = list(&["go", "test", "./..."]);
    assert_eq!(
        not_run(&task, &files, &BTreeSet::new()),
        ["required_tests_not_run: calc/a_test.go (no command reported a test in it)"]
    );
    let ran = BTreeSet::from(["calc/a_test.go"]);
    assert!(not_run(&task, &files, &ran).is_empty());
}
