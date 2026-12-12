use super::*;

fn task() -> Task {
    let task = json!({
        "id": "t", "title": "T", "description": "D", "repo": "repo",
        "symbols": ["parse", "render"], "acceptance": [],
        "authorized_files": ["src/lib.rs", "tests/both.rs"],
        "protected": [], "verification": [],
    });
    serde_json::from_value(task).expect("task")
}

fn files(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(path, content)| ((*path).to_owned(), (*content).to_owned()))
        .collect()
}

fn paths(pack: &[PackItem]) -> Vec<&str> {
    pack.iter().map(|item| item.path.as_str()).collect()
}

#[test]
fn only_authorized_files_and_tests_are_read() {
    let listing =
        "Cargo.toml\nsrc/lib.rs\nsrc/other.rs\ntests/a.rs\ntests/both.rs\nvendor/tests/b.rs\n";
    assert_eq!(
        candidates(&task(), listing),
        ["src/lib.rs", "tests/both.rs", "tests/a.rs"],
        "the authorized files come first, and none is listed twice"
    );
    assert_eq!(
        candidates(&task(), ""),
        ["src/lib.rs", "tests/both.rs"],
        "an authorized file is read even when git does not list it"
    );
}

#[test]
fn each_file_is_chosen_for_a_reason_or_left_out() {
    let (pack, dropped) = choose(
        &task(),
        files(&[
            ("src/lib.rs", "pub fn nothing() {}"),
            ("tests/both.rs", "parse();"),
            ("tests/a.rs", "render(); parse();"),
            ("tests/b.rs", "render();"),
            ("tests/c.rs", "unrelated"),
        ]),
        1000,
    );
    let reasons: Vec<(&str, &str)> = pack
        .iter()
        .map(|item| (item.path.as_str(), item.reason.as_str()))
        .collect();
    let authorized = "authorized file: the only file the patch may change";
    assert_eq!(
        reasons,
        [
            ("src/lib.rs", authorized),
            ("tests/both.rs", authorized),
            ("tests/a.rs", "protected test that references `parse`"),
            ("tests/b.rs", "protected test that references `render`"),
        ]
    );
    assert_eq!(pack[2].content, "render(); parse();");
    assert!(dropped.is_empty(), "a file without a reason is not dropped");
}

#[test]
fn a_file_over_the_budget_is_dropped_and_a_smaller_one_still_fits() {
    let (pack, dropped) = choose(
        &task(),
        files(&[
            ("src/lib.rs", "12345"),
            ("tests/a.rs", "parse() and more"),
            ("tests/b.rs", "parse"),
        ]),
        4,
    );
    // Four bytes are one token, and a part of a token counts as a whole one.
    assert_eq!(paths(&pack), ["src/lib.rs", "tests/b.rs"]);
    assert_eq!(
        dropped,
        [json!({"path": "tests/a.rs", "reason": "over max_context_tokens", "tokens": 4})]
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
