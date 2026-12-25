//! `molly-core loop`: the commands of `molly-loop`, answered by the binary that callers run.

use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Output, Stdio};

const EXAMPLE: &str = include_str!("../../molly-loop/tests/fixtures/queue-reply.json");

fn call(arguments: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A usage error exits before it reads, so a closed pipe is fine here.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn printed(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn check_and_next_answer_for_a_run() {
    let example: Value = serde_json::from_str(EXAMPLE).unwrap();
    let mut run = example["run"].clone();
    let entries = run["entries"].take();
    run["entries"] = json!([entries[0]]);
    let input = json!({"run": run, "record": entries[1]["record"], "texts": example["texts"]});

    let checked = call(&["loop", "check"], &input.to_string());
    assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    let checked = printed(&checked);
    assert_eq!(checked["accepted"], true);
    assert_eq!(checked["next"]["step"], "statement");

    let next = json!({"run": run, "texts": example["texts"]}).to_string();
    let next = printed(&call(&["loop", "next"], &next));
    assert_eq!(next["next"]["step"], "evidence");
}

#[test]
fn a_refused_document_exits_1_and_an_unknown_command_exits_2() {
    let refused = call(&["loop", "check"], "not json");
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(printed(&refused)["status"], "refused");
    for arguments in [
        &["loop"][..],
        &["loop", "shrug"],
        &["loop", "next", "extra"],
    ] {
        let output = call(arguments, "{}");
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty());
    }
}
