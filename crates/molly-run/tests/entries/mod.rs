//! Literal journal entries, so each test shows exactly what an answer rests on.
#![allow(dead_code)]

use molly_run::command::Command;
use serde_json::{Value, json};

pub const PROMPT: &str = "aaaa";
pub const DIFF: &str = "bbbb";

pub fn implement() -> Command {
    Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: PROMPT.to_owned(),
        tier: None,
    }
}

/// Number the entries and give each a time, as the journal does.
pub fn journal(bodies: &[Value]) -> Vec<Value> {
    bodies
        .iter()
        .enumerate()
        .map(|(seq, body)| {
            let mut entry = body.clone();
            entry["seq"] = json!(seq);
            entry["at_ms"] = json!(1000 + 10 * seq);
            entry
        })
        .collect()
}

pub fn acquired() -> Value {
    json!({"phase": "lease_acquired", "holder": {"pid": 7, "node": "local"}, "ttl_ms": 30000, "epoch": 1})
}

pub fn started() -> Value {
    json!({"phase": "started", "task_sha256": "tttt", "workflow_sha256": "wwww", "epoch": 1})
}

pub fn frozen(base: &str, epoch: u64) -> Value {
    json!({"phase": "base_frozen", "base": base, "epoch": epoch})
}

pub fn recovered() -> Value {
    json!({"phase": "lease_recovered", "holder": {"pid": 8, "node": "local"}, "ttl_ms": 30000, "previous_holder": {"pid": 7, "node": "local"}, "expired_at_ms": 900, "epoch": 2})
}

pub fn asked(epoch: u64) -> Value {
    json!({"phase": "intent", "command": "model_request", "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": PROMPT}, "epoch": epoch})
}

pub fn lost() -> Value {
    json!({"phase": "interrupted", "command": "model_request", "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": PROMPT}, "lost_epoch": 1, "epoch": 2})
}

pub fn replied(epoch: u64, response: &str) -> Value {
    json!({"phase": "result", "command": "model_request", "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": PROMPT}, "result": {"response": response, "prompt_tokens": 100, "request_ms": 5}, "result_sha256": "x", "epoch": epoch})
}

pub fn judged(outcome: &str) -> Value {
    json!({"phase": "result", "command": "verify", "inputs": {"attempt": 1, "diff_sha256": DIFF}, "result": {"diff": "+ a", "verdict": {"outcome": outcome}}, "result_sha256": "x", "epoch": 1})
}

pub fn concluded(verdict: &str) -> Value {
    json!({"phase": "result", "command": "conclude", "inputs": {}, "result": {"verdict": verdict, "attempts": 1, "wall_ms": 12}, "result_sha256": "x", "epoch": 2})
}

/// The same attempt with another prompt: a process with another plan asked it.
pub fn reworded(mut entry: Value) -> Value {
    entry["inputs"]["prompt_sha256"] = json!("another prompt");
    entry
}
