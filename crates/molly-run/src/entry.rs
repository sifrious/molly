//! The journal's lines: how an entry is built, chained to the one before it and checked.
//!
//! Everything here works on text and values. The file itself is read and written in
//! `journal.rs`.

use crate::atomic::effect::{self, Effect};
use crate::atomic::workflow;
use crate::command::Command;
use molly_verify::sha256_hex;
use serde_json::Value;

/// What a journal's text holds: one JSON object per line, chained by sha256, with an
/// optional torn tail at the end.
#[derive(Debug)]
pub struct Read {
    /// The parsed entries, in order.
    pub entries: Vec<Value>,
    /// The digest of the last complete line, empty when there is none.
    pub last_sha256: String,
    /// The length of the cut-off last line, 0 when there is none.
    pub torn_bytes: usize,
}

/// The shared fields of an entry: its phase, its command and its inputs, and for a loop
/// stage the workflow stage type it carries out (`uses`), which Merry's `Lifecycle` reads to
/// judge stages 8, 9 and 12. `uses` is not an input, so it changes no idempotency key.
fn body(phase: &str, command: &Command) -> Value {
    let mut body = serde_json::json!({
        "phase": phase,
        "command": command.kind(),
        "inputs": command.inputs(),
    });
    if let Some(uses) = command.uses() {
        body["uses"] = Value::from(uses);
    }
    body
}

/// Written before the command runs.
#[must_use]
pub fn intent(command: &Command) -> Value {
    body("intent", command)
}

/// Written before a model request is sent, with what is known about the request then: the
/// measurements of its exact prompt, its provider and its cost, and for the local Ollama its
/// version. A process that dies during the request leaves them for the next one to count. The
/// `request` is not an input of the command, so it changes no key, digest or receipt.
#[must_use]
pub fn request_intent(command: &Command, request: Value) -> Value {
    let mut value = intent(command);
    value["request"] = request;
    value
}

/// `lost_epoch` sent the command and died before its result.
#[must_use]
pub fn interrupted(command: &Command, lost_epoch: u64) -> Value {
    let mut value = body("interrupted", command);
    value["lost_epoch"] = Value::from(lost_epoch);
    value
}

/// The command finished, with its result and the digest of the result.
///
/// The chain covers a line only through the line after it, so for the last entry of a
/// journal, which is the conclusion of a finished run, this digest is the only thing
/// that catches an edit.
#[must_use]
pub fn result(command: &Command, result: &Value) -> Value {
    let mut value = body("result", command);
    value["result"] = result.clone();
    value["result_sha256"] = Value::from(sha256_hex(result.to_string().as_bytes()));
    value
}

/// One line of the journal is this value as text.
#[must_use]
pub fn seal(mut body: Value, seq: usize, epoch: u64, at_ms: u64, prev_sha256: &str) -> Value {
    body["seq"] = Value::from(seq as u64);
    body["epoch"] = Value::from(epoch);
    body["at_ms"] = Value::from(at_ms);
    body["prev_sha256"] = Value::from(prev_sha256);
    body
}

/// Read a journal's text and check every complete line.
///
/// # Errors
///
/// Returns `journal_corrupt at seq {index}: {why}` when a line is damaged.
pub fn read(text: &str, run_id: &str) -> Result<Read, String> {
    let (complete, torn_bytes) = complete_lines(text)?;
    let (entries, last_sha256) = check_chain(&complete, run_id)?;
    Ok(Read {
        entries,
        last_sha256,
        torn_bytes,
    })
}

/// The complete lines of a journal and the length of its torn tail, or 0.
fn complete_lines(text: &str) -> Result<(Vec<&str>, usize), String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut complete: Vec<&str> = Vec::new();
    let mut torn_bytes = 0usize;
    for (index, line) in lines.iter().enumerate() {
        let is_complete = line.ends_with('\n') && serde_json::from_str::<Value>(line).is_ok();
        let is_torn = !line.ends_with('\n') && index == lines.len() - 1;
        if is_complete {
            complete.push(line);
        } else if is_torn {
            torn_bytes = line.len();
        } else {
            let following = lines.len() - index - 1;
            return Err(corrupt(
                index,
                &format!(
                    "line is not a complete JSON record and {following} line(s) follow it; refusing to drop them",
                ),
            ));
        }
    }
    Ok((complete, torn_bytes))
}

/// The parsed entries in order and the digest of the last line, or empty text.
fn check_chain(lines: &[&str], run_id: &str) -> Result<(Vec<Value>, String), String> {
    let mut prev_sha256 = String::new();
    let mut entries = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let entry: Value =
            serde_json::from_str(line).map_err(|why| corrupt(index, &why.to_string()))?;
        if entry["seq"].as_u64() != Some(index as u64) {
            return Err(corrupt(index, "sequence gap"));
        }
        if entry["prev_sha256"].as_str() != Some(prev_sha256.as_str()) {
            return Err(corrupt(index, "hash chain broken"));
        }
        check(&entry, run_id).map_err(|why| corrupt(index, &why))?;
        prev_sha256 = sha256_hex(line.trim_end_matches('\n').as_bytes());
        entries.push(entry);
    }
    Ok((entries, prev_sha256))
}

fn check(entry: &Value, run_id: &str) -> Result<(), String> {
    let phase = match entry["phase"].as_str() {
        Some(phase) => phase,
        None => return Err("unknown phase".to_string()),
    };
    match phase {
        "lease_acquired"
        | "lease_recovered"
        | "started"
        | "base_frozen"
        | "evidence_pack_frozen"
        | "loop_bound"
        | "warmup"
        | "tracker"
        | "tracker_status"
        | "tracker_failed"
        | "torn_tail_discarded"
        | "context_selected"
        | "test_locked"
        | "reconciled" => return Ok(()),
        phase if workflow::ALL_PHASES.contains(&phase) => {
            return if workflow::record_intact(entry) {
                Ok(())
            } else {
                Err("record digest does not match".to_string())
            };
        }
        "intent" | "result" | "interrupted" => {}
        _ => return Err("unknown phase".to_string()),
    }
    let command = match Command::parse(entry) {
        Some(command) => command,
        None if Effect::parse(entry).is_some() => return effect::check(entry),
        None => return Err("entry names no known command with complete inputs".to_string()),
    };
    let name = match phase {
        "result" => {
            let expected = sha256_hex(entry["result"].to_string().as_bytes());
            if entry["result_sha256"].as_str() != Some(expected.as_str()) {
                return Err("result digest does not match".to_string());
            }
            command.receipt_name()
        }
        "interrupted" => command.interrupted_receipt_name(
            entry["lost_epoch"]
                .as_u64()
                .ok_or_else(|| "interrupted entry is missing lost_epoch".to_string())?,
        ),
        _ => command.receipt_name(),
    };
    check_old_fields(entry, &name, &command, run_id)
}

fn check_old_fields(
    entry: &Value,
    name: &str,
    command: &Command,
    run_id: &str,
) -> Result<(), String> {
    let fields = [
        ("key", command.key(run_id)),
        ("inputs_sha256", command.inputs_sha256()),
        ("receipt", name.to_string()),
    ];
    for (field, expected) in fields {
        let Some(stored) = entry.get(field) else {
            continue;
        };
        if stored.as_str() != Some(expected.as_str()) {
            return Err(format!("{field} does not match the command"));
        }
    }
    Ok(())
}

fn corrupt(index: usize, why: &str) -> String {
    format!("journal_corrupt at seq {index}: {why}")
}
