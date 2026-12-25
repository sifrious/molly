//! What became of a run's model requests, and what they consumed and cost, worked out from its
//! journal.
//!
//! Accounting schema 2 (MME-9587) keeps each counter of a request apart:
//!
//! - `logical_input_tokens`: the tokens of the whole prompt, counted by Molly with `tokenizer`
//!   before it was sent, whatever the model had cached. `logical_input_tokens_kind` says whether
//!   the count is `exact` or an `estimate`.
//! - `prompt_tokens_evaluated`: the provider's prompt count, Ollama's `prompt_eval_count`.
//!   `prompt_tokens` holds the same number under its schema 1 name.
//! - `prompt_tokens_cached`: the prompt tokens that the provider says it reused from its cache.
//! - `completion_tokens`: the tokens that the provider says it generated.
//!
//! The three input counters overlap, so none is added to another. A counter that nobody reported
//! is `null`, never 0, and every total says how many requests it is missing.
//!
//! What `prompt_eval_count` counts depends on the Ollama version. Older versions left a cached
//! prefix out of it; Ollama 0.40.21 and 0.40.22 count the whole prompt, the cached prefix
//! included. Each record says which reading applies in `prompt_eval_count_semantics`, with the
//! Ollama version in `provider_version`, and gives the two counts that follow from it:
//! `prompt_input_tokens`, the whole prompt as the provider counted it, and
//! `prompt_tokens_uncached`, the prompt tokens it evaluated rather than reused. See
//! [`prompt_input`]. Neither is added into a total.
//!
//! [`attempts_with_usage`] turns the records of [`attempts`] into `attempt.v1` records
//! (`contracts/wave0/schemas/attempt.schema.json`): it adds `schema_version`, `tier`,
//! `provider`, `usage` and `route_sha256` and keeps every other field.

use molly_verify::sha256_hex;
use serde_json::{Map, Value, json};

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
            let verified = view::judged(slice, request.attempt);
            let record = answered(model, entry, verified, unchanged);
            measured(record, id, request.epoch, sent, &entry["result"])
        };
        let reply = if request.lost {
            &Value::Null
        } else {
            &entry["result"]
        };
        out.push(executed(record, entries, request, sent, reply));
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
    let mut summary = json!({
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
    });
    // The codes of the checks that ended the run before the model was asked (MME-9774).
    let failed = &conclusion.verdict["preflight"]["failed"];
    if failed.as_array().is_some_and(|codes| !codes.is_empty()) {
        summary["preflight"] = failed.clone();
    }
    if let Some(stop) = crate::budget::stop_of(&conclusion.verdict) {
        summary["stop"] = stop.clone();
    }
    summary
}

/// What one result entry says about the request it belongs to.
fn answered(model: &str, entry: &Value, verified: Option<Value>, unchanged: bool) -> Value {
    let inputs = &entry["inputs"];
    let reply = &entry["result"];
    let (outcome, verdict) = match (Reply::of(reply), verified) {
        (Reply::Unavailable, _) if reply["error_kind"] == crate::budget::INTERRUPTED => {
            ("interrupted", json!("NOT_RUN"))
        }
        (Reply::Unavailable, _) => ("model_unavailable", json!("NOT_RUN")),
        (Reply::NoCode, _) => ("invalid_output", json!("NOT_RUN")),
        (Reply::Code(_), Some(verified)) if unreadable(&verified) => {
            ("invalid_output", json!("FAIL"))
        }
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

/// Whether molly-run itself refused the reply before any file was read out of it: the files
/// envelope cannot be read, it names no file, or a file is over the size limit. Such an
/// attempt proposed no patch. A reply refused for a path (`unauthorized_path`, ...) was a
/// patch the run refused to write, and stays `patch_proposed`.
fn unreadable(verified: &Value) -> bool {
    verified["verdict"]["refused_by"] == "molly-run"
        && verified["verdict"]["blockers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|blocker| {
                blocker.starts_with("reply_not_files_envelope: ")
                    || blocker == "reply_names_no_file"
                    || blocker.starts_with("file_too_large: ")
            })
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
    let version = text(sent, "ollama_version");
    let (provider, prompt_count, cached_count) = prompt_counts(sent, reply, &evaluated, &cached);
    let (semantics, input, uncached) =
        prompt_input(provider, version.as_str(), prompt_count, cached_count);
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
        ("provider_version", version),
        ("prompt_eval_count_semantics", json!(semantics)),
        ("prompt_input_tokens", json!(input)),
        ("prompt_tokens_uncached", json!(uncached)),
    ] {
        record[name] = value;
    }
    record
}

/// `record` with the provider that the request went to and what that provider billed.
///
/// A routed request journals `model::request` as its `intent`, which names `ollama` and
/// `local_zero` for every request, so [`measured`] copies those. The provider that answered is
/// the one its reply names under `attempt_usage`. A routed request whose reply names none (it
/// was lost, or the provider gave no reply) went to the provider of the route it was asked
/// under, and names none when the journal holds no such route. A request that was not routed
/// went to the local Ollama, as its `intent` says.
///
/// Ollama on a loopback address bills nothing, `local_zero`. `claude-code` is paid by
/// subscription and reports no cost for one request, so its cost is `null` and `subscription`.
/// `anthropic-api` is metered: its cost is the `cost_usd` its reply recorded, `reported`, or
/// `null` and `unknown` when it recorded none. A routed request whose provider is not known
/// has a `null` cost and `unknown`.
fn executed(
    mut record: Value,
    entries: &[Value],
    request: &Settled<'_>,
    sent: &Value,
    reply: &Value,
) -> Value {
    let routed = matches!(
        &request.command,
        Command::ModelRequest { tier: Some(_), .. }
    );
    let answered = reply["attempt_usage"]["provider"].as_str();
    let provider = match answered {
        Some(provider) => Some(provider.to_owned()),
        None if routed => crate::steps::route_of(&entries[..=request.index], request.attempt)
            .and_then(|route| route["decision"]["provider"].as_str().map(str::to_owned)),
        None => return record,
    };
    // The measurements are only the ones of this prompt, as in `measured`.
    let same_prompt = sent["prompt_sha256"] == record["prompt_sha256"];
    let (cost, status) = match provider.as_deref() {
        Some("ollama") => {
            record["provider"] = json!("ollama");
            if same_prompt && sent["billed_cost_status"] == "local_zero" {
                record["billed_cost_usd"] = json!(0.0);
                record["billed_cost_status"] = json!("local_zero");
            }
            return record;
        }
        Some("claude-code") => (Value::Null, "subscription"),
        Some("anthropic-api") => match reply["attempt_usage"]["cost_usd"].as_f64() {
            Some(cost) => (json!(cost), "reported"),
            None => (Value::Null, "unknown"),
        },
        Some(_) | None if !routed => return record,
        Some(_) | None => (Value::Null, "unknown"),
    };
    record["provider"] = json!(provider);
    record["billed_cost_usd"] = cost;
    record["billed_cost_status"] = json!(status);
    record
}

/// The provider that answered a request and its two prompt counts, as [`prompt_input`] reads
/// them. A routed reply names its provider under `attempt_usage`; any other reply came from
/// `model::ask`, the local Ollama client, and the provider is the one the `intent` named.
///
/// A Claude provider's `input_tokens`, which the reply journals as `prompt_tokens`, leaves out
/// the tokens it read from its cache (`cache_read_tokens`) and the ones it wrote to it
/// (`cache_write_tokens`). The written ones were evaluated too, so its count of evaluated tokens
/// is `input_tokens` plus `cache_write_tokens`, and unknown when either is.
fn prompt_counts<'a>(
    sent: &'a Value,
    reply: &'a Value,
    evaluated: &Value,
    cached: &Value,
) -> (Option<&'a str>, Option<u64>, Option<u64>) {
    let usage = &reply["attempt_usage"];
    match usage["provider"].as_str() {
        Some(provider) if provider != "ollama" => {
            let count = |name: &str| usage[name].as_u64();
            let processed = count("input_tokens")
                .zip(count("cache_write_tokens"))
                .and_then(|(input, written)| input.checked_add(written));
            (Some(provider), processed, count("cache_read_tokens"))
        }
        provider => (
            provider.or_else(|| sent["provider"].as_str()),
            evaluated.as_u64(),
            cached.as_u64(),
        ),
    }
}

/// The Ollama versions whose `prompt_eval_count` was measured to count the whole prompt, the
/// cached prefix included. On 13 December 2026, Ollama 0.40.21 gave the same prompt a
/// `prompt_eval_count` of 2462 cold, and 2462 again warm with a `prompt_eval_cached_count` of
/// 2457; 0.40.22 does the same. An older version left the cached prefix out, and no document
/// says which version changed it, so a version that is not listed here is not read by number.
const WHOLE_PROMPT_OLLAMA: [(u64, u64, u64); 2] = [(0, 40, 21), (0, 40, 22)];

/// How to read a request's prompt count, and the two counts that follow from it:
/// `(prompt_eval_count_semantics, prompt_input_tokens, prompt_tokens_uncached)`.
///
/// `evaluated` is the provider's prompt count (Ollama's `prompt_eval_count`) and `cached` the
/// prompt tokens it says it reused (`prompt_eval_cached_count`). The semantics is one of:
///
/// - `whole_prompt`: `evaluated` counts the whole prompt, the cached tokens included. The whole
///   prompt is `evaluated`, and the uncached tokens are `evaluated - cached`.
/// - `uncached_only`: `evaluated` leaves the cached prefix out. The uncached tokens are
///   `evaluated`, and the whole prompt is `evaluated + cached`.
/// - `unknown`: nothing says which. Both counts are `None`, except when Ollama reused nothing
///   (`cached` is 0): then both readings agree, and both counts are `evaluated`.
///
/// The provider decides first. `claude-code` and `anthropic-api` report `input_tokens` without
/// the cache reads, so they are `uncached_only`. Any other provider than Ollama is `unknown`.
/// A provider of `None` is read as Ollama: Molly journaled no provider before accounting schema
/// 2, and every reply with counts but without `attempt_usage` came from its local Ollama client.
/// A lost request or an error has no counts, so the reading changes nothing for it.
///
/// For Ollama, a version listed in [`WHOLE_PROMPT_OLLAMA`] is `whole_prompt`. Any other version,
/// or none, leaves it to the counts: a `cached` above `evaluated` cannot be part of it, so that
/// is `uncached_only`; anything else is `unknown`.
///
/// A derived count is `None` when a count it needs is unknown. Both are `None` when a whole
/// prompt is smaller than its cached part, which no reading explains. Nothing is guessed.
#[must_use]
pub fn prompt_input(
    provider: Option<&str>,
    version: Option<&str>,
    evaluated: Option<u64>,
    cached: Option<u64>,
) -> (&'static str, Option<u64>, Option<u64>) {
    let ollama = provider.is_none_or(|provider| provider == "ollama");
    let semantics = if !ollama {
        match provider {
            Some("claude-code" | "anthropic-api") => "uncached_only",
            _ => "unknown",
        }
    } else if version
        .and_then(release)
        .is_some_and(|release| WHOLE_PROMPT_OLLAMA.contains(&release))
    {
        "whole_prompt"
    } else if evaluated
        .zip(cached)
        .is_some_and(|(evaluated, cached)| cached > evaluated)
    {
        "uncached_only"
    } else {
        "unknown"
    };
    let (input, uncached) = match (semantics, evaluated, cached) {
        (_, None, _) => (None, None),
        ("whole_prompt", Some(evaluated), Some(cached)) if cached > evaluated => (None, None),
        ("whole_prompt", Some(evaluated), cached) => {
            (Some(evaluated), cached.map(|cached| evaluated - cached))
        }
        ("uncached_only", Some(evaluated), cached) => (
            cached.and_then(|cached| evaluated.checked_add(cached)),
            Some(evaluated),
        ),
        ("unknown", Some(evaluated), Some(0)) if ollama => (Some(evaluated), Some(evaluated)),
        _ => (None, None),
    };
    (semantics, input, uncached)
}

/// A version written `MAJOR.MINOR.PATCH` in digits, and nothing else.
fn release(version: &str) -> Option<(u64, u64, u64)> {
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    let mut parts = version.split('.');
    let release = (
        number(parts.next()?)?,
        number(parts.next()?)?,
        number(parts.next()?)?,
    );
    parts.next().is_none().then_some(release)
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
        "compatibility": "Schema 2 (MME-9587) adds the prompt measurements, the provider's cache and duration counters, the request category, the billed cost and the completeness of each total. prompt_tokens keeps its schema 1 meaning, Ollama's prompt_eval_count, and equals prompt_tokens_evaluated. A request journaled before schema 2 has null prompt_bytes, prompt_chars, logical_input_tokens and billed_cost_usd, with logical_input_tokens_kind and billed_cost_status unknown. Schema 1 wrote 0 for a total that no request reported; schema 2 writes null. Whether prompt_eval_count includes a cached prefix depends on the Ollama version: prompt_eval_count_semantics says whole_prompt, uncached_only or unknown, from the provider, the Ollama version in provider_version and the counters. prompt_input_tokens and prompt_tokens_uncached follow from it, are null when they cannot be known, and are in no total. A request journaled without an Ollama version has a null provider_version.",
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

/// The version every record from [`attempts_with_usage`] carries.
pub const ATTEMPT_SCHEMA_VERSION: &str = "attempt.v1";

/// What one attempt cost and who answered it, as the provider reported it. Strings are the
/// contract's own words (`common.schema.json` `tier` and `provider`): `local`, `haiku`,
/// `sonnet`, `opus`; `ollama`, `claude-code`, `anthropic-api`. A count the provider did not
/// report is `None`, never 0.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptUsage {
    pub attempt: u64,
    pub tier: String,
    pub provider: String,
    /// The model the provider says answered. `None` keeps the model the workflow named.
    pub model: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    /// Metered only.
    pub cost_usd: Option<f64>,
    /// SHA-256 of the `route.json` that chose this attempt, or `None` without routing.
    pub route_sha256: Option<String>,
}

impl AttemptUsage {
    /// How a request is paid for: `local`, `subscription` or `metered`.
    #[must_use]
    pub fn cost_class(&self) -> &'static str {
        match self.provider.as_str() {
            "claude-code" => "subscription",
            "anthropic-api" => "metered",
            _ => "local",
        }
    }

    /// What the schema and the routing rules forbid: an unknown tier or provider, Ollama on a
    /// Claude tier or a Claude provider on `local`, a model id that is not a model id, a
    /// `route_sha256` that is not lower-case hex SHA-256, a negative or non-finite cost.
    ///
    /// # Errors
    ///
    /// A sentence naming the first problem.
    pub fn validate(&self) -> Result<(), String> {
        if !["local", "haiku", "sonnet", "opus"].contains(&self.tier.as_str()) {
            return Err(format!("unknown tier {:?}", self.tier));
        }
        if !["ollama", "claude-code", "anthropic-api"].contains(&self.provider.as_str()) {
            return Err(format!("unknown provider {:?}", self.provider));
        }
        if (self.provider == "ollama") != (self.tier == "local") {
            return Err(format!(
                "tier {} does not go with provider {}",
                self.tier, self.provider
            ));
        }
        if let Some(model) = &self.model {
            if !is_model_id(model) {
                return Err(format!("{model:?} is not a model id"));
            }
        }
        if let Some(hash) = &self.route_sha256 {
            if !is_sha256(hash) {
                return Err("route_sha256 is not a lower-case hex SHA-256".to_owned());
            }
        }
        if self
            .cost_usd
            .is_some_and(|cost| !cost.is_finite() || cost < 0.0)
        {
            return Err("cost_usd must be a number of at least 0".to_owned());
        }
        Ok(())
    }

    /// The attempt as it was written before Claude providers: Ollama, tier `local`, the tokens
    /// of the record itself, no route.
    fn legacy(attempt: u64) -> Self {
        Self {
            attempt,
            tier: "local".to_owned(),
            provider: "ollama".to_owned(),
            model: None,
            input_tokens: None,
            output_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            cost_usd: None,
            route_sha256: None,
        }
    }

    /// The usage a model-request result entry records under `result.attempt_usage`, if the
    /// provider layer wrote one (see docs/rust/wave1/requests/r7-to-r1.md).
    #[must_use]
    pub fn from_entry(entry: &Value) -> Option<Self> {
        let usage = entry["result"].get("attempt_usage")?;
        let text = |name: &str| usage[name].as_str().map(str::to_owned);
        let count = |name: &str| usage[name].as_u64();
        Some(Self {
            attempt: entry["inputs"]["attempt"].as_u64()?,
            tier: text("tier")?,
            provider: text("provider")?,
            model: text("model"),
            input_tokens: count("input_tokens"),
            output_tokens: count("output_tokens"),
            cache_read_tokens: count("cache_read_tokens"),
            cache_write_tokens: count("cache_write_tokens"),
            cost_usd: usage["cost_usd"].as_f64(),
            route_sha256: text("route_sha256"),
        })
    }
}

/// The usage each model-request result in the journal recorded, in journal order. A request
/// sent again after a restart replaces the earlier one for its attempt. An entry whose usage
/// fails [`AttemptUsage::validate`] is left out; [`usages_and_problems`] says why.
#[must_use]
pub fn usages_from_journal(entries: &[Value]) -> Vec<AttemptUsage> {
    usages_and_problems(entries).0
}

/// [`usages_from_journal`] and the problems found, one sentence each, for the journal.
#[must_use]
pub fn usages_and_problems(entries: &[Value]) -> (Vec<AttemptUsage>, Vec<String>) {
    let mut found: Vec<AttemptUsage> = Vec::new();
    let mut problems = Vec::new();
    for entry in entries {
        if entry["command"].as_str() != Some("model_request")
            || entry["phase"].as_str() != Some("result")
        {
            continue;
        }
        let Some(usage) = AttemptUsage::from_entry(entry) else {
            continue;
        };
        found.retain(|other| other.attempt != usage.attempt);
        match usage.validate() {
            Ok(()) => found.push(usage),
            Err(problem) => problems.push(format!("attempt {}: {problem}", usage.attempt)),
        }
    }
    (found, problems)
}

/// [`attempts`] as `attempt.v1` records. `usages` says who answered which attempt; an attempt
/// it does not name is read as the legacy Ollama attempt, whose `usage` is the record's own
/// `prompt_tokens` and `completion_tokens` (an interrupted record has none, so its counts are
/// null). `prompt_tokens` and `completion_tokens` stay, equal to `usage.input_tokens` and
/// `usage.output_tokens`, so the totals do not change. See [`with_usage`] for what a bad usage
/// does.
#[must_use]
pub fn attempts_with_usage(
    plan: &Plan,
    entries: &[Value],
    conclusion: &Conclusion,
    usages: &[AttemptUsage],
) -> Vec<Value> {
    attempts(plan, entries, conclusion)
        .into_iter()
        .map(|record| with_usage(record, usages))
        .collect()
}

/// One legacy record as an `attempt.v1` record, or the reason it cannot be one: the usage for
/// its attempt fails [`AttemptUsage::validate`], or no model is known for it (a routed attempt
/// whose provider reported none has an empty `model`).
///
/// # Errors
///
/// A sentence naming the problem.
pub fn try_with_usage(record: Value, usages: &[AttemptUsage]) -> Result<Value, String> {
    let attempt = record["attempt"].as_u64().unwrap_or(0);
    let usage = usages
        .iter()
        .find(|usage| usage.attempt == attempt)
        .cloned()
        .unwrap_or_else(|| AttemptUsage::legacy(attempt));
    usage.validate()?;
    let model = usage
        .model
        .clone()
        .filter(|model| !model.is_empty())
        .or_else(|| record["model"].as_str().map(str::to_owned))
        .unwrap_or_default();
    if !is_model_id(&model) {
        return Err(format!("no model is known for attempt {attempt}"));
    }
    Ok(build(record, &usage))
}

/// [`try_with_usage`], and when it refuses, the legacy record instead (tier `local`, provider
/// `ollama`, the record's own counts) with the reason in `note`, so a bad usage never writes a
/// wrong tier and never loses the attempt. A model that is unknown is written as `unknown`.
#[must_use]
pub fn with_usage(record: Value, usages: &[AttemptUsage]) -> Value {
    let Err(problem) = try_with_usage(record.clone(), usages) else {
        return try_with_usage(record, usages).unwrap_or(Value::Null);
    };
    let attempt = record["attempt"].as_u64().unwrap_or(0);
    let mut built = build(record, &AttemptUsage::legacy(attempt));
    if !built["model"].as_str().is_some_and(is_model_id) {
        built["model"] = json!("unknown");
    }
    let note = format!("usage not recorded: {problem}");
    built["note"] = match built["note"].as_str() {
        Some(old) => json!(format!("{old} {note}")),
        None => json!(note),
    };
    built
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `common.schema.json` `model_id`: 1 to 120 characters, `[A-Za-z0-9][A-Za-z0-9._:/@-]*`.
fn is_model_id(text: &str) -> bool {
    let mut bytes = text.bytes();
    text.len() <= 120
        && bytes.next().is_some_and(|b| b.is_ascii_alphanumeric())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b"._:/@-".contains(&b))
}

/// The fields accounting schema 2 (MME-9587) adds to each record of `accounting.json`.
/// `attempt.v1` allows no field beyond its schema, so its records leave these out. An
/// interrupted record keeps `epoch`, which `attempt.v1` has.
const SCHEMA_2_FIELDS: [&str; 21] = [
    "request_id",
    "request_category",
    "provider",
    "prompt_bytes",
    "prompt_chars",
    "logical_input_tokens",
    "logical_input_tokens_kind",
    "tokenizer",
    "prompt_tokens_evaluated",
    "prompt_tokens_cached",
    "prompt_cache_status",
    "load_duration_ns",
    "prompt_eval_duration_ns",
    "eval_duration_ns",
    "done_reason",
    "billed_cost_usd",
    "billed_cost_status",
    "provider_version",
    "prompt_eval_count_semantics",
    "prompt_input_tokens",
    "prompt_tokens_uncached",
];

/// The legacy record plus `usage`'s fields.
fn build(record: Value, usage: &AttemptUsage) -> Value {
    let answered = record["outcome"].as_str() != Some("interrupted");
    // The record's own counts win when the provider layer wrote none, and are what
    // `usage` repeats, so the two never disagree.
    let input = usage
        .input_tokens
        .or_else(|| answered.then(|| record["prompt_tokens"].as_u64()).flatten());
    let output = usage.output_tokens.or_else(|| {
        answered
            .then(|| record["completion_tokens"].as_u64())
            .flatten()
    });

    let Value::Object(old) = record else {
        return record;
    };
    let mut out = Map::new();
    out.insert("schema_version".to_owned(), json!(ATTEMPT_SCHEMA_VERSION));
    for (key, value) in old {
        if SCHEMA_2_FIELDS.contains(&key.as_str()) {
            continue;
        }
        let value = match (key.as_str(), &usage.model) {
            ("model", Some(model)) if !model.is_empty() => json!(model),
            ("prompt_tokens", _) if answered && input.is_some() => json!(input),
            ("completion_tokens", _) if answered && output.is_some() => json!(output),
            _ => value,
        };
        out.insert(key, value);
    }
    out.insert("tier".to_owned(), json!(usage.tier));
    out.insert("provider".to_owned(), json!(usage.provider));
    out.insert(
        "usage".to_owned(),
        json!({
            "input_tokens": input,
            "output_tokens": output,
            "cache_read_tokens": usage.cache_read_tokens,
            "cache_write_tokens": usage.cache_write_tokens,
            "cost_class": usage.cost_class(),
            "cost_usd": if usage.cost_class() == "metered" { json!(usage.cost_usd) } else { Value::Null },
        }),
    );
    out.insert("route_sha256".to_owned(), json!(usage.route_sha256));
    Value::Object(out)
}

/// The record of a tier-zero attempt: a patch applied without a model (`pack::tier_zero`).
/// Tier `local`, provider `ollama` (the contract has no provider for "none"), usage all
/// null, model `tier-zero`.
#[must_use]
pub fn tier_zero_usage(attempt: u64, route_sha256: Option<String>) -> AttemptUsage {
    AttemptUsage {
        attempt,
        tier: "local".to_owned(),
        provider: "ollama".to_owned(),
        model: Some(TIER_ZERO_MODEL.to_owned()),
        input_tokens: None,
        output_tokens: None,
        cache_read_tokens: None,
        cache_write_tokens: None,
        cost_usd: None,
        route_sha256,
    }
}

/// The `model` of an attempt that no model answered.
pub const TIER_ZERO_MODEL: &str = "tier-zero";

/// True for an attempt that no model answered (a tier-zero patch). The record has to carry
/// provider `ollama` because the contract has no "none" provider, so it is told apart by its
/// model; see docs/rust/wave1/contract-issues/r7.md.
#[must_use]
pub fn is_tier_zero(request: &Value) -> bool {
    request["model"].as_str() == Some(TIER_ZERO_MODEL)
}

/// How many attempts were tier-zero patches. They are not model requests: keep them out of
/// `model_requests` and every total.
#[must_use]
pub fn tier_zero_attempts(requests: &[Value]) -> usize {
    requests
        .iter()
        .filter(|request| is_tier_zero(request))
        .count()
}

/// What the attempts spent, per tier: requests, input and output tokens, and the metered
/// dollars reported. `accounting.json` can carry it as `totals_by_tier`. Tier-zero patches
/// are not counted (see [`is_tier_zero`]).
#[must_use]
pub fn totals_by_tier(requests: &[Value]) -> Value {
    let requests: Vec<Value> = requests
        .iter()
        .filter(|request| !is_tier_zero(request))
        .cloned()
        .collect();
    let requests = requests.as_slice();
    let mut tiers: Vec<String> = Vec::new();
    for request in requests {
        if let Some(tier) = request["tier"].as_str() {
            if !tiers.iter().any(|seen| seen == tier) {
                tiers.push(tier.to_owned());
            }
        }
    }
    tiers.sort();
    let mut out = Map::new();
    for tier in tiers {
        let of_tier: Vec<&Value> = requests
            .iter()
            .filter(|request| request["tier"].as_str() == Some(tier.as_str()))
            .collect();
        let tokens = |side: &str| -> u64 {
            of_tier
                .iter()
                .filter_map(|request| request["usage"][side].as_u64())
                .sum()
        };
        let dollars: f64 = of_tier
            .iter()
            .filter_map(|request| request["usage"]["cost_usd"].as_f64())
            .fold(0.0, |total, cost| total + cost);
        out.insert(
            tier,
            json!({
                "requests": of_tier.len(),
                "input_tokens": tokens("input_tokens"),
                "output_tokens": tokens("output_tokens"),
                "cost_usd": dollars,
            }),
        );
    }
    Value::Object(out)
}

/// What a failed provider request becomes: the attempt's `outcome` and, where the run must
/// stop, the exit-5 stop reason (`contracts/wave0/exit-codes.md`). `kind` is the variant of
/// `molly_provider::ProviderError` in snake case: `unavailable`, `timeout`, `rate_limited`,
/// `token_cap`, `invalid`, `unsupported`, `interrupted`. `rate_limited` stops the run only
/// when `fallback_allowed` is false.
///
/// # Errors
///
/// A kind that is not listed: the caller has a new error variant to map, and a wrong outcome
/// here would be written into accounting.json.
pub fn provider_error_outcome(
    kind: &str,
    fallback_allowed: bool,
) -> Result<(&'static str, Option<&'static str>), String> {
    match kind {
        "unavailable" | "timeout" | "unsupported" => Ok(("model_unavailable", None)),
        "rate_limited" => Ok((
            "model_unavailable",
            (!fallback_allowed).then_some("usage_window_exhausted"),
        )),
        "token_cap" => Ok(("model_unavailable", Some("token_cap_reached"))),
        "interrupted" => Ok(("interrupted", None)),
        "invalid" => Ok(("invalid_output", None)),
        other => Err(format!("unknown provider error kind {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(blocker: &str) -> Value {
        json!({"diff": "", "verdict": {
            "outcome": "FAIL", "blockers": ["candidate_refused", blocker], "refused_by": "molly-run"}})
    }

    fn outcome(verified: Value) -> (String, Value) {
        let entry = json!({
            "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": "a"},
            "result": {"response": "```x\ncode\n```", "prompt_tokens": 1, "completion_tokens": 1},
        });
        let record = answered("m", &entry, Some(verified), false);
        (
            record["outcome"].as_str().unwrap_or("").to_owned(),
            record["verdict"].clone(),
        )
    }

    #[test]
    fn a_reply_molly_run_could_not_read_is_invalid_output() {
        for blocker in [
            "reply_not_files_envelope: no JSON",
            "reply_names_no_file",
            "file_too_large: a.rs",
        ] {
            assert_eq!(
                outcome(refused(blocker)),
                ("invalid_output".to_owned(), json!("FAIL")),
                "{blocker}"
            );
        }
    }

    #[test]
    fn a_request_whose_provider_was_interrupted_is_an_interrupted_attempt() {
        let entry = json!({
            "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": "a"},
            "result": {"error": "request interrupted", "error_kind": "interrupted", "request_ms": 0},
        });
        assert_eq!(answered("m", &entry, None, false)["outcome"], "interrupted");
    }

    #[test]
    fn a_reply_refused_for_a_path_was_still_a_patch() {
        assert_eq!(
            outcome(refused("unauthorized_path: x")),
            ("patch_proposed".to_owned(), json!("FAIL"))
        );
        let verifier = json!({"diff": "d", "verdict": {"outcome": "FAIL",
            "blockers": ["reply_names_no_file"], "refused_by": "molly-verify"}});
        assert_eq!(outcome(verifier).0, "patch_proposed");
    }

    /// The measurement of 13 December 2026: the same prompt on Ollama 0.40.21, cold and then
    /// warm. `prompt_eval_count` is the whole prompt both times.
    #[test]
    fn ollama_0_40_21_counts_the_whole_prompt_cold_and_warm() {
        let ollama = Some("ollama");
        assert_eq!(
            prompt_input(ollama, Some("0.40.21"), Some(2462), Some(0)),
            ("whole_prompt", Some(2462), Some(2462)),
            "cold"
        );
        assert_eq!(
            prompt_input(ollama, Some("0.40.21"), Some(2462), Some(2457)),
            ("whole_prompt", Some(2462), Some(5)),
            "warm"
        );
        assert_eq!(
            prompt_input(ollama, Some("0.40.22"), Some(2462), Some(2457)),
            ("whole_prompt", Some(2462), Some(5)),
        );
    }

    #[test]
    fn a_whole_prompt_without_a_cached_count_has_no_uncached_count() {
        assert_eq!(
            prompt_input(Some("ollama"), Some("0.40.22"), Some(2462), None),
            ("whole_prompt", Some(2462), None)
        );
    }

    /// No reading explains a whole prompt that is smaller than its cached part.
    #[test]
    fn a_whole_prompt_smaller_than_its_cache_derives_nothing() {
        assert_eq!(
            prompt_input(Some("ollama"), Some("0.40.21"), Some(6), Some(394)),
            ("whole_prompt", None, None)
        );
    }

    /// An older Ollama left the cached prefix out: a cached count above the prompt count proves
    /// it, whatever the version says or does not say.
    #[test]
    fn a_cached_count_above_the_prompt_count_is_uncached_only() {
        for version in [None, Some("0.34.4"), Some("not a version")] {
            assert_eq!(
                prompt_input(Some("ollama"), version, Some(6), Some(394)),
                ("uncached_only", Some(400), Some(6)),
                "{version:?}"
            );
        }
    }

    #[test]
    fn a_warm_request_on_an_unknown_version_is_unknown() {
        for version in [
            None,
            Some("0.34.4"),
            Some("0.40.20"),
            Some("0.40.23"),
            Some("0.40.21-rc1"),
            Some(""),
        ] {
            assert_eq!(
                prompt_input(Some("ollama"), version, Some(2462), Some(2457)),
                ("unknown", None, None),
                "{version:?}"
            );
            assert_eq!(
                prompt_input(Some("ollama"), version, Some(2462), None),
                ("unknown", None, None),
                "{version:?}: nothing says what was cached"
            );
        }
    }

    /// Nothing was cached, so both readings give the same numbers.
    #[test]
    fn a_cold_request_on_an_unknown_version_still_has_its_counts() {
        assert_eq!(
            prompt_input(Some("ollama"), None, Some(2462), Some(0)),
            ("unknown", Some(2462), Some(2462))
        );
    }

    #[test]
    fn missing_counters_derive_nothing() {
        for (provider, version) in [
            (Some("ollama"), Some("0.40.21")),
            (Some("ollama"), None),
            (Some("claude-code"), None),
            (None, None),
        ] {
            let (_, input, uncached) = prompt_input(provider, version, None, Some(5));
            assert_eq!((input, uncached), (None, None), "{provider:?}");
            let (_, input, uncached) = prompt_input(provider, version, None, None);
            assert_eq!((input, uncached), (None, None), "{provider:?}");
        }
    }

    /// Claude's `input_tokens` leave the cache reads out.
    #[test]
    fn a_claude_provider_counts_without_its_cache_reads() {
        for provider in ["claude-code", "anthropic-api"] {
            assert_eq!(
                prompt_input(Some(provider), None, Some(150), Some(900)),
                ("uncached_only", Some(1050), Some(150)),
                "{provider}"
            );
            assert_eq!(
                prompt_input(Some(provider), Some("0.40.21"), Some(150), None),
                ("uncached_only", None, Some(150)),
                "{provider}: the Ollama version is not about it"
            );
        }
    }

    #[test]
    fn nothing_is_assumed_about_an_unknown_provider() {
        assert_eq!(
            prompt_input(Some("amp"), Some("0.40.21"), Some(10), Some(0)),
            ("unknown", None, None)
        );
    }

    /// Molly journaled no provider before schema 2, and only its Ollama client did then.
    #[test]
    fn a_request_without_a_provider_is_read_as_ollama() {
        assert_eq!(
            prompt_input(None, None, Some(6), Some(394)),
            ("uncached_only", Some(400), Some(6))
        );
        assert_eq!(
            prompt_input(None, None, Some(100), Some(0)),
            ("unknown", Some(100), Some(100))
        );
    }

    #[test]
    fn a_release_is_three_numbers_and_nothing_else() {
        assert_eq!(release("0.40.21"), Some((0, 40, 21)));
        for odd in [
            "0.40",
            "0.40.21.1",
            "0.40.21-rc1",
            "v0.40.21",
            "0..21",
            " 0.40.21",
            "",
        ] {
            assert_eq!(release(odd), None, "{odd}");
        }
    }

    /// A routed Claude reply journals `input_tokens` as `prompt_tokens`, and its cache reads and
    /// writes only under `attempt_usage`.
    #[test]
    fn a_routed_claude_reply_counts_its_cache_writes_as_evaluated() {
        let reply = json!({"prompt_tokens": 120, "attempt_usage": {"provider": "claude-code",
            "input_tokens": 120, "cache_read_tokens": 900, "cache_write_tokens": 30}});
        let sent = json!({"provider": "ollama"});
        assert_eq!(
            prompt_counts(&sent, &reply, &json!(120), &Value::Null),
            (Some("claude-code"), Some(150), Some(900))
        );
        let unwritten = json!({"attempt_usage": {"provider": "anthropic-api",
            "input_tokens": 120, "cache_read_tokens": 900, "cache_write_tokens": null}});
        assert_eq!(
            prompt_counts(&sent, &unwritten, &json!(120), &Value::Null),
            (Some("anthropic-api"), None, Some(900))
        );
        let ollama = json!({"attempt_usage": {"provider": "ollama", "input_tokens": 40}});
        assert_eq!(
            prompt_counts(&Value::Null, &ollama, &json!(40), &Value::Null),
            (Some("ollama"), Some(40), None)
        );
        assert_eq!(
            prompt_counts(&Value::Null, &json!({}), &json!(40), &json!(2)),
            (None, Some(40), Some(2))
        );
    }
}
