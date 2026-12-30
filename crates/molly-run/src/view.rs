//! What a run's journal says about it, worked out when somebody asks.
//!
//! Every function takes the journal's entries and nothing else: no file, no clock. The
//! run, the dashboard and the tracker all read a run through these functions, so a run's
//! status, result and receipts are stored nowhere but in the entries themselves.

use serde_json::Value;
use std::collections::BTreeMap;

use crate::command::Command;
use crate::reply::Reply;
use molly_verify::Outcome;

/// The journal entries of one phase, in the order they were written.
fn phase<'a>(entries: &'a [Value], phase: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    entries
        .iter()
        .filter(move |entry| entry["phase"].as_str() == Some(phase))
}

/// The first `started` journal entry, if the run has started.
#[must_use]
pub fn started(entries: &[Value]) -> Option<&Value> {
    phase(entries, "started").next()
}

/// The directory, relative to the run directory, of the copy that an epoch froze
/// the base in.
#[must_use]
pub fn trusted_dir(epoch: u64) -> String {
    format!("work/trusted-e{epoch}")
}

/// The directory, relative to the run directory, in which an epoch's verifier found its
/// patch and left its verdict.
#[must_use]
pub fn verify_dir(name: &str, epoch: u64) -> String {
    format!("work/{name}-e{epoch}")
}

/// The filename, relative to the run directory, of the frozen v2 evidence pack for an epoch.
#[must_use]
pub fn evidence_pack_file(epoch: u64) -> String {
    format!("work/evidence-pack-e{epoch}.v2.json")
}

/// The last `evidence_pack_frozen` entry, if three-graph evidence was frozen for this run.
#[must_use]
pub fn evidence_pack(entries: &[Value]) -> Option<&Value> {
    phase(entries, "evidence_pack_frozen").last()
}

/// The revision in the last `base_frozen` entry, with the trusted directory of
/// that entry's epoch.
#[must_use]
pub fn base(entries: &[Value]) -> Option<(&str, String)> {
    let entry = phase(entries, "base_frozen").last()?;
    let revision = entry["base"].as_str()?;
    let epoch = entry["epoch"].as_u64()?;
    Some((revision, trusted_dir(epoch)))
}

/// The paths that the copy of the last `base_frozen` entry left out, relative to the repository.
/// Empty when it left out no `.env` file and no link of `vendor/`.
#[must_use]
pub fn left_out(entries: &[Value]) -> Vec<String> {
    phase(entries, "base_frozen")
        .last()
        .and_then(|entry| entry["left_out"].as_array())
        .map(|paths| {
            paths
                .iter()
                .filter_map(|path| path.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The entries from the last `base_frozen` entry on. All entries when there is none.
#[must_use]
pub fn since_base(entries: &[Value]) -> &[Value] {
    let index = entries
        .iter()
        .rposition(|entry| entry["phase"].as_str() == Some("base_frozen"))
        .unwrap_or(0);
    &entries[index..]
}

/// The receipt of the last `result` entry for exactly `command`, if it has settled.
#[must_use]
pub fn receipt(entries: &[Value], command: &Command) -> Option<Value> {
    entries
        .iter()
        .rev()
        .find(|entry| {
            entry["phase"].as_str() == Some("result")
                && Command::parse(entry).as_ref() == Some(command)
        })
        .map(receipt_of)
}

/// True when `entry` is the model's reply to a request of this attempt.
#[must_use]
pub fn is_reply(entry: &Value, attempt: usize) -> bool {
    entry["phase"].as_str() == Some("result")
        && matches!(
            Command::parse(entry),
            Some(Command::ModelRequest { attempt: reply_attempt, .. }) if reply_attempt == attempt
        )
}

/// The receipt of the last reply to the attempt of `command`, when that reply answers
/// exactly `command`. A reply to another prompt does not answer it.
#[must_use]
pub fn reply(entries: &[Value], command: &Command) -> Option<Value> {
    let attempt = command.attempt()?;
    let last = entries.iter().rposition(|entry| is_reply(entry, attempt))?;
    receipt(&entries[last..], command)
}

/// Every receipt by name, later entries replacing earlier ones with the same name.
#[must_use]
pub fn receipts(entries: &[Value]) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    for entry in entries {
        let Some(command) = Command::parse(entry) else {
            continue;
        };
        match entry["phase"].as_str() {
            Some("result") => {
                map.insert(command.receipt_name(), receipt_of(entry));
            }
            Some("interrupted") => {
                let lost_epoch = entry["lost_epoch"].as_u64().unwrap_or(0);
                map.insert(
                    command.interrupted_receipt_name(lost_epoch),
                    lost_request(entry),
                );
            }
            _ => {}
        }
    }
    map
}

/// The result summary of a finished run, `None` while it is not finished.
#[must_use]
pub fn conclusion(entries: &[Value]) -> Option<Value> {
    let mut summary = receipt(entries, &Command::Conclude)?;
    let epoch = summary["epoch"].as_u64().unwrap_or(0);
    summary["resumed"] = Value::Bool(epoch > 1);
    Some(summary)
}

/// The run's status: a finished verdict, `awaiting_approval` while a single dispatch waits for
/// consent, `running` once a base is frozen, otherwise `preparing`.
#[must_use]
pub fn status(entries: &[Value]) -> &'static str {
    if let Some(conclusion) = conclusion(entries) {
        let verdict = conclusion["verdict"].as_str().unwrap_or("");
        return Outcome::parse(verdict).run_status();
    }
    if crate::atomic::workflow::awaiting(entries) {
        return "awaiting_approval";
    }
    if base(entries).is_some() {
        "running"
    } else {
        "preparing"
    }
}

/// The first model request of an epoch before `epoch` that has no reply and no
/// `interrupted` entry, with the epoch that sent it.
#[must_use]
pub fn unanswered(entries: &[Value], epoch: u64) -> Option<(Command, u64)> {
    entries.iter().enumerate().find_map(|(index, entry)| {
        if entry["phase"].as_str() != Some("intent") {
            return None;
        }
        let command = Command::parse(entry)?;
        let Command::ModelRequest { .. } = &command else {
            return None;
        };
        let intent_epoch = entry["epoch"].as_u64()?;
        if intent_epoch >= epoch {
            return None;
        }
        let settled = entries[index + 1..].iter().any(|later| {
            Command::parse(later).as_ref() == Some(&command)
                && match later["phase"].as_str() {
                    Some("result") => true,
                    Some("interrupted") => later["lost_epoch"].as_u64() == Some(intent_epoch),
                    _ => false,
                }
        });
        if settled {
            return None;
        }
        Some((command, intent_epoch))
    })
}

/// The verification of `attempt` is the last one that comes after the last reply to that
/// attempt, because one that comes before it is about older code.
#[must_use]
pub fn verified(entries: &[Value], attempt: usize) -> Option<Value> {
    let index = entries
        .iter()
        .rposition(|entry| is_reply(entry, attempt))
        .unwrap_or(0);
    entries[index..]
        .iter()
        .rev()
        .find(|entry| {
            entry["phase"].as_str() == Some("result")
                && matches!(
                    Command::parse(entry),
                    Some(Command::Verify { attempt: verified, .. }) if verified == attempt
                )
        })
        .map(receipt_of)
}

/// The verification of `attempt` as the run judges it: the verifier's verdict, unless the
/// verifier passed the candidate and the Tarpit delta of it did not come back clean. Then a
/// delta that found new accidental complexity makes the attempt a `FAIL` (blockers
/// `tarpit_new_accidental: <path> <code> line <n>`, `refused_by: tarpit`), and a delta that
/// failed or is missing makes it `NOT_RUN` (`tarpit_delta:<outcome>`). A Tarpit review never
/// makes anything pass.
#[must_use]
pub fn judged(entries: &[Value], attempt: usize) -> Option<Value> {
    let mut verified = verified(entries, attempt)?;
    if verified["verdict"]["outcome"] != "PASS" {
        return Some(verified);
    }
    let delta = entries.iter().rev().find(|entry| {
        entry["phase"].as_str() == Some("result")
            && matches!(
                Command::parse(entry),
                Some(Command::TarpitDelta { attempt: reviewed, .. }) if reviewed == attempt
            )
    });
    if let Some(delta) = delta {
        let result = &delta["result"];
        let warnings_only =
            result["outcome"] == "new_accidental_found" && stored_warnings_only(result);
        if result["outcome"] != "no_new_accidental" && !warnings_only {
            verified["verdict"] = delta_verdict(result);
        }
    }
    Some(verified)
}

/// An older journal may store warning-only findings as `new_accidental_found`. A result with no
/// findings, or with findings whose severity is missing, is not such a journal entry.
fn stored_warnings_only(result: &Value) -> bool {
    result["new_accidental"].as_array().is_some_and(|findings| {
        !findings.is_empty()
            && findings.iter().all(|finding| {
                finding["severity"]
                    .as_str()
                    .is_some_and(|severity| severity != "blocking")
            })
    })
}

/// The verdict a Tarpit delta result stands for, given that the verifier passed the candidate.
#[must_use]
pub fn delta_verdict(result: &Value) -> Value {
    match result["outcome"].as_str() {
        Some("no_new_accidental") => serde_json::json!({"outcome": "PASS", "blockers": []}),
        Some("new_accidental_found") => {
            // Only blocking findings refuse the candidate; a warning is recorded, not a failure.
            // A journal written before this rule may list only warnings under this outcome.
            let blocking: Vec<&Value> = result["new_accidental"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|finding| finding["severity"] == "blocking")
                .collect();
            if blocking.is_empty() {
                if stored_warnings_only(result) {
                    return serde_json::json!({"outcome": "PASS", "blockers": []});
                }
                return serde_json::json!({
                    "outcome": "FAIL",
                    "blockers": ["tarpit_new_accidental: missing or malformed findings"],
                    "refused_by": "tarpit",
                });
            }
            let blockers: Vec<String> = blocking
                .into_iter()
                .map(|finding| {
                    format!(
                        "tarpit_new_accidental: {} {} line {}",
                        finding["path"].as_str().unwrap_or("?"),
                        finding["code"].as_str().unwrap_or("?"),
                        finding["line"]
                    )
                })
                .collect();
            serde_json::json!({"outcome": "FAIL", "blockers": blockers, "refused_by": "tarpit"})
        }
        other => serde_json::json!({
            "outcome": "NOT_RUN",
            "blockers": [format!("tarpit_delta:{}", other.unwrap_or("missing"))],
        }),
    }
}

/// The results of earlier processes that the process of `epoch` went on from, in the order of the
/// journal. Its first command says how far they had brought the run, and everything from there on
/// is new. A result no longer counts when a later one is about the same or an earlier place.
#[must_use]
pub fn reused(entries: &[Value], epoch: u64) -> Vec<&Value> {
    let first = entries.iter().find(|entry| {
        entry["epoch"].as_u64() == Some(epoch)
            && matches!(entry["phase"].as_str(), Some("warmup" | "intent"))
    });
    // A warm-up has no place: a process loads the model only before the first request of the run.
    let Some(first) = first.and_then(place) else {
        return Vec::new();
    };
    let results: Vec<&Value> = phase(entries, "result")
        .filter(|entry| entry["epoch"].as_u64() < Some(epoch))
        .collect();

    if first == CONCLUSION {
        let not_run = conclusion(entries).is_some_and(|end| end["verdict"] == "NOT_RUN");
        let last_stops = results.last().is_some_and(|last| stops_the_run(last));
        if not_run && !last_stops {
            return Vec::new();
        }
    }

    let counts = |index: usize| {
        place(results[index]).is_some_and(|own| {
            own < first
                && results[index + 1..]
                    .iter()
                    .all(|later| place(later) > Some(own))
        })
    };
    (0..results.len())
        .filter(|index| counts(*index))
        .map(|index| results[index])
        .collect()
}

/// Where in a run a command is: its attempt, and in that the verification after the request.
type Place = (usize, bool);

/// The conclusion comes after every attempt.
const CONCLUSION: Place = (usize::MAX, true);

/// The place of an entry that is about a command.
fn place(entry: &Value) -> Option<Place> {
    let command = Command::parse(entry)?;
    match command {
        Command::ModelRequest { attempt, .. } => Some((attempt, false)),
        Command::Verify { attempt, .. } | Command::TarpitDelta { attempt, .. } => {
            Some((attempt, true))
        }
        Command::TarpitBaseline => Some((0, false)),
        Command::Route { attempt } => Some((attempt, false)),
        Command::Conclude => Some(CONCLUSION),
    }
}

/// Whether a run can end in `NOT_RUN` because of this result: a reply without code, or a
/// verification that did not run.
fn stops_the_run(result: &Value) -> bool {
    let result = &result["result"];
    if result["verdict"].is_object() {
        result["verdict"]["outcome"].as_str() == Some("NOT_RUN")
    } else {
        !matches!(Reply::of(result), Reply::Code(_))
    }
}

/// The first `warmup` entry of `epoch`, if any.
#[must_use]
pub fn warmup(entries: &[Value], epoch: u64) -> Option<&Value> {
    phase(entries, "warmup").find(|entry| entry["epoch"].as_u64() == Some(epoch))
}

/// The name of the lease that a run's process of this epoch holds.
#[must_use]
pub fn lease_id(run_id: &str, epoch: u64) -> String {
    format!("lease:{run_id}:{epoch}")
}

/// The public facts of the lease recorded by a `lease_acquired` or
/// `lease_recovered` entry.
#[must_use]
pub fn lease(run_id: &str, entry: &Value) -> Value {
    let epoch = entry["epoch"].as_u64().unwrap_or(0);
    let mut lease = serde_json::json!({
        "lease_id": lease_id(run_id, epoch),
        "epoch": epoch,
        "holder": entry["holder"],
    });
    // Older journals were written before the program was recorded, so they lack
    // `program_sha256`.
    if let Some(program) = entry.get("program_sha256") {
        lease["program_sha256"] = program.clone();
    }
    lease["ttl_ms"] = entry["ttl_ms"].clone();
    lease
}

/// A run has one attempt; a restart takes over the same one.
#[must_use]
pub fn attempt_id(run_id: &str) -> String {
    format!("attempt:{run_id}:1")
}

/// The evidence bundle's `run-state.json`, with missing fields as `null`.
#[must_use]
pub fn run_state(run_id: &str, entries: &[Value]) -> Value {
    let lease_entry = entries.iter().rev().find(|entry| {
        let phase = entry["phase"].as_str();
        phase == Some("lease_acquired") || phase == Some("lease_recovered")
    });
    let (lease_value, epochs) = match lease_entry {
        Some(entry) => (
            lease(run_id, entry),
            entry["epoch"]
                .as_u64()
                .map(Value::from)
                .unwrap_or(Value::Null),
        ),
        None => (Value::Null, Value::Null),
    };
    let base = base(entries)
        .map(|(revision, _)| Value::from(revision))
        .unwrap_or(Value::Null);
    let mut state = serde_json::json!({
        "run": format!("run:{run_id}"),
        "attempt": attempt_id(run_id),
        "lease": lease_value,
        "base": base,
        "epochs": epochs,
    });
    // Only a run that left something out has the key, so the state of every other run is the same.
    let left = left_out(entries);
    if !left.is_empty() {
        state["left_out"] = Value::from(left);
    }
    state
}

/// The entry's `inputs` object, plus `epoch` from the entry, plus every field
/// of the entry's `result` object.
fn receipt_of(entry: &Value) -> Value {
    let mut receipt = match entry["inputs"] {
        Value::Object(_) => entry["inputs"].clone(),
        _ => Value::Object(Default::default()),
    };
    if let Some(epoch) = entry["epoch"].as_u64() {
        receipt["epoch"] = Value::from(epoch);
    }
    if let Some(result) = entry["result"].as_object() {
        for (key, value) in result {
            receipt[key.clone()] = value.clone();
        }
    }
    receipt
}

/// The lost request recorded by an `interrupted` entry, with its fields in the
/// order the evidence bundle expects.
#[must_use]
pub fn lost_request(entry: &Value) -> Value {
    let inputs = &entry["inputs"];
    serde_json::json!({
        "attempt": inputs["attempt"],
        "stage": inputs["stage"],
        "prompt_sha256": inputs["prompt_sha256"],
        "outcome": "interrupted",
        "verdict": "NOT_RUN",
        "epoch": entry["lost_epoch"].as_u64().unwrap_or(0),
        "note": "Sent before the holder was killed, so the reply was lost.",
    })
}

#[cfg(test)]
mod delta_tests {
    use super::*;
    use serde_json::json;

    fn with_delta(delta: Value) -> (Value, Value) {
        let original = json!({"outcome": "PASS", "checks": [{"check": "commands"}]});
        let entries = [
            json!({"phase": "result", "command": "verify", "inputs": {"attempt": 1, "diff_sha256": "aa"}, "result": {"verdict": original}}),
            json!({"phase": "result", "command": "tarpit_delta", "inputs": {"attempt": 1, "diff_sha256": "aa"}, "result": delta}),
        ];
        (
            original,
            judged(&entries, 1).expect("verified attempt")["verdict"].clone(),
        )
    }

    #[test]
    fn stored_warning_only_delta_keeps_the_verifier_verdict() {
        let (original, verdict) = with_delta(json!({
            "outcome": "new_accidental_found",
            "new_accidental": [{"severity": "warning", "path": "src/lib.rs", "code": "B", "line": 2}],
        }));
        assert_eq!(verdict, original);

        let (_, blocked) = with_delta(json!({
            "outcome": "new_accidental_found",
            "new_accidental": [
                {"severity": "warning", "path": "src/lib.rs", "code": "B", "line": 2},
                {"severity": "blocking", "path": "src/lib.rs", "code": "B", "line": 3},
            ],
        }));
        assert_eq!(blocked["outcome"], "FAIL");
        assert_eq!(
            blocked["blockers"],
            json!(["tarpit_new_accidental: src/lib.rs B line 3"])
        );
    }

    #[test]
    fn stored_delta_without_readable_findings_does_not_pass() {
        for delta in [
            json!({"outcome": "new_accidental_found"}),
            json!({"outcome": "new_accidental_found", "new_accidental": []}),
            json!({"outcome": "new_accidental_found", "new_accidental": "warning"}),
            json!({"outcome": "new_accidental_found", "new_accidental": [{"path": "src/lib.rs"}]}),
        ] {
            assert_eq!(delta_verdict(&delta)["outcome"], "FAIL");
            assert_eq!(with_delta(delta.clone()).1["outcome"], "FAIL");
        }
    }
}
