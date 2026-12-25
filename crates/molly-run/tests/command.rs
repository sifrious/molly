//! A command is read back from a journal entry, so the entry does not have to store its
//! key, the digest of its inputs or its receipt name.

use molly_run::command::Command;
use serde_json::{Value, json};

fn model() -> Command {
    Command::ModelRequest {
        attempt: 2,
        stage: "repair".to_owned(),
        prompt_sha256: "ab".repeat(32),
        tier: None,
    }
}

fn verify() -> Command {
    Command::Verify {
        attempt: 12,
        diff_sha256: "cd".repeat(32),
    }
}

fn entry(command: &Command) -> Value {
    json!({"phase": "intent", "command": command.kind(), "inputs": command.inputs(), "epoch": 1})
}

#[test]
fn a_command_is_read_back_from_its_entry() {
    for command in [model(), verify(), Command::Conclude] {
        assert_eq!(Command::parse(&entry(&command)), Some(command));
    }
}

#[test]
fn the_order_of_stored_inputs_does_not_change_the_key() {
    let stored = json!({
        "phase": "result",
        "command": "model_request",
        "inputs": {"prompt_sha256": "ab".repeat(32), "stage": "repair", "attempt": 2},
    });
    let command = Command::parse(&stored).expect("command");
    assert_eq!(command.key("run-a"), model().key("run-a"));
}

#[test]
fn keys_are_stable_per_run_and_differ_by_input() {
    let first = Command::ModelRequest {
        attempt: 1,
        stage: "repair".to_owned(),
        prompt_sha256: "ab".repeat(32),
        tier: None,
    };
    assert_eq!(model().key("run-a"), model().key("run-a"));
    assert_ne!(model().key("run-a"), model().key("run-b"));
    assert_ne!(model().key("run-a"), first.key("run-a"));
    assert_ne!(model().key("run-a"), verify().key("run-a"));
}

#[test]
fn an_entry_without_a_complete_command_names_none() {
    for entry in [
        json!({"phase": "tracker", "subject": "started"}),
        json!({"phase": "intent", "command": "shell", "inputs": {"attempt": 1}}),
        json!({"phase": "intent", "command": "verify"}),
        json!({"phase": "intent", "command": "verify", "inputs": {"attempt": 1}}),
        json!({"phase": "intent", "command": "verify", "inputs": {"attempt": "1", "diff_sha256": "cd"}}),
        json!({"phase": "intent", "command": "verify", "inputs": {"attempt": -1, "diff_sha256": "cd"}}),
        json!({"phase": "intent", "command": "model_request", "inputs": {"attempt": 1, "stage": "implement"}}),
        json!({"phase": "intent", "command": "model_request", "inputs": {"attempt": 1, "prompt_sha256": "ab"}}),
        json!(null),
    ] {
        assert_eq!(Command::parse(&entry), None, "{entry}");
    }
}

#[test]
fn receipt_names_come_from_the_command() {
    assert_eq!(model().receipt_name(), "model-002");
    assert_eq!(verify().receipt_name(), "verify-012");
    assert_eq!(Command::Conclude.receipt_name(), "finalize");
    assert_eq!(model().interrupted_receipt_name(3), "interrupted-002-e3");
}
