//! What became of a run's model requests, and what they consumed and cost, worked out from its
//! journal.
//!
//! Accounting schema 2 (MME-9587) keeps each counter of a request apart:
//!
//! - `logical_input_tokens`: the tokens of the whole prompt, counted by Molly with `tokenizer`
//!   before it was sent, whatever the model had cached. `logical_input_tokens_kind` says whether
//!   the count is `exact` or an `estimate`.
//! - `prompt_tokens_evaluated`: the prompt tokens that the provider says it evaluated.
//!   `prompt_tokens` holds the same number under its schema 1 name.
//! - `prompt_tokens_cached`: the prompt tokens that the provider says it reused from its cache.
//! - `completion_tokens`: the tokens that the provider says it generated.
//!
//! The three input counters overlap, so none is added to another. A counter that nobody reported
//! is `null`, never 0, and every total says how many requests it is missing.

use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::atomic::workflow::request_id;
use crate::command::Command;
use crate::next::Conclusion;
use crate::plan::Plan;
use crate::reply::Reply;
use crate::view;

/// The accounting version that `accounting.json` and the conclusion's `accounting` name. Version
/// 1 had no such field.
pub const SCHEMA_VERSION: u64 = 2;

/// The request categories in the order that totals list them.
const CATEGORIES: [&str; 6] = [
    "implementation",
    "repair",
    "review",
    "supervision",
    "warmup",
    "unknown",
];

/// The whole-number counters that `accounting.json` totals.
const COUNTERS: [&str; 11] = [
    "logical_input_tokens",
    "prompt_tokens_evaluated",
    "prompt_tokens_cached",
    "completion_tokens",
    "prompt_bytes",
    "prompt_chars",
    "request_ms",
    "total_duration_ns",
    "load_duration_ns",
    "prompt_eval_duration_ns",
    "eval_duration_ns",
];

/// The kind of work that a model call did, from the stage that sent it.
#[must_use]
pub fn category(stage: &str) -> &'static str {
    match stage {
        "implement" => "implementation",
        "repair" => "repair",
        "review" => "review",
        "supervision" => "supervision",
        "warmup" => "warmup",
        _ => "unknown",
    }
}

/// Every model request of a concluded run in the order it was sent, with its outcome and what it
/// consumed. Each request is counted once (see [`settled`]).
#[must_use]
pub fn attempts(plan: &Plan, entries: &[Value], conclusion: &Conclusion) -> Vec<Value> {
    let model = plan.inputs.workflow.model();
    let outcome = conclusion.verdict["outcome"].as_str().unwrap_or("NOT_RUN");
    let settled = settled(entries);
    let mut out = Vec::new();
    for (position, request) in settled.iter().enumerate() {
        let entry = &entries[request.index];
        let sent = request
            .intent
            .map_or(&Value::Null, |intent| &intent["request"]);
        let id = request_id(&request.command, request.epoch);
        let record = if request.lost {
            let mut lost = view::lost_request(entry);
            lost["model"] = json!(model);
            measured(lost, id, request.epoch, sent, &Value::Null)
        } else {
            // The next reply to the same attempt replaces this one; a repeat of this one does not.
            let next = settled[position + 1..]
                .iter()
                .find(|later| !later.lost && later.attempt == request.attempt)
                .map(|later| later.index);
            let unchanged = outcome == "FAIL" && next.is_none();
            let slice = next.map_or(entries, |next| &entries[..next]);
            let verified = view::verified(slice, request.attempt);
            let record = answered(model, entry, verified, unchanged);
            measured(record, id, request.epoch, sent, &entry["result"])
        };
        out.push(record);
    }
    out
}

/// Every warm-up, one for each process that loaded the model. A warm-up asks for no code, so it
/// is listed apart from the requests and left out of their totals.
#[must_use]
pub fn warmups(plan: &Plan, entries: &[Value]) -> Vec<Value> {
    let model = plan.inputs.workflow.model();
    let mut epochs = Vec::new();
    let mut out = Vec::new();
    for entry in entries.iter().filter(|entry| entry["phase"] == "warmup") {
        let epoch = entry["epoch"].as_u64().unwrap_or(0);
        if epochs.contains(&epoch) {
            continue;
        }
        epochs.push(epoch);
        let sent = &entry["request"];
        let mut record = json!({
            "stage": "warmup",
            "model": model,
            "prompt_sha256": sent["prompt_sha256"],
            "outcome": if entry["error"].is_string() { "model_unavailable" } else { "loaded" },
        });
        if entry["error"].is_string() {
            record["error"] = entry["error"].clone();
        }
        out.push(measured(
            record,
            format!("warmup-e{epoch}"),
            epoch,
            sent,
            entry,
        ));
    }
    out
}

/// What the journal's last entry says about the run.
#[must_use]
pub fn summary(requests: &[Value], conclusion: &Conclusion, wall_ms: u64) -> Value {
    let verdict = conclusion.verdict["outcome"].as_str().unwrap_or("NOT_RUN");
    let attempts = requests
        .iter()
        .filter_map(|request| request["attempt"].as_u64())
        .max()
        .unwrap_or(0);
    let failed_attempts = requests
        .iter()
        .filter(|request| request["verdict"].as_str() != Some("PASS"))
        .count();
    let tokens = |name: &str| total(requests, |request| request[name].as_u64());
    let (logical, evaluated, cached, completion) = (
        tokens("logical_input_tokens"),
        tokens("prompt_tokens_evaluated"),
        tokens("prompt_tokens_cached"),
        tokens("completion_tokens"),
    );
    let cost = total(requests, |request| request["billed_cost_usd"].as_f64());
    json!({
        "verdict": verdict,
        "attempts": attempts,
        "failed_attempts": failed_attempts,
        "model_requests": requests.len(),
        "prompt_tokens": evaluated["sum"],
        "completion_tokens": completion["sum"],
        "wall_ms": wall_ms,
        // Schema 1 ends here. `completeness` says whether the two token totals above count
        // every request.
        "accounting": {
            "schema_version": SCHEMA_VERSION,
            "completeness": completeness_of(&[&evaluated, &completion]),
            "interrupted_requests": count(requests, "interrupted"),
            "unknown_requests": {
                "logical_input_tokens": logical["unknown_requests"],
                "prompt_tokens_evaluated": evaluated["unknown_requests"],
                "prompt_tokens_cached": cached["unknown_requests"],
                "completion_tokens": completion["unknown_requests"],
            },
            "logical_input_tokens": logical["sum"],
            "logical_input_tokens_kind": logical_kind(requests),
            "billed_cost_usd": cost["sum"],
        },
    })
}

/// What one result entry says about the request it belongs to.
fn answered(model: &str, entry: &Value, verified: Option<Value>, unchanged: bool) -> Value {
    let inputs = &entry["inputs"];
    let reply = &entry["result"];
    let (outcome, verdict) = match (Reply::of(reply), verified) {
        (Reply::Unavailable, _) => ("model_unavailable", json!("NOT_RUN")),
        (Reply::NoCode, _) => ("invalid_output", json!("NOT_RUN")),
        (Reply::Code(_), Some(verified)) => {
            ("patch_proposed", verified["verdict"]["outcome"].clone())
        }
        (Reply::Code(_), None) if unchanged => ("no_progress", json!("FAIL")),
        (Reply::Code(_), None) => ("patch_proposed", json!("NOT_RUN")),
    };
    let mut record = json!({
        "attempt": inputs["attempt"],
        "stage": inputs["stage"],
        "model": model,
        "prompt_sha256": inputs["prompt_sha256"],
        "prompt_tokens": reply["prompt_tokens"],
        "completion_tokens": reply["completion_tokens"],
        "total_duration_ns": reply["total_duration_ns"],
        "request_ms": reply["request_ms"],
    });
    if reply["error"].is_string() {
        record["outcome"] = json!(outcome);
        record["error"] = reply["error"].clone();
    } else {
        let response = reply["response"].as_str().unwrap_or("");
        let response_sha256 = sha256_hex(response.as_bytes());
        record["response_sha256"] = json!(response_sha256);
        record["outcome"] = json!(outcome);
    }
    record["verdict"] = verdict;
    record
}

/// `record` with every field of schema 2: the measurements of the prompt from `sent`, the
/// `request` that the sending process journaled before it sent the request, and the provider's
/// counters from `reply`. Whatever neither holds is `null`, and its kind or status is `unknown`.
/// The measurements count only when they are about the prompt of the record.
fn measured(
    mut record: Value,
    request_id: String,
    epoch: u64,
    sent: &Value,
    reply: &Value,
) -> Value {
    let sent = if sent["prompt_sha256"] == record["prompt_sha256"] {
        sent
    } else {
        &Value::Null
    };
    let number = |value: &Value, name: &str| json!(value[name].as_u64());
    let text = |value: &Value, name: &str| json!(value[name].as_str());
    // Schema 1 wrote `prompt_tokens` for what schema 2 calls `prompt_tokens_evaluated`.
    let evaluated = match reply["prompt_tokens_evaluated"].as_u64() {
        Some(evaluated) => json!(evaluated),
        None => number(reply, "prompt_tokens"),
    };
    // A lost request and a warm-up had none of the counters of schema 1.
    for (name, value) in [
        ("prompt_tokens", evaluated.clone()),
        ("completion_tokens", number(reply, "completion_tokens")),
        ("total_duration_ns", number(reply, "total_duration_ns")),
        ("request_ms", number(reply, "request_ms")),
    ] {
        if record.get(name).is_none() {
            record[name] = value;
        }
    }
    let logical = number(sent, "logical_input_tokens");
    let kind = match sent["logical_input_tokens_kind"].as_str() {
        Some(kind) if logical.is_u64() => kind,
        _ => "unknown",
    };
    let cached = number(reply, "prompt_tokens_cached");
    let cache_status = if cached.is_u64() {
        "reported"
    } else {
        "unknown"
    };
    let cost = json!(sent["billed_cost_usd"].as_f64());
    let billing = match sent["billed_cost_status"].as_str() {
        Some(status) if cost.is_f64() => status,
        _ => "unknown",
    };
    let stage = record["stage"].as_str().unwrap_or_default();
    for (name, value) in [
        ("request_id", json!(request_id)),
        ("epoch", json!(epoch)),
        ("request_category", json!(category(stage))),
        ("provider", text(sent, "provider")),
        ("prompt_bytes", number(sent, "prompt_bytes")),
        ("prompt_chars", number(sent, "prompt_chars")),
        ("logical_input_tokens", logical),
        ("logical_input_tokens_kind", json!(kind)),
        ("tokenizer", text(sent, "tokenizer")),
        ("prompt_tokens_evaluated", evaluated),
        ("prompt_tokens_cached", cached),
        ("prompt_cache_status", json!(cache_status)),
        ("load_duration_ns", number(reply, "load_duration_ns")),
        (
            "prompt_eval_duration_ns",
            number(reply, "prompt_eval_duration_ns"),
        ),
        ("eval_duration_ns", number(reply, "eval_duration_ns")),
        ("done_reason", text(reply, "done_reason")),
        ("billed_cost_usd", cost),
        ("billed_cost_status", json!(billing)),
    ] {
        record[name] = value;
    }
    record
}

/// A journal entry that settles one model request: the `result` of the request, or the
/// `interrupted` entry of a request whose process died before the reply.
struct Settled<'a> {
    index: usize,
    command: Command,
    attempt: usize,
    /// The epoch of the process that sent the request.
    epoch: u64,
    lost: bool,
    /// The `intent` that the sending process journaled just before it sent the request.
    intent: Option<&'a Value>,
}

/// Every request that the journal settles, each once, in the order of the journal.
///
/// A request is a command sent by one process. A second `result` for the same command from the
/// same process repeats the first. So does a `result` whose process journaled no `intent` for a
/// command that an earlier result already answered, such as a receipt that a later process
/// reused. A second `interrupted` entry for the same command and lost epoch repeats the first.
/// A repeat is not counted. A request that was lost and then sent again is two requests, and
/// both count.
fn settled(entries: &[Value]) -> Vec<Settled<'_>> {
    let mut out: Vec<Settled<'_>> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(command) = Command::parse(entry) else {
            continue;
        };
        let Command::ModelRequest { attempt, .. } = &command else {
            continue;
        };
        let attempt = *attempt;
        let (lost, epoch) = match entry["phase"].as_str() {
            Some("interrupted") => (true, entry["lost_epoch"].as_u64().unwrap_or(0)),
            Some("result") => (false, entry["epoch"].as_u64().unwrap_or(0)),
            _ => continue,
        };
        let intent = intent(&entries[..index], &command, epoch);
        let repeats = out.iter().any(|earlier| {
            earlier.lost == lost
                && earlier.command == command
                && (earlier.epoch == epoch || (!lost && intent.is_none()))
        });
        if !repeats {
            out.push(Settled {
                index,
                command,
                attempt,
                epoch,
                lost,
                intent,
            });
        }
    }
    out
}

/// The last `intent` before a settling entry that the process of `epoch` journaled for `command`.
fn intent<'a>(before: &'a [Value], command: &Command, epoch: u64) -> Option<&'a Value> {
    before.iter().rev().find(|entry| {
        entry["phase"] == "intent"
            && entry["epoch"].as_u64() == Some(epoch)
            && Command::parse(entry).as_ref() == Some(command)
    })
}

/// The evidence bundle's `accounting.json`.
#[must_use]
pub fn accounting(requests: &[Value], warmups: &[Value], summary: &Value, epoch: u64) -> Value {
    let invalid_outputs = count(requests, "invalid_output");
    let interrupted_requests = count(requests, "interrupted");
    let counter = |name: &str| total(requests, |request| request[name].as_u64());
    let mut counters = serde_json::Map::new();
    for name in COUNTERS {
        counters.insert(name.to_owned(), counter(name));
    }
    counters.insert(
        "billed_cost_usd".to_owned(),
        total(requests, |request| request["billed_cost_usd"].as_f64()),
    );
    let mut tokenizers: Vec<&str> = requests
        .iter()
        .filter_map(|request| request["tokenizer"].as_str())
        .collect();
    tokenizers.sort_unstable();
    tokenizers.dedup();
    json!({
        "schema_version": SCHEMA_VERSION,
        "outcome": summary["verdict"],
        "attempts": requests,
        "warmups": warmups,
        "totals": {
            "model_requests": summary["model_requests"],
            "failed_attempts": summary["failed_attempts"],
            "invalid_outputs": invalid_outputs,
            "interrupted_requests": interrupted_requests,
            "prompt_tokens": summary["prompt_tokens"],
            "completion_tokens": summary["completion_tokens"],
            "model_ns": counters["total_duration_ns"]["sum"],
            "wall_ms_this_epoch": summary["wall_ms"],
            "epochs": epoch,
            "completeness": completeness_of(&[
                &counters["prompt_tokens_evaluated"],
                &counters["completion_tokens"],
            ]),
            "logical_input_tokens_kind": logical_kind(requests),
            "tokenizers": tokenizers,
            "counters": counters,
            "by_category": by_category(requests),
        },
        "note": "Totals include every request sent, whether it passed, failed verification, returned invalid output, could not reach the model, or was interrupted by a crash. A counter that a request did not report is null and counts under unknown_requests, never as 0, and a sum over some of the requests is partial. logical_input_tokens, prompt_tokens_evaluated and prompt_tokens_cached overlap, so they are never added together. A receipt reused after a restart, or a result journaled twice, is counted once. Warm-ups are listed apart and are not in the totals.",
        "compatibility": "Schema 2 (MME-9587) adds the prompt measurements, the provider's cache and duration counters, the request category, the billed cost and the completeness of each total. prompt_tokens keeps its schema 1 meaning, Ollama's prompt_eval_count, and equals prompt_tokens_evaluated. A request journaled before schema 2 has null prompt_bytes, prompt_chars, logical_input_tokens and billed_cost_usd, with logical_input_tokens_kind and billed_cost_status unknown. Schema 1 wrote 0 for a total that no request reported; schema 2 writes null.",
    })
}

/// The sums of the token counters and the cost for each request category that the run used.
fn by_category(requests: &[Value]) -> Value {
    let mut out = serde_json::Map::new();
    for name in CATEGORIES {
        let of: Vec<Value> = requests
            .iter()
            .filter(|request| request["request_category"] == name)
            .cloned()
            .collect();
        if of.is_empty() {
            continue;
        }
        let tokens = |counter: &str| total(&of, |request| request[counter].as_u64());
        let (evaluated, completion) = (
            tokens("prompt_tokens_evaluated"),
            tokens("completion_tokens"),
        );
        out.insert(
            name.to_owned(),
            json!({
                "requests": of.len(),
                "completeness": completeness_of(&[&evaluated, &completion]),
                "logical_input_tokens": tokens("logical_input_tokens")["sum"],
                "prompt_tokens_evaluated": evaluated["sum"],
                "prompt_tokens_cached": tokens("prompt_tokens_cached")["sum"],
                "completion_tokens": completion["sum"],
                "billed_cost_usd": total(&of, |request| request["billed_cost_usd"].as_f64())["sum"],
            }),
        );
    }
    Value::Object(out)
}

/// The total of one counter over `requests`. Its sum is over the requests that reported the
/// counter. It is `null` when none did, unless there are no requests, and then it is 0.
fn total<T>(requests: &[Value], read: impl Fn(&Value) -> Option<T>) -> Value
where
    T: std::iter::Sum<T> + Into<Value>,
{
    let known: Vec<T> = requests.iter().filter_map(read).collect();
    let (reported, unknown) = (known.len(), requests.len() - known.len());
    let sum = if reported == 0 && unknown > 0 {
        Value::Null
    } else {
        known.into_iter().sum::<T>().into()
    };
    json!({
        "sum": sum,
        "known_requests": reported,
        "unknown_requests": unknown,
        "completeness": completeness(reported, unknown),
    })
}

/// `complete` when every request reported a counter, `unknown` when none did, and `partial`
/// otherwise.
fn completeness(reported: usize, unknown: usize) -> &'static str {
    match (reported, unknown) {
        (_, 0) => "complete",
        (0, _) => "unknown",
        _ => "partial",
    }
}

/// The completeness of several totals together.
fn completeness_of(totals: &[&Value]) -> &'static str {
    let all = |state: &str| totals.iter().all(|total| total["completeness"] == state);
    if all("complete") {
        "complete"
    } else if all("unknown") {
        "unknown"
    } else {
        "partial"
    }
}

/// What a sum of logical input tokens is: `estimate` when any count in it is one, `unknown` when
/// no request has a count, and `exact` otherwise.
fn logical_kind(requests: &[Value]) -> &'static str {
    let mut counted = requests
        .iter()
        .filter(|request| request["logical_input_tokens"].is_u64())
        .peekable();
    if counted.peek().is_none() && !requests.is_empty() {
        "unknown"
    } else if counted.any(|request| request["logical_input_tokens_kind"] != "exact") {
        "estimate"
    } else {
        "exact"
    }
}

fn count(requests: &[Value], outcome: &str) -> usize {
    requests
        .iter()
        .filter(|request| request["outcome"].as_str() == Some(outcome))
        .count()
}
