use super::*;
use crate::testing::Dir;

fn task() -> Task {
    let task = json!({
        "id": "t", "title": "T", "description": "D", "repo": "repo",
        "symbols": ["parse", "render"], "acceptance": [],
        "authorized_files": ["src/lib.rs", "tests/both.rs"],
        "protected": [
            "Cargo.toml", "src/contests.rs", "src/guard.rs", "src/parser/tests.rs",
            "crates/a/tests/golden.tsv", "crates/a/tests/two.rs", "web/**", "tests/both.rs",
            "tests/p.rs", "tests/q.rs",
        ],
        "verification": [],
    });
    serde_json::from_value(task).expect("task")
}

/// A file with its text, or with the reason why there is none.
type Read = (Reference, Result<String, String>);

fn whole(path: &str) -> Reference {
    Reference {
        path: path.to_owned(),
        lines: None,
    }
}

fn files(files: &[(&str, &str)]) -> Vec<Read> {
    files
        .iter()
        .map(|(path, content)| (whole(path), Ok((*content).to_owned())))
        .collect()
}

fn names(files: &[&str]) -> Vec<String> {
    files.iter().map(|file| (*file).to_owned()).collect()
}

fn paths(pack: &[PackItem]) -> Vec<&str> {
    pack.iter().map(|item| item.path.as_str()).collect()
}

/// The names of the files that are worth reading, with the lines of a reference.
fn listed(task: &Task, base: &[String]) -> Vec<String> {
    let files = candidates(task, base);
    files.iter().map(ToString::to_string).collect()
}

/// The names in the base are sorted by path, and each group keeps that order.
#[test]
fn the_protected_tests_come_after_the_authorized_files_and_before_the_rest() {
    let base = names(&[
        "Cargo.toml",
        "contests/a.rs",
        "crates/a/tests/golden.tsv",
        "crates/a/tests/one.rs",
        "crates/a/tests/two.rs",
        "src/contests.rs",
        "src/guard.rs",
        "src/lib.rs",
        "src/other.rs",
        "src/other/tests.rs",
        "src/parser/tests.rs",
        "tests.rs",
        "tests/a.rs",
        "tests/both.rs",
        "tests/p.rs",
        "web/app.php",
        "web/tests/deep/b.php",
        "web/tests/style.css",
    ]);
    assert_eq!(
        listed(&task(), &base),
        [
            // the files that the patch may change, as the task lists them
            "src/lib.rs",
            "tests/both.rs",
            // the protected test files
            "crates/a/tests/two.rs",
            "src/parser/tests.rs",
            "tests/p.rs",
            "web/tests/deep/b.php",
            // everything else below a tests directory
            "crates/a/tests/golden.tsv",
            "crates/a/tests/one.rs",
            "tests/a.rs",
            "web/tests/style.css",
        ]
    );
    assert_eq!(
        listed(&task(), &[]),
        ["src/lib.rs", "tests/both.rs"],
        "an authorized file is read even when the base does not have it"
    );
}

/// A task can protect more tests than it runs. Those that have to run come first, and the others
/// have to name a symbol of the task like every other file.
#[test]
fn the_tests_that_have_to_run_come_before_the_other_protected_ones() {
    let mut task = task();
    let base = names(&[
        "src/guard.rs",
        "tests/a.rs",
        "tests/p.rs",
        "tests/q.rs",
        "web/a.php",
        "web/tests/b.php",
        "web/tests/style.css",
    ]);
    task.required_tests = Some(names(&["src/guard.rs", "tests/q.rs", "web/**"]));
    assert_eq!(
        listed(&task, &base)[2..],
        [
            // each test file that an entry selects, wherever it is
            "src/guard.rs",
            "tests/q.rs",
            "web/a.php",
            "web/tests/b.php",
            // the rest, with a protected test that does not have to run
            "tests/a.rs",
            "tests/p.rs",
            "web/tests/style.css",
        ]
    );
    task.required_tests = Some(Vec::new());
    assert_eq!(
        listed(&task, &base)[2..],
        [
            "tests/a.rs",
            "tests/p.rs",
            "tests/q.rs",
            "web/tests/b.php",
            "web/tests/style.css",
        ],
        "an empty list selects nothing, and no list selects the protected tests"
    );
}

#[test]
fn each_file_is_chosen_for_a_reason_or_left_out() {
    let (pack, dropped) = choose(
        &task(),
        files(&[
            ("src/lib.rs", "pub fn nothing() {}"),
            ("tests/both.rs", "parse();"),
            ("src/parser/tests.rs", "no symbol of the task"),
            ("tests/p.rs", "parse();"),
            ("crates/a/tests/golden.tsv", "render"),
            ("crates/a/tests/one.rs", "render(); parse();"),
            ("tests/a.rs", "unrelated"),
            ("web/tests/style.css", "unrelated"),
        ]),
        1000,
    );
    let reasons: Vec<(&str, &str)> = pack
        .iter()
        .map(|item| (item.path.as_str(), item.reason.as_str()))
        .collect();
    let authorized = "authorized file: the only file the patch may change";
    let protected = "protected test file";
    assert_eq!(
        reasons,
        [
            ("src/lib.rs", authorized),
            ("tests/both.rs", authorized),
            ("src/parser/tests.rs", protected),
            ("tests/p.rs", protected),
            (
                "crates/a/tests/golden.tsv",
                "file below tests/ that mentions `render`"
            ),
            (
                "crates/a/tests/one.rs",
                "file below tests/ that mentions `parse`, `render`"
            ),
        ]
    );
    assert_eq!(pack[5].content, "render(); parse();");
    assert!(dropped.is_empty(), "a file without a reason is not dropped");
}

#[test]
fn a_file_over_the_budget_is_dropped_and_a_smaller_one_still_fits() {
    let (pack, dropped) = choose(
        &task(),
        files(&[
            ("src/lib.rs", "12345"),
            ("tests/p.rs", "more than two tokens"),
            ("tests/q.rs", "1234"),
            ("tests/a.rs", "parse"),
        ]),
        4,
    );
    // Four bytes are one token, and a part of a token counts as a whole one.
    assert_eq!(paths(&pack), ["src/lib.rs", "tests/q.rs"]);
    let over = "over max_context_tokens";
    assert_eq!(
        dropped,
        [
            json!({"path": "tests/p.rs", "reason": over, "tokens": 5}),
            json!({"path": "tests/a.rs", "reason": over, "tokens": 2})
        ]
    );
}

#[test]
fn the_budget_is_spent_to_the_last_token() {
    let exact = files(&[("src/lib.rs", "12345678"), ("tests/a.rs", "parse...")]);
    let (pack, dropped) = choose(&task(), exact.clone(), 4);
    assert_eq!(paths(&pack), ["src/lib.rs", "tests/a.rs"]);
    assert!(dropped.is_empty());
    assert_eq!(paths(&choose(&task(), exact, 3).0), ["src/lib.rs"]);
}

/// An empty file in the prompt would tell the model that there is nothing in it.
#[test]
fn a_file_without_content_is_dropped_for_the_reason_that_it_has() {
    let mut files = files(&[("tests/both.rs", "12345"), ("tests/q.rs", "1234")]);
    for (path, reason) in [
        ("src/lib.rs", "one reason"),
        ("tests/p.rs", "another reason"),
        ("tests/a.rs", "one reason"),
    ] {
        files.insert(0, (whole(path), Err(reason.to_owned())));
    }
    let (pack, dropped) = choose(&task(), files, 3);
    assert_eq!(paths(&pack), ["tests/both.rs", "tests/q.rs"]);
    assert_eq!(
        dropped,
        [
            json!({"path": "tests/p.rs", "reason": "another reason"}),
            json!({"path": "src/lib.rs", "reason": "one reason"}),
        ],
        "tests/a.rs has no symbol that could be found, so it has no reason to be there"
    );
}

/// The model can write a file that is not there yet, so it gets that one as an empty file.
#[test]
fn a_missing_file_is_empty_and_one_that_cannot_be_read_is_no_text() {
    let dir = Dir::new("pack");
    for (path, bytes) in [
        ("tests/p.rs", &b"// caf\xe9"[..]),
        ("tests/q.rs", "// caf\u{e9}".as_bytes()),
        ("tests/both.rs/a", b"both.rs is a directory"),
    ] {
        let path = dir.0.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, bytes).expect("write");
    }

    let base = names(&["tests/both.rs/a", "tests/p.rs", "tests/q.rs"]);
    let (pack, dropped) = retrieve(&dir.0, &dir.0, &base, &task(), 1000);
    let seen: Vec<(&str, &str)> = pack
        .iter()
        .map(|item| (item.path.as_str(), item.content.as_str()))
        .collect();
    assert_eq!(seen, [("src/lib.rs", ""), ("tests/q.rs", "// caf\u{e9}")]);
    let no_text = |path: &str| json!({"path": path, "reason": "not valid text"});
    assert_eq!(dropped, [no_text("tests/both.rs"), no_text("tests/p.rs")]);
}

/// The copy of the repository has a file that `.gitignore` names, and the base has not. A patch
/// would call it new, and the model would write it without having seen it.
#[test]
fn a_file_that_only_the_copy_has_is_dropped_and_one_that_is_nowhere_is_empty() {
    let dir = Dir::new("pack-copy");
    let (checkout, copy) = (dir.0.join("checkout"), dir.0.join("copy"));
    for (root, path) in [
        (&copy, "src/lib.rs"),
        (&copy, "tests/q.rs"),
        (&checkout, "tests/q.rs"),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, "// here").expect("write");
    }

    let base = names(&["tests/q.rs"]);
    let (pack, dropped) = retrieve(&checkout, &copy, &base, &task(), 1000);
    let seen: Vec<(&str, &str)> = pack
        .iter()
        .map(|item| (item.path.as_str(), item.content.as_str()))
        .collect();
    assert_eq!(seen, [("tests/both.rs", ""), ("tests/q.rs", "// here")]);
    assert_eq!(
        dropped,
        [json!({"path": "src/lib.rs", "reason": "left out by .gitignore"})]
    );
}

/// A name can have more than one line, and the caller gives every name as it is.
#[test]
fn a_test_with_an_unusual_name_is_chosen() {
    let mut task = task();
    task.protected = names(&["tests/**"]);
    let base = names(&[
        "tests/a \"quote\".rs",
        "tests/a space.rs",
        "tests/two\nlines.rs",
        "tests/u\u{308}mlaut.rs",
        "tests/\u{fc}mlaut.rs",
    ]);
    let chosen = listed(&task, &base);
    assert_eq!(chosen[2..], base);
}

/// Only these are named to the model. It can do without another file.
#[test]
fn the_protected_tests_that_did_not_fit_are_known() {
    let dropped = [
        json!({"path": "src/lib.rs", "reason": "over max_context_tokens", "tokens": 9}),
        json!({"path": "tests/p.rs", "reason": "over max_context_tokens", "tokens": 9}),
        json!({"path": "web/tests/deep/b.php", "reason": "over max_context_tokens", "tokens": 9}),
        json!({"path": "crates/a/tests/golden.tsv", "reason": "over max_context_tokens", "tokens": 9}),
        json!({"path": "tests/a.rs", "reason": "over max_context_tokens", "tokens": 9}),
    ];
    assert_eq!(
        unseen_tests(&task(), &dropped),
        ["tests/p.rs", "web/tests/deep/b.php"]
    );
    assert!(unseen_tests(&task(), &dropped[3..]).is_empty());
}

mod references;
