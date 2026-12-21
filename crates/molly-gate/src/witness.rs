//! Compare the log with its witness in the macOS system log (`molly-gate audit --witness`).
//!
//! Every record a person command appends is also sent to `logger` with its id and line hash
//! ([`crate::log::witness`]). The system log stamps each entry with the system clock, and a
//! process running as the user can add entries but cannot remove one or give it an earlier
//! time. So a record that was written into the file directly, or rewritten later with the chain
//! recomputed, shows up here: its witness is missing, names another hash, or came later than
//! the record's `at` claims (a backdated record). The system log keeps default-level entries
//! for days to weeks, not forever: a record older than that reads as `no_witness`.

use serde_json::{Value, json};

use crate::log::Log;
use crate::time::parse_log_timestamp;

/// How much later than its `at` a witness may be before the record counts as backdated.
const LATE_MS: i64 = 120_000;

/// One witness entry: id, hash, and when the system logged it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub sha256: String,
    pub logged_ms: i64,
}

/// Read `logger` entries of the gate from `log show --style ndjson` output.
pub fn entries(ndjson: &str) -> Vec<Entry> {
    ndjson
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| {
            event["processImagePath"]
                .as_str()
                .is_some_and(|path| path.ends_with("/logger"))
        })
        .filter_map(|event| {
            let message = event["eventMessage"].as_str()?;
            let rest = message.strip_prefix("decision ")?;
            let id = rest.split_whitespace().next()?.to_owned();
            let sha256 = rest
                .split_whitespace()
                .find_map(|word| word.strip_prefix("sha256="))?
                .to_owned();
            let logged_ms = parse_log_timestamp(event["timestamp"].as_str()?)?;
            Some(Entry {
                id,
                sha256,
                logged_ms,
            })
        })
        .collect()
}

/// Findings for every record a person command wrote (not unit-test records).
pub fn compare(log: &Log, witnessed: &[Entry]) -> Vec<Value> {
    let mut findings = Vec::new();
    for record in &log.records {
        if record.by["confirmation"] == json!("unit_test") {
            continue;
        }
        let mine: Vec<&Entry> = witnessed
            .iter()
            .filter(|entry| entry.id == record.id)
            .collect();
        let finding = if mine.is_empty() {
            Some("no_witness")
        } else if !mine.iter().any(|entry| entry.sha256 == record.sha256) {
            Some("witness_names_another_line")
        } else {
            let entry = mine
                .iter()
                .find(|entry| entry.sha256 == record.sha256)
                .expect("checked above");
            if entry.logged_ms > record.at_ms + LATE_MS {
                Some("backdated")
            } else if entry.logged_ms + LATE_MS < record.at_ms {
                Some("postdated")
            } else {
                None
            }
        };
        if let Some(finding) = finding {
            findings.push(json!({"decision_id": record.id, "finding": finding, "at": record.at}));
        }
    }
    findings
}

/// Ask the system log for the gate's witness entries and compare. Elsewhere than macOS, or
/// when `log show` fails, the one finding says the witness could not be read.
pub fn check(log: &Log) -> Vec<Value> {
    let Some(first) = log.records.first() else {
        return Vec::new();
    };
    let age_days = (crate::time::now_ms() - first.at_ms) / 86_400_000 + 2;
    let output = std::process::Command::new("/usr/bin/log")
        .args([
            "show",
            "--style",
            "ndjson",
            "--last",
            &format!("{age_days}d"),
            "--predicate",
            "eventMessage BEGINSWITH \"decision dec-\"",
        ])
        .output();
    match output {
        Ok(output) if output.status.success() => {
            compare(log, &entries(&String::from_utf8_lossy(&output.stdout)))
        }
        _ => vec![json!({"finding": "witness_unreadable"})],
    }
}
