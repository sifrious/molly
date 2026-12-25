//! Compare the log with its witness in the macOS system log (`molly-gate audit --witness`).
//!
//! Every record a person command appends is also sent to `/usr/bin/logger` with its id and line
//! hash ([`crate::log::witness`]). The system stamps each entry with its own clock, and a
//! process running as the user can add entries but cannot remove one or give it an earlier time.
//!
//! What this catches: a record **rewritten after the fact** (its witness names another hash or
//! is missing), and a record **backdated** (its witness came later than the record's `at`).
//!
//! What it does not catch: a forger who appends a well-formed line and `head` now, and calls
//! `/usr/bin/logger` with the same text now. The system log does not keep `logger`'s `-t` tag
//! apart from the message, and the sender is the same `/usr/bin/logger` run by the same user, so
//! that entry looks exactly like an honest one (`a_forger_who_appends_and_logs_now_is_not_caught`
//! in `adversarial.rs`). The entries are filtered to the sender `/usr/bin/logger` and this
//! account's user id, which is all the system log tells apart.
//!
//! The system log keeps default-level entries for days to weeks, not forever: a record older
//! than that reads as `no_witness`.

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

/// Read the gate's witness entries from `log show --style ndjson` output: sent by
/// `/usr/bin/logger` itself, under `uid`.
pub fn entries(ndjson: &str, uid: u32) -> Vec<Entry> {
    ndjson
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| {
            event["processImagePath"] == "/usr/bin/logger"
                && event["senderImagePath"] == "/usr/bin/logger"
                && event["userID"].as_u64() == Some(u64::from(uid))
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
            let uid = std::process::Command::new("/usr/bin/id")
                .arg("-u")
                .output()
                .ok()
                .and_then(|out| {
                    String::from_utf8_lossy(&out.stdout)
                        .trim()
                        .parse::<u32>()
                        .ok()
                });
            match uid {
                Some(uid) => compare(log, &entries(&String::from_utf8_lossy(&output.stdout), uid)),
                None => vec![json!({"finding": "witness_unreadable"})],
            }
        }
        _ => vec![json!({"finding": "witness_unreadable"})],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fields of a line `log show --style ndjson` printed on this Mac (2026-12-21) for a
    /// probe sent with `/usr/bin/logger`, with `eventMessage` replaced by a gate witness and the
    /// fields the reader ignores left out. The `-t` tag of `logger` does not appear in it.
    const REAL: &str = r#"{"timezoneName":"","messageType":"Default","eventType":"logEvent","source":null,"formatString":"%s","userID":501,"subsystem":"","category":"","processImagePath":"\/usr\/bin\/logger","senderImagePath":"\/usr\/bin\/logger","timestamp":"2026-12-21 15:45:54.989039-0500","eventMessage":"decision dec-000001-test_lock seq=1 kind=test_lock at=2026-12-21T20:45:54Z sha256=abc","processID":9294}"#;

    #[test]
    fn reads_real_log_show_output() {
        let found = entries(REAL, 501);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "dec-000001-test_lock");
        assert_eq!(found[0].sha256, "abc");
        assert_eq!(found[0].logged_ms, 1_797_885_954_989);
        assert!(
            entries(REAL, 502).is_empty(),
            "another user's entries do not count"
        );
        let other = REAL.replace("\\/usr\\/bin\\/logger", "\\/tmp\\/logger");
        assert!(
            entries(&other, 501).is_empty(),
            "another sender does not count"
        );
    }
}
