//! A person's choice about a Needs-you item: `src/NeedsYou/Decisions.php`.
//!
//! PHP appends `{"item","choice","note","at"}` lines to `~/.molly/decisions.jsonl`, and the last
//! line about an item counts, unless it is `reopened`. In the gate the same choice is a
//! `choice` record of the hash-chained log; [`php_line`] is the PHP line, byte for byte, for
//! anything that still reads that format (`resources/parity/gate`).

use molly_redaction::Redactor;
use serde_json::{Value, json};

use crate::log::Log;
use crate::php_json::php_json;

/// `Decisions::CHOICES`.
pub const CHOICES: &[&str] = &["accepted", "rejected", "set_aside", "reopened"];

/// The note as PHP stores it: redacted, or `null`.
pub fn redacted_note(note: Option<&str>, redactor: &Redactor) -> Value {
    match note {
        Some(note) => redactor.value(&json!(note)),
        None => Value::Null,
    }
}

/// `Decisions::record`'s line for one item, newline included.
pub fn php_line(
    item: &str,
    choice: &str,
    note: Option<&str>,
    at_ms: i64,
    redactor: &Redactor,
) -> String {
    let document = json!({
        "item": item,
        "choice": choice,
        "note": redacted_note(note, redactor),
        "at": at_ms,
    });
    format!("{}\n", php_json(&document))
}

/// `Decisions::latest`: the last choice per item, leaving out items whose last choice is
/// `reopened`. Read from a verified log only.
pub fn latest(log: &Log) -> Vec<(String, Value)> {
    let mut latest: Vec<(String, Value)> = Vec::new();
    for record in log.records.iter().filter(|record| record.kind == "choice") {
        let Some(item) = record.body.get("item").and_then(Value::as_str) else {
            continue;
        };
        let entry = json!({
            "item": item,
            "choice": record.body.get("choice").cloned().unwrap_or(Value::Null),
            "note": record.body.get("note").cloned().unwrap_or(Value::Null),
            "at": record.at_ms,
        });
        match latest.iter_mut().find(|(key, _)| key == item) {
            Some((_, value)) => *value = entry,
            None => latest.push((item.to_owned(), entry)),
        }
    }
    latest.retain(|(_, value)| value["choice"] != "reopened");
    latest
}
