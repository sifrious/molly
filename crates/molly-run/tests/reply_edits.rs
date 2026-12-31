//! Which files the exact edits of a reply write. Exact edits are what a task asks for unless it
//! sets `"bounded_edit": false`: text to find once in a file of the base and the text that takes
//! its place, and whole contents only for a file that the base does not have.

use molly_run::Task;
use molly_run::reply::{FileEdit, edits_on, wants_json};
use serde_json::{Value, json};

const LIB: &str = "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n\npub fn sub(a: i32, b: i32) -> i32 {\n    a - b\n}\n";

fn task(bounded_edit: Option<Value>) -> Task {
    let mut task = json!({
        "id": "t", "title": "t", "description": "d", "repo": "calc",
        "symbols": [], "acceptance": [],
        "authorized_files": ["src/lib.rs", "src/new.rs", "src/empty.rs", "src/data.bin"],
        "protected": ["tests/**"],
        "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 180}]
    });
    if let Some(bounded_edit) = bounded_edit {
        task["bounded_edit"] = bounded_edit;
    }
    serde_json::from_value(task).expect("task")
}

/// The base: one source file, one empty file, one file that is not text, and a protected test
/// that nothing may read.
fn base(path: &str) -> Option<Vec<u8>> {
    match path {
        "src/lib.rs" => Some(LIB.as_bytes().to_vec()),
        "src/empty.rs" => Some(Vec::new()),
        "src/data.bin" => Some(vec![0xff, 0xfe]),
        "src/new.rs" => None,
        other => panic!("{other} is outside the task and was read"),
    }
}

fn read(reply: &Value) -> Result<Vec<FileEdit>, Vec<String>> {
    edits_on(&task(None), &reply.to_string(), 65_536, &base)
}

fn file(path: &str, content: &str) -> FileEdit {
    FileEdit {
        path: path.to_owned(),
        content: content.to_owned(),
    }
}

#[test]
fn edits_are_applied_in_turn_and_a_new_file_is_whole() {
    assert!(wants_json(&task(None)));
    assert!(wants_json(&task(Some(json!(true)))));
    let reply = json!({
        "summary": "Add in add.",
        "edits": [
            {"path": "src/lib.rs", "find": "i32 {\n    a - b\n}\n\npub fn sub", "replace": "i32 {\n    a + b\n}\n\npub fn sub"},
            // Found once only after the edit before it.
            {"path": "src/lib.rs", "find": "a - b", "replace": "a.wrapping_sub(b)"},
        ],
        "new_files": [
            {"path": "src/new.rs", "content": "pub fn new() {}\n"},
            {"path": "src/empty.rs", "content": "pub fn empty() {}\n"},
        ],
    });
    let lib = LIB
        .replacen("a - b", "a + b", 1)
        .replace("a - b", "a.wrapping_sub(b)");
    assert_eq!(
        read(&reply),
        Ok(vec![
            file("src/lib.rs", &lib),
            file("src/new.rs", "pub fn new() {}\n"),
            file("src/empty.rs", "pub fn empty() {}\n"),
        ])
    );
}

#[test]
fn an_anchor_that_is_missing_ambiguous_empty_or_unchanged_is_refused() {
    let one = |find: &str, replace: &str| {
        read(&json!({"edits": [{"path": "src/lib.rs", "find": find, "replace": replace}]}))
            .expect_err("refused")
    };
    assert_eq!(
        one("a * b", "a + b"),
        ["edit_anchor_missing: src/lib.rs (edit 1); find must be copied exactly from the file"]
    );
    // White space counts: the file has four spaces.
    assert!(one("\ta - b", "\ta + b")[0].starts_with("edit_anchor_missing: "));
    assert_eq!(
        one("a - b", "a + b"),
        [
            "edit_anchor_ambiguous: src/lib.rs (edit 1); find occurs more than once, so copy more of the lines around it"
        ]
    );
    assert_eq!(one("", "x"), ["edit_anchor_empty: src/lib.rs (edit 1)"]);
    assert_eq!(
        one("pub fn add", "pub fn add"),
        ["edit_no_change: src/lib.rs (edit 1)"]
    );
    // One refusal refuses the reply: nothing of it is written.
    let mixed = read(&json!({"edits": [
        {"path": "src/lib.rs", "find": "pub fn add", "replace": "pub fn plus"},
        {"path": "src/lib.rs", "find": "nowhere", "replace": "x"},
    ]}));
    assert_eq!(
        mixed,
        Err(vec![
            "edit_anchor_missing: src/lib.rs (edit 2); find must be copied exactly from the file"
                .to_owned()
        ])
    );
}

#[test]
fn a_file_that_exists_is_never_replaced_whole() {
    let whole =
        read(&json!({"new_files": [{"path": "src/lib.rs", "content": "pub fn add() {}\n"}]}));
    assert_eq!(
        whole,
        Err(vec![
            "full_file_replacement: src/lib.rs exists; change it with edits".to_owned()
        ])
    );
    // Nor through an edit that finds all of it.
    let long = "line\n".repeat(9);
    let base = |_: &str| Some(long.clone().into_bytes());
    let reply = json!({"edits": [{"path": "src/lib.rs", "find": long, "replace": "other\n"}]});
    assert_eq!(
        edits_on(&task(None), &reply.to_string(), 65_536, &base),
        Err(vec![
            "full_file_replacement: src/lib.rs (edit 1) finds the whole file; change only the lines that differ"
                .to_owned()
        ])
    );
    // The files envelope and a bare file are not exact edits.
    let envelope = json!({"summary": "s", "files": [{"path": "src/lib.rs", "content": "x"}]});
    assert!(read(&envelope).expect_err("refused")[0].starts_with("reply_not_edits: "));
    let bare = edits_on(&task(None), "pub fn add() {}\n", 65_536, &base);
    assert!(bare.expect_err("refused")[0].starts_with("reply_not_edits: "));
    assert_eq!(
        read(&json!({})),
        Err(vec!["reply_names_no_edit".to_owned()])
    );
    assert_eq!(
        read(&json!({"edits": [], "new_files": []})),
        Err(vec!["reply_names_no_edit".to_owned()])
    );
}

#[test]
fn a_target_that_is_missing_or_not_text_is_refused_and_a_path_outside_the_task_is_not_read() {
    let on = |path: &str| read(&json!({"edits": [{"path": path, "find": "a", "replace": "b"}]}));
    assert_eq!(
        on("src/new.rs"),
        Err(vec![
            "edit_target_missing: src/new.rs does not exist; give its contents in new_files"
                .to_owned()
        ])
    );
    assert_eq!(
        on("src/data.bin"),
        Err(vec!["edit_target_not_text: src/data.bin".to_owned()])
    );
    // The scope check that follows refuses these by name. Nothing of them is read here.
    for outside in ["tests/arith.rs", "../outside.rs", "src/other.rs"] {
        assert_eq!(on(outside), Ok(vec![file(outside, "")]), "{outside}");
    }
    let new = read(&json!({"new_files": [{"path": "tests/new.rs", "content": "x"}]}));
    assert_eq!(new, Ok(vec![file("tests/new.rs", "x")]));
}

#[test]
fn the_size_limit_counts_the_file_that_the_edits_make() {
    let reply =
        json!({"edits": [{"path": "src/lib.rs", "find": "pub fn add", "replace": "pub fn plus"}]});
    let made = LIB.len() + 1;
    assert_eq!(
        edits_on(&task(None), &reply.to_string(), made - 1, &base),
        Err(vec![format!(
            "file_too_large: src/lib.rs ({made} bytes, at most {})",
            made - 1
        )])
    );
    assert!(edits_on(&task(None), &reply.to_string(), made, &base).is_ok());
}

/// `"bounded_edit": false` keeps the replies from before the default: the code block is the file.
#[test]
fn a_task_that_opts_out_is_read_as_whole_files() {
    let task = task(Some(json!(false)));
    assert!(wants_json(&task), "four files ask for the files envelope");
    let never = |path: &str| -> Option<Vec<u8>> { panic!("{path} was read") };
    let envelope = json!({"summary": "s", "files": [{"path": "src/lib.rs", "content": "x"}]});
    assert_eq!(
        edits_on(&task, &envelope.to_string(), 65_536, &never),
        Ok(vec![file("src/lib.rs", "x")])
    );
}
