//! Secrets for the tests about evidence. They are made while a test runs, so no file of
//! this repository holds text with the shape of a token.

use molly_run::command::Command;
use molly_run::entry::result;
use serde_json::{Value, json};

/// A token that its shape alone gives away.
pub fn token() -> String {
    format!("ghp_{}", "a1".repeat(18))
}

/// A value that only the name of its variable makes a secret.
pub const PASSWORD_VARIABLE: &str = "PROBE_PASSWORD";

pub fn password() -> String {
    "value-without-shape-".repeat(2)
}

/// No eight bytes of `secret` in a row are in `text`.
#[track_caller]
pub fn assert_no_piece(text: &str, secret: &str) {
    for start in 0..=secret.len() - 8 {
        let piece = &secret[start..start + 8];
        assert!(!text.contains(piece), "{piece:?} is in {text}");
    }
}

/// A reply with the function `add` that returns `sum`, and both secrets in its comments, as
/// the exact edit that a task asks for by default.
pub fn reply(sum: &str) -> &'static str {
    let (token, password) = (token(), password());
    let edits = serde_json::json!({"edits": [{
        "path": "src/lib.rs",
        "find": "/// Returns the sum of `a` and `b`.\npub fn add(a: i64, b: i64) -> i64 {\n    a - b",
        "replace": format!("/// Returns the sum of `a` and `b`. {password}\n// {token}\npub fn add(a: i64, b: i64) -> i64 {{\n    {sum}"),
    }]});
    format!("```json\n{edits}\n```\n").leak()
}

/// Both secrets are in `text`.
#[track_caller]
pub fn assert_raw(text: &str) {
    assert!(
        text.contains(&token()) && text.contains(&password()),
        "{text}"
    );
}

/// No piece of either secret is in `text`.
#[track_caller]
pub fn assert_clean(text: &str) {
    assert_no_piece(text, &token());
    assert_no_piece(text, &password());
}

/// The journal of a finished run with one reply and one verdict.
pub fn finished(reply: &Value, diff: &str, verdict: &Value) -> Vec<Value> {
    let ask = Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: "p".to_owned(),
        tier: None,
    };
    let verify = Command::Verify {
        attempt: 1,
        diff_sha256: "d".to_owned(),
    };
    let summary = json!({"verdict": verdict["outcome"], "attempts": 1});
    vec![
        json!({"phase": "started", "task_sha256": "t", "workflow_sha256": "w"}),
        json!({"phase": "base_frozen", "base": "b"}),
        result(&ask, reply),
        result(&verify, &json!({"diff": diff, "verdict": verdict})),
        result(&Command::Conclude, &summary),
    ]
}
