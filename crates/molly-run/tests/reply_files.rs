//! Which files a reply writes: the code block itself for a task with one authorized file, and
//! the files envelope for a task with more. A reply that is not what the task asked for is
//! refused, never read some other way.

use molly_run::Task;
use molly_run::reply::{FileEdit, MAX_FILE_BYTES, edits, edits_within, wants_files};
use serde_json::json;

fn task(authorized: &[&str]) -> Task {
    serde_json::from_value(json!({
        "id": "t", "title": "t", "description": "d", "repo": "calc",
        "symbols": [], "acceptance": [],
        "authorized_files": authorized,
        "protected": ["tests/**"],
        "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 180}]
    }))
    .expect("task")
}

fn edit(path: &str, content: &str) -> FileEdit {
    FileEdit {
        path: path.to_owned(),
        content: content.to_owned(),
    }
}

#[test]
fn with_one_authorized_file_the_code_is_that_file() {
    let task = task(&["src/lib.rs"]);
    assert!(!wants_files(&task));
    // Also when it looks like an envelope: the task decides, not the reply.
    let code = r#"{"files": [{"path": "tests/arith.rs", "content": "x"}]}"#;
    assert_eq!(edits(&task, code), Ok(vec![edit("src/lib.rs", code)]));
}

#[test]
fn with_more_authorized_files_the_code_is_the_envelope() {
    let task = task(&["src/lib.rs", "src/two.rs"]);
    assert!(wants_files(&task));
    let code = json!({
        "summary": "Both",
        "files": [
            {"path": "src/two.rs", "content": "b\n```\nstill b\n"},
            {"path": "src/lib.rs", "content": ""}
        ]
    })
    .to_string();
    assert_eq!(
        edits(&task, &format!("{code}\n")),
        Ok(vec![
            edit("src/two.rs", "b\n```\nstill b\n"),
            edit("src/lib.rs", "")
        ])
    );
}

/// The paths are read as they are written. Whether they may be written is the workspace's
/// question, so a path named twice comes back twice, and the workspace refuses it.
#[test]
fn the_envelope_keeps_every_path_as_written() {
    let task = task(&["src/lib.rs", "src/two.rs"]);
    let code = json!({"summary": "s", "files": [
        {"path": "src/lib.rs", "content": "a"},
        {"path": "../x", "content": "b"},
        {"path": "src/lib.rs", "content": "c"}
    ]})
    .to_string();
    assert_eq!(
        edits(&task, &code),
        Ok(vec![
            edit("src/lib.rs", "a"),
            edit("../x", "b"),
            edit("src/lib.rs", "c")
        ])
    );
}

#[test]
fn a_reply_that_is_not_the_envelope_is_refused() {
    let task = task(&["src/lib.rs", "src/two.rs"]);
    for code in [
        // The new contents of one file, as for a task with one.
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
        // Cut off in the middle.
        r#"{"files": [{"path": "src/lib.rs", "content": "pub fn a"#,
        r#"{"files": [{"path": "src/lib.rs", "content": "a"}, {"path": "src/two.rs""#,
        // A key that the envelope does not have, at either level.
        r#"{"summary": "s", "files": [], "mode": "755"}"#,
        r#"{"files": [{"path": "src/lib.rs", "content": "a", "mode": "120000"}]}"#,
        // A key twice in one file, a path without contents, a value of another type.
        r#"{"files": [{"path": "src/lib.rs", "path": "src/two.rs", "content": "a"}]}"#,
        r#"{"files": [{"path": "src/lib.rs"}]}"#,
        r#"{"files": [{"path": "src/lib.rs", "content": null}]}"#,
        r#"{"files": {"path": "src/lib.rs", "content": "a"}}"#,
        r#"{"summary": 3, "files": [{"path": "src/lib.rs", "content": "a"}]}"#,
        // No summary, or one with nothing in it: PHP refuses both.
        r#"{"files": [{"path": "src/lib.rs", "content": "a"}]}"#,
        r#"{"summary": " \n", "files": [{"path": "src/lib.rs", "content": "a"}]}"#,
        // Text after the object.
        r#"{"files": [{"path": "src/lib.rs", "content": "a"}]} and src/two.rs"#,
        "",
    ] {
        let refused = edits(&task, code).expect_err(code);
        assert_eq!(refused.len(), 1, "{code}");
        assert!(
            refused[0].starts_with("reply_not_files_envelope: "),
            "{code}: {refused:?}"
        );
    }
}

#[test]
fn an_envelope_with_no_file_is_refused() {
    let task = task(&["src/lib.rs", "src/two.rs"]);
    assert_eq!(
        edits(&task, r#"{"summary": "nothing to do", "files": []}"#),
        Err(vec!["reply_names_no_file".to_owned()])
    );
}

/// A key twice is refused at either level, and so is text after the object; JSON parsers that
/// keep the last value would read another reply than the one that was written.
#[test]
fn a_key_twice_or_text_after_the_envelope_is_refused() {
    let task = task(&["src/lib.rs", "src/two.rs"]);
    for code in [
        r#"{"summary": "s", "files": [{"path": "src/lib.rs", "content": "a"}], "files": [{"path": "src/two.rs", "content": "b"}]}"#,
        r#"{"summary": "s", "summary": "t", "files": [{"path": "src/lib.rs", "content": "a"}]}"#,
        r#"{"summary": "s", "files": [{"path": "src/lib.rs", "content": "a", "content": "b"}]}"#,
        "{\"summary\": \"s\", \"files\": [{\"path\": \"src/lib.rs\", \"content\": \"a\"}]}\n```\nmore",
        r#"{"summary": "s", "files": [{"path": "src/lib.rs", "content": "a"}]}{"summary": "t", "files": []}"#,
    ] {
        let refused = edits(&task, code).expect_err(code);
        assert!(
            refused[0].starts_with("reply_not_files_envelope: "),
            "{code}: {refused:?}"
        );
    }
}

#[test]
fn a_file_over_the_limit_is_refused() {
    let task = task(&["src/lib.rs", "src/two.rs"]);
    let code = |size: usize| {
        json!({"summary": "s", "files": [
            {"path": "src/lib.rs", "content": "a".repeat(size)},
            {"path": "src/two.rs", "content": "b"}
        ]})
        .to_string()
    };
    assert!(edits(&task, &code(MAX_FILE_BYTES)).is_ok());
    assert_eq!(
        edits(&task, &code(MAX_FILE_BYTES + 1)),
        Err(vec![format!(
            "file_too_large: src/lib.rs ({} bytes, at most {MAX_FILE_BYTES})",
            MAX_FILE_BYTES + 1
        )])
    );
    assert_eq!(
        edits_within(&task, &code(11), 10),
        Err(vec![
            "file_too_large: src/lib.rs (11 bytes, at most 10)".to_owned()
        ])
    );
    // One file too.
    let one = self::task(&["src/lib.rs"]);
    assert!(edits(&one, &"x".repeat(MAX_FILE_BYTES + 1)).is_err());
}

/// A blocker quotes at most 200 characters of what the model wrote.
#[test]
fn a_parse_error_is_cut_short() {
    let task = task(&["src/lib.rs", "src/two.rs"]);
    let key = "k".repeat(5000);
    let code = format!("{{\"summary\": \"s\", \"{key}\": 1, \"files\": []}}");
    let refused = edits(&task, &code).expect_err("unknown key");
    assert!(refused[0].len() < 300, "{}", refused[0].len());
    assert!(refused[0].ends_with(" bytes)"), "{}", refused[0]);
}
