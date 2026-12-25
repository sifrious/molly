//! MME-9587: what each model request consumed and cost, kept apart and never made up.
//!
//! Each journal here is built from the entries that the run loop writes: the `intent` with the
//! `request` that `model::request` measures, the `result` with a reply shaped as `model::ask`
//! gives it, and the `interrupted` entry of a lost request.

mod recorded;

use molly_run::accounting::{accounting, attempts, category, summary, warmups};
use molly_run::command::Command;
use molly_run::entry;
use molly_run::model::{TOKENIZER, request};
use molly_run::next::Conclusion;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

const PROMPT: &str = "Fix `add` in src/lib.rs. The test calls add(2, 3) and expects 5.";
const CODE: &str = "```rust\npub fn add(a: i64, b: i64) -> i64 { a + b }\n```";

fn ask(attempt: usize, stage: &str, prompt: &str) -> Command {
    Command::ModelRequest {
        attempt,
        stage: stage.to_owned(),
        prompt_sha256: sha256_hex(prompt.as_bytes()),
        tier: None,
    }
}

/// The `intent` that the run loop journals before it sends `prompt`.
fn intent(command: &Command, prompt: &str) -> Value {
    entry::request_intent(command, request(prompt))
}

/// A reply as `model::ask` journals it, with the counters that Ollama reported.
fn reply(
    response: &str,
    evaluated: Option<u64>,
    cached: Option<u64>,
    completion: Option<u64>,
) -> Value {
    json!({
        "response": response,
        "prompt_tokens": evaluated,
        "completion_tokens": completion,
        "total_duration_ns": 9_000,
        "request_ms": 12,
        "prompt_tokens_evaluated": evaluated,
        "prompt_tokens_cached": cached,
        "load_duration_ns": 1_000,
        "prompt_eval_duration_ns": 3_000,
        "eval_duration_ns": 5_000,
        "done_reason": "stop",
    })
}

fn verified(attempt: usize, outcome: &str) -> Value {
    let command = Command::Verify {
        attempt,
        diff_sha256: format!("diff-{attempt}"),
    };
    entry::result(
        &command,
        &json!({"diff": "+ x", "verdict": {"outcome": outcome}}),
    )
}

/// The entries in order, each sealed by the process of its epoch.
fn journal(bodies: Vec<(u64, Value)>) -> Vec<Value> {
    bodies
        .into_iter()
        .enumerate()
        .map(|(seq, (epoch, body))| entry::seal(body, seq, epoch, 1_000, ""))
        .collect()
}

fn ended(outcome: &str) -> Conclusion {
    Conclusion {
        verdict: json!({"outcome": outcome}),
        diff: String::new(),
    }
}

fn requests(entries: &[Value], outcome: &str) -> Vec<Value> {
    attempts(&recorded::last_plan("passed"), entries, &ended(outcome))
}

fn totals(requests: &[Value]) -> Value {
    let summary = summary(requests, &ended("PASS"), 5);
    accounting(requests, &[], &summary, 1)["totals"].clone()
}

/// One run that sends `PROMPT` once, to a model whose cache is in some state.
fn one_request(evaluated: u64, cached: Option<u64>) -> Value {
    let command = ask(1, "implement", PROMPT);
    let entries = journal(vec![
        (1, intent(&command, PROMPT)),
        (
            1,
            entry::result(&command, &reply(CODE, Some(evaluated), cached, Some(7))),
        ),
        (1, verified(1, "PASS")),
    ]);
    let mut requests = requests(&entries, "PASS");
    assert_eq!(requests.len(), 1);
    requests.remove(0)
}

#[test]
fn the_same_prompt_measures_the_same_cold_warm_or_partly_cached() {
    let cold = one_request(500, None);
    let warm = one_request(3, Some(497));
    let partial = one_request(200, Some(300));
    let logical = PROMPT.len().div_ceil(4) as u64;
    for (state, record) in [("cold", &cold), ("warm", &warm), ("partial", &partial)] {
        assert_eq!(record["prompt_bytes"], PROMPT.len(), "{state}");
        assert_eq!(record["prompt_chars"], PROMPT.chars().count(), "{state}");
        assert_eq!(
            record["prompt_sha256"],
            sha256_hex(PROMPT.as_bytes()),
            "{state}"
        );
        assert_eq!(record["logical_input_tokens"], logical, "{state}");
        assert_eq!(record["logical_input_tokens_kind"], "estimate", "{state}");
        assert_eq!(record["tokenizer"], TOKENIZER, "{state}");
    }
    assert_eq!(
        [
            &cold["prompt_tokens_evaluated"],
            &warm["prompt_tokens_evaluated"],
            &partial["prompt_tokens_evaluated"]
        ],
        [500, 3, 200]
    );
    assert_eq!(
        cold["prompt_tokens_cached"],
        Value::Null,
        "cold: Ollama said nothing about a cache"
    );
    assert_eq!(cold["prompt_cache_status"], "unknown");
    assert_eq!(warm["prompt_tokens_cached"], 497);
    assert_eq!(warm["prompt_cache_status"], "reported");
    assert_eq!(partial["prompt_tokens_cached"], 300);

    // A warm cache does not make the prompt any shorter, and the overlapping counters are summed
    // each on its own.
    let all = totals(&[cold, warm, partial]);
    let counters = &all["counters"];
    assert_eq!(counters["logical_input_tokens"]["sum"], 3 * logical);
    assert_eq!(counters["prompt_tokens_evaluated"]["sum"], 703);
    assert_eq!(counters["prompt_tokens_cached"]["sum"], 797);
    assert_eq!(counters["prompt_tokens_cached"]["completeness"], "partial");
    assert_eq!(
        all["prompt_tokens"], 703,
        "schema 1's total is the evaluated tokens"
    );
    assert_eq!(all["completeness"], "complete");
}

#[test]
fn counters_the_provider_did_not_report_stay_unknown() {
    let command = ask(1, "implement", PROMPT);
    let silent = json!({"response": CODE, "request_ms": 4});
    let entries = journal(vec![
        (1, intent(&command, PROMPT)),
        (1, entry::result(&command, &silent)),
        (1, verified(1, "PASS")),
    ]);
    let requests = requests(&entries, "PASS");
    let record = &requests[0];
    for name in [
        "prompt_tokens",
        "prompt_tokens_evaluated",
        "prompt_tokens_cached",
        "completion_tokens",
        "total_duration_ns",
        "load_duration_ns",
        "prompt_eval_duration_ns",
        "eval_duration_ns",
        "done_reason",
    ] {
        assert_eq!(record[name], Value::Null, "{name}");
    }
    assert_eq!(record["prompt_cache_status"], "unknown");
    assert_eq!(record["request_ms"], 4);
    assert!(
        record["logical_input_tokens"].is_u64(),
        "Molly measured the prompt itself"
    );

    let summary = summary(&requests, &ended("PASS"), 5);
    assert_eq!(summary["prompt_tokens"], Value::Null);
    assert_eq!(summary["completion_tokens"], Value::Null);
    assert_eq!(summary["accounting"]["completeness"], "unknown");
    assert_eq!(
        summary["accounting"]["unknown_requests"],
        json!({"logical_input_tokens": 0, "prompt_tokens_evaluated": 1, "prompt_tokens_cached": 1, "completion_tokens": 1})
    );
    let totals = totals(&requests);
    assert_eq!(totals["model_ns"], Value::Null, "no duration was reported");
    assert_eq!(totals["counters"]["request_ms"]["sum"], 4);
}

/// The process died while the model worked on the request, so its reply is lost. The next process
/// counts it as interrupted and sends it again. Both requests were sent and both count.
#[test]
fn an_interrupted_request_counts_with_unknown_tokens_and_its_resend_counts_too() {
    let command = ask(1, "implement", PROMPT);
    let entries = journal(vec![
        (1, intent(&command, PROMPT)),
        (2, entry::interrupted(&command, 1)),
        (2, intent(&command, PROMPT)),
        (
            2,
            entry::result(&command, &reply(CODE, Some(100), None, Some(10))),
        ),
        (2, verified(1, "PASS")),
    ]);
    let requests = requests(&entries, "PASS");
    let outcomes: Vec<(&Value, &Value)> = requests
        .iter()
        .map(|request| (&request["request_id"], &request["outcome"]))
        .collect();
    assert_eq!(
        outcomes,
        [
            (&json!("model-001-e1"), &json!("interrupted")),
            (&json!("model-001-e2"), &json!("patch_proposed")),
        ]
    );
    let lost = &requests[0];
    for name in [
        "prompt_tokens",
        "prompt_tokens_evaluated",
        "prompt_tokens_cached",
        "completion_tokens",
        "request_ms",
        "total_duration_ns",
    ] {
        assert_eq!(lost[name], Value::Null, "{name} of the lost request");
    }
    assert_eq!(
        lost["logical_input_tokens"], requests[1]["logical_input_tokens"],
        "what was sent is known from the intent"
    );
    assert_eq!(lost["prompt_bytes"], PROMPT.len());
    assert_eq!(lost["billed_cost_usd"], 0.0);

    let summary = summary(&requests, &ended("PASS"), 5);
    assert_eq!(summary["model_requests"], 2);
    assert_eq!(summary["accounting"]["interrupted_requests"], 1);
    assert_eq!(
        summary["prompt_tokens"], 100,
        "the sum of the request that reported"
    );
    assert_eq!(
        summary["accounting"]["completeness"], "partial",
        "and not a complete total"
    );
    assert_eq!(
        summary["accounting"]["unknown_requests"]["prompt_tokens_evaluated"],
        1
    );
    assert_eq!(
        summary["accounting"]["unknown_requests"]["logical_input_tokens"],
        0
    );
    assert_eq!(
        summary["accounting"]["logical_input_tokens"],
        2 * PROMPT.len().div_ceil(4) as u64,
        "the full cohort, the lost request included"
    );
}

#[test]
fn failed_invalid_and_unavailable_requests_are_in_the_totals() {
    let first = ask(1, "implement", PROMPT);
    let second = ask(2, "repair", "repair one");
    let third = ask(3, "repair", "repair two");
    let entries = journal(vec![
        (1, intent(&first, PROMPT)),
        (
            1,
            entry::result(&first, &reply(CODE, Some(100), None, Some(10))),
        ),
        (1, verified(1, "FAIL")),
        (1, intent(&second, "repair one")),
        (
            1,
            entry::result(
                &second,
                &reply("no code here", Some(120), Some(80), Some(30)),
            ),
        ),
        (1, intent(&third, "repair two")),
        (
            1,
            entry::result(
                &third,
                &json!({"error": "connection refused", "request_ms": 1}),
            ),
        ),
    ]);
    let requests = requests(&entries, "NOT_RUN");
    let outcomes: Vec<&Value> = requests.iter().map(|request| &request["outcome"]).collect();
    assert_eq!(
        outcomes,
        ["patch_proposed", "invalid_output", "model_unavailable"]
    );
    let totals = totals(&requests);
    assert_eq!(totals["model_requests"], 3);
    assert_eq!(totals["invalid_outputs"], 1);
    assert_eq!(totals["prompt_tokens"], 220);
    assert_eq!(totals["completion_tokens"], 40);
    assert_eq!(
        totals["completeness"], "partial",
        "the unavailable model reported nothing"
    );
    let logical = &totals["counters"]["logical_input_tokens"];
    assert_eq!(logical["known_requests"], 3, "every prompt was measured");
    assert_eq!(logical["completeness"], "complete");
}

#[test]
fn a_result_journaled_twice_is_counted_once() {
    let command = ask(1, "implement", PROMPT);
    let answer = entry::result(&command, &reply(CODE, Some(100), None, Some(10)));
    let entries = journal(vec![
        (1, intent(&command, PROMPT)),
        (1, answer.clone()),
        (1, answer),
        (1, verified(1, "PASS")),
    ]);
    let requests = requests(&entries, "PASS");
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]["verdict"], "PASS",
        "the repeat does not hide the verdict"
    );
    assert_eq!(summary(&requests, &ended("PASS"), 5)["prompt_tokens"], 100);
}

/// A later process reused the receipt and journaled it again without sending the request.
#[test]
fn a_receipt_that_a_later_process_journals_again_is_counted_once() {
    let command = ask(1, "implement", PROMPT);
    let answer = entry::result(&command, &reply(CODE, Some(100), None, Some(10)));
    let entries = journal(vec![
        (1, intent(&command, PROMPT)),
        (1, answer.clone()),
        (2, answer),
        (2, verified(1, "PASS")),
    ]);
    let requests = requests(&entries, "PASS");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["request_id"], "model-001-e1");
    assert_eq!(requests[0]["verdict"], "PASS");
}

/// A later process with another base asks the first prompt again, with an intent of its own.
#[test]
fn a_request_that_a_later_process_sends_again_counts_twice() {
    let command = ask(1, "implement", PROMPT);
    let entries = journal(vec![
        (1, intent(&command, PROMPT)),
        (
            1,
            entry::result(&command, &reply(CODE, Some(100), None, Some(10))),
        ),
        (2, intent(&command, PROMPT)),
        (
            2,
            entry::result(&command, &reply(CODE, Some(4), Some(96), Some(10))),
        ),
        (2, verified(1, "PASS")),
    ]);
    let requests = requests(&entries, "PASS");
    let ids: Vec<&Value> = requests
        .iter()
        .map(|request| &request["request_id"])
        .collect();
    assert_eq!(ids, ["model-001-e1", "model-001-e2"]);
    assert_eq!(summary(&requests, &ended("PASS"), 5)["prompt_tokens"], 104);
}

#[test]
fn a_lost_request_that_is_settled_twice_is_counted_once() {
    let command = ask(1, "implement", PROMPT);
    let entries = journal(vec![
        (1, intent(&command, PROMPT)),
        (2, entry::interrupted(&command, 1)),
        (3, entry::interrupted(&command, 1)),
    ]);
    let requests = requests(&entries, "NOT_RUN");
    assert_eq!(requests.len(), 1);
    assert_eq!(
        summary(&requests, &ended("NOT_RUN"), 5)["accounting"]["interrupted_requests"],
        1
    );
}

#[test]
fn measurements_of_another_prompt_are_not_used() {
    let command = ask(1, "implement", PROMPT);
    let entries = journal(vec![
        (
            1,
            entry::request_intent(&command, request("another prompt")),
        ),
        (
            1,
            entry::result(&command, &reply(CODE, Some(100), None, Some(10))),
        ),
    ]);
    let record = &requests(&entries, "PASS")[0];
    assert_eq!(record["prompt_bytes"], Value::Null);
    assert_eq!(record["logical_input_tokens"], Value::Null);
    assert_eq!(record["logical_input_tokens_kind"], "unknown");
}

/// The recorded runs were journaled with accounting schema 1: no prompt measurements, no cache
/// counter, no cost.
#[test]
fn a_request_journaled_before_schema_2_reads_as_unknown() {
    let run = "repaired";
    let requests = attempts(
        &recorded::last_plan(run),
        &recorded::journal(run),
        &recorded::conclusion(run),
    );
    assert_eq!(requests.len(), 2);
    for record in &requests {
        for name in [
            "prompt_bytes",
            "prompt_chars",
            "logical_input_tokens",
            "tokenizer",
            "provider",
        ] {
            assert_eq!(record[name], Value::Null, "{name}");
        }
        assert_eq!(record["logical_input_tokens_kind"], "unknown");
        assert_eq!(record["prompt_tokens_cached"], Value::Null);
        assert_eq!(record["billed_cost_usd"], Value::Null);
        assert_eq!(record["billed_cost_status"], "unknown");
        assert_eq!(
            record["prompt_tokens_evaluated"], record["prompt_tokens"],
            "schema 1's prompt_tokens was Ollama's prompt_eval_count"
        );
        assert_eq!(record["prompt_tokens_evaluated"], 100);
        assert_eq!(record["provider_version"], Value::Null);
        assert_eq!(
            record["prompt_eval_count_semantics"], "unknown",
            "no version, and no cached count to tell"
        );
        assert_eq!(record["prompt_input_tokens"], Value::Null);
        assert_eq!(record["prompt_tokens_uncached"], Value::Null);
    }
    let categories: Vec<&Value> = requests
        .iter()
        .map(|record| &record["request_category"])
        .collect();
    assert_eq!(categories, ["implementation", "repair"]);

    let summary = summary(&requests, &recorded::conclusion(run), 5);
    assert_eq!(
        summary["accounting"]["completeness"], "complete",
        "Ollama reported every token"
    );
    assert_eq!(summary["accounting"]["logical_input_tokens"], Value::Null);
    assert_eq!(
        summary["accounting"]["logical_input_tokens_kind"],
        "unknown"
    );
    assert_eq!(summary["accounting"]["billed_cost_usd"], Value::Null);
}

#[test]
fn every_stage_has_a_request_category() {
    for (stage, expected) in [
        ("implement", "implementation"),
        ("repair", "repair"),
        ("review", "review"),
        ("supervision", "supervision"),
        ("warmup", "warmup"),
        ("something else", "unknown"),
    ] {
        assert_eq!(category(stage), expected, "{stage}");
    }

    let stages = [
        (1, "implement", "p1"),
        (2, "repair", "p2"),
        (3, "review", "p3"),
        (4, "supervision", "p4"),
        (5, "repair", "p5"),
    ];
    let mut bodies = Vec::new();
    for (attempt, stage, prompt) in stages {
        let command = ask(attempt, stage, prompt);
        bodies.push((1, intent(&command, prompt)));
        bodies.push((
            1,
            entry::result(
                &command,
                &reply("none", Some(10 * attempt as u64), None, Some(1)),
            ),
        ));
    }
    let requests = requests(&journal(bodies), "NOT_RUN");
    let categories: Vec<&Value> = requests
        .iter()
        .map(|record| &record["request_category"])
        .collect();
    assert_eq!(
        categories,
        [
            "implementation",
            "repair",
            "review",
            "supervision",
            "repair"
        ]
    );
    let by_category = &totals(&requests)["by_category"];
    let names: Vec<&String> = by_category.as_object().expect("object").keys().collect();
    assert_eq!(names, ["implementation", "repair", "review", "supervision"]);
    assert_eq!(by_category["repair"]["requests"], 2);
    assert_eq!(by_category["repair"]["prompt_tokens_evaluated"], 70);
    assert_eq!(by_category["review"]["prompt_tokens_evaluated"], 30);
    assert_eq!(by_category["supervision"]["completion_tokens"], 1);
}

#[test]
fn a_local_request_bills_nothing_and_keeps_its_times() {
    let record = one_request(100, None);
    assert_eq!(record["provider"], "ollama");
    assert_eq!(record["billed_cost_usd"], 0.0);
    assert_eq!(record["billed_cost_status"], "local_zero");
    assert_eq!(record["request_ms"], 12);
    assert_eq!(record["total_duration_ns"], 9_000);
    assert_eq!(record["load_duration_ns"], 1_000);
    assert_eq!(record["prompt_eval_duration_ns"], 3_000);
    assert_eq!(record["eval_duration_ns"], 5_000);
    assert_eq!(record["done_reason"], "stop");

    let requests = [record];
    let summary = summary(&requests, &ended("PASS"), 5);
    assert_eq!(summary["accounting"]["billed_cost_usd"], 0.0);
    let totals = totals(&requests);
    assert_eq!(totals["counters"]["billed_cost_usd"]["sum"], 0.0);
    assert_eq!(
        totals["counters"]["billed_cost_usd"]["completeness"],
        "complete"
    );
    assert_eq!(totals["model_ns"], 9_000);
}

#[test]
fn a_warm_up_is_listed_apart_and_left_out_of_the_totals() {
    let command = ask(1, "implement", PROMPT);
    let mut loaded = json!({"phase": "warmup", "request_ms": 30, "request": request("")});
    for (name, value) in [
        ("prompt_tokens_evaluated", Value::Null),
        ("completion_tokens", Value::Null),
        ("load_duration_ns", json!(25_000_000)),
        ("done_reason", json!("load")),
    ] {
        loaded[name] = value;
    }
    let entries = journal(vec![
        (1, loaded.clone()),
        (1, loaded),
        (1, intent(&command, PROMPT)),
        (
            1,
            entry::result(&command, &reply(CODE, Some(100), None, Some(10))),
        ),
        (
            2,
            json!({"phase": "warmup", "request_ms": 2, "error": "model `m` is not installed"}),
        ),
    ]);
    let plan = recorded::last_plan("passed");
    let warmups = warmups(&plan, &entries);
    assert_eq!(warmups.len(), 2, "one for each process");
    assert_eq!(warmups[0]["request_category"], "warmup");
    assert_eq!(warmups[0]["outcome"], "loaded");
    assert_eq!(warmups[0]["load_duration_ns"], 25_000_000);
    assert_eq!(warmups[0]["prompt_bytes"], 0);
    assert_eq!(warmups[0]["billed_cost_status"], "local_zero");
    assert_eq!(warmups[1]["outcome"], "model_unavailable");
    assert_eq!(
        warmups[1]["billed_cost_status"], "unknown",
        "journaled before schema 2"
    );

    let requests = attempts(&plan, &entries, &ended("PASS"));
    let summary = summary(&requests, &ended("PASS"), 5);
    let accounting = accounting(&requests, &warmups, &summary, 2);
    assert_eq!(accounting["schema_version"], 2);
    assert_eq!(accounting["warmups"], json!(warmups));
    assert_eq!(accounting["totals"]["model_requests"], 1);
    assert_eq!(accounting["totals"]["counters"]["request_ms"]["sum"], 12);
    assert!(accounting["totals"]["by_category"].get("warmup").is_none());
}

#[test]
fn no_request_is_exactly_nothing() {
    let summary = summary(&[], &ended("NOT_RUN"), 5);
    assert_eq!(summary["prompt_tokens"], 0);
    assert_eq!(summary["accounting"]["logical_input_tokens"], 0);
    assert_eq!(summary["accounting"]["billed_cost_usd"], 0.0);
    assert_eq!(summary["accounting"]["completeness"], "complete");
    let totals = accounting(&[], &[], &summary, 1)["totals"].clone();
    assert_eq!(totals["counters"]["prompt_tokens_cached"]["sum"], 0);
    assert_eq!(totals["by_category"], json!({}));
}

/// One run that sends `PROMPT` once to an Ollama of `version`, which reports these counters.
fn one_request_on(version: Option<&str>, evaluated: Option<u64>, cached: Option<u64>) -> Value {
    let command = ask(1, "implement", PROMPT);
    let mut sent = request(PROMPT);
    sent["ollama_version"] = json!(version);
    let entries = journal(vec![
        (1, entry::request_intent(&command, sent)),
        (
            1,
            entry::result(&command, &reply(CODE, evaluated, cached, Some(7))),
        ),
        (1, verified(1, "PASS")),
    ]);
    requests(&entries, "PASS").remove(0)
}

/// The measurement of 13 December 2026 on Ollama 0.40.21: `prompt_eval_count` is the whole
/// prompt, cold and warm. The provider's counters keep their values, and the derived counts are
/// in no total.
#[test]
fn ollama_0_40_21_counts_the_whole_prompt_cold_and_warm() {
    let cold = one_request_on(Some("0.40.21"), Some(2462), Some(0));
    let warm = one_request_on(Some("0.40.21"), Some(2462), Some(2457));
    for (state, record, cached, uncached) in [("cold", &cold, 0, 2462), ("warm", &warm, 2457, 5)] {
        assert_eq!(record["provider_version"], "0.40.21", "{state}");
        assert_eq!(
            record["prompt_eval_count_semantics"], "whole_prompt",
            "{state}"
        );
        assert_eq!(record["prompt_input_tokens"], 2462, "{state}");
        assert_eq!(record["prompt_tokens_uncached"], uncached, "{state}");
        assert_eq!(record["prompt_tokens"], 2462, "{state}");
        assert_eq!(record["prompt_tokens_evaluated"], 2462, "{state}");
        assert_eq!(record["prompt_tokens_cached"], cached, "{state}");
    }
    let totals = totals(&[cold, warm]);
    assert_eq!(
        totals["prompt_tokens"], 4924,
        "the evaluated counts, with nothing added to them"
    );
    for derived in ["prompt_input_tokens", "prompt_tokens_uncached"] {
        assert!(totals["counters"].get(derived).is_none(), "{derived}");
    }
}

/// An older Ollama left the cached prefix out of `prompt_eval_count`, so it could report fewer
/// prompt tokens than it had cached.
#[test]
fn a_cached_count_above_the_prompt_count_is_uncached_only() {
    let record = one_request_on(None, Some(6), Some(394));
    assert_eq!(record["provider_version"], Value::Null);
    assert_eq!(record["prompt_eval_count_semantics"], "uncached_only");
    assert_eq!(record["prompt_input_tokens"], 400);
    assert_eq!(record["prompt_tokens_uncached"], 6);
    assert_eq!(record["prompt_tokens_evaluated"], 6);
    assert_eq!(record["prompt_tokens_cached"], 394);
}

#[test]
fn a_warm_request_on_an_unknown_version_is_not_guessed() {
    for version in [None, Some("0.34.4")] {
        let record = one_request_on(version, Some(2462), Some(2457));
        assert_eq!(record["provider_version"], json!(version));
        assert_eq!(record["prompt_eval_count_semantics"], "unknown");
        assert_eq!(record["prompt_input_tokens"], Value::Null);
        assert_eq!(record["prompt_tokens_uncached"], Value::Null);
        assert_eq!(record["prompt_tokens_cached"], 2457);
    }
}

#[test]
fn missing_counters_derive_nothing() {
    for version in [None, Some("0.40.22")] {
        let record = one_request_on(version, None, None);
        assert_eq!(record["prompt_input_tokens"], Value::Null, "{version:?}");
        assert_eq!(record["prompt_tokens_uncached"], Value::Null, "{version:?}");
    }
    let uncounted_cache = one_request_on(Some("0.40.22"), Some(2462), None);
    assert_eq!(uncounted_cache["prompt_input_tokens"], 2462);
    assert_eq!(
        uncounted_cache["prompt_tokens_uncached"],
        Value::Null,
        "Ollama did not say what it reused"
    );
}

/// A routed request to Claude journals `input_tokens` as `prompt_tokens`, and its cache reads and
/// writes only under `attempt_usage`. `input_tokens` leaves both out; the written tokens were
/// evaluated, the read ones were not.
#[test]
fn a_claude_request_counts_its_prompt_without_its_cache_reads() {
    let command = Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: sha256_hex(PROMPT.as_bytes()),
        tier: Some("sonnet".to_owned()),
    };
    let answered = json!({
        "response": CODE,
        "prompt_tokens": 120,
        "completion_tokens": 45,
        "total_duration_ns": null,
        "request_ms": 30,
        "attempt_usage": {
            "tier": "sonnet", "provider": "claude-code", "model": "claude-sonnet-5-5",
            "input_tokens": 120, "output_tokens": 45, "cache_read_tokens": 900,
            "cache_write_tokens": 30, "cost_usd": null, "route_sha256": null,
        },
    });
    let entries = journal(vec![
        (1, entry::request_intent(&command, request(PROMPT))),
        (1, entry::result(&command, &answered)),
        (1, verified(1, "PASS")),
    ]);
    let record = requests(&entries, "PASS").remove(0);
    assert_eq!(record["prompt_tokens_evaluated"], 120, "unchanged");
    assert_eq!(record["prompt_tokens_cached"], Value::Null, "unchanged");
    assert_eq!(record["provider_version"], Value::Null);
    assert_eq!(record["prompt_eval_count_semantics"], "uncached_only");
    assert_eq!(record["prompt_tokens_uncached"], 150);
    assert_eq!(record["prompt_input_tokens"], 1050);
}

#[test]
fn a_warm_up_records_the_ollama_version_it_was_sent_to() {
    let mut sent = request("");
    sent["ollama_version"] = json!("0.40.22");
    let loaded = json!({"phase": "warmup", "request_ms": 30, "request": sent,
        "prompt_tokens_evaluated": null, "prompt_tokens_cached": null, "done_reason": "load"});
    let warmups = warmups(&recorded::last_plan("passed"), &journal(vec![(1, loaded)]));
    assert_eq!(warmups[0]["provider_version"], "0.40.22");
    assert_eq!(warmups[0]["prompt_eval_count_semantics"], "whole_prompt");
    assert_eq!(
        warmups[0]["prompt_input_tokens"],
        Value::Null,
        "Ollama counted nothing"
    );
    assert_eq!(warmups[0]["prompt_tokens_uncached"], Value::Null);
}

/// A routed request to `provider`, as the run loop journals it: the route, then the `intent`
/// that `model::request` measures, which names `ollama` for every request.
fn routed(provider: &str, usage: Option<Value>, lost: bool) -> Vec<Value> {
    let command = Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: sha256_hex(PROMPT.as_bytes()),
        tier: Some("sonnet".to_owned()),
    };
    let route = Command::Route { attempt: 1 };
    let mut bodies = vec![
        (
            1,
            entry::result(
                &route,
                &json!({"route_sha256": null, "decision": {"tier": "sonnet", "provider": provider, "model": "m"}}),
            ),
        ),
        (1, entry::request_intent(&command, request(PROMPT))),
    ];
    if lost {
        bodies.push((2, entry::interrupted(&command, 1)));
        return journal(bodies);
    }
    let mut answered = json!({
        "response": CODE,
        "prompt_tokens": 120,
        "completion_tokens": 45,
        "total_duration_ns": null,
        "request_ms": 30,
    });
    if let Some(usage) = usage {
        answered["attempt_usage"] = usage;
    }
    bodies.push((1, entry::result(&command, &answered)));
    bodies.push((1, verified(1, "PASS")));
    journal(bodies)
}

fn usage(provider: &str, cost: Value) -> Value {
    json!({
        "tier": "sonnet", "provider": provider, "model": "claude-sonnet-5-5",
        "input_tokens": 120, "output_tokens": 45, "cache_read_tokens": 900,
        "cache_write_tokens": 30, "cost_usd": cost, "route_sha256": null,
    })
}

#[test]
fn a_routed_claude_request_is_recorded_with_its_provider_and_not_as_local() {
    let record = requests(
        &routed(
            "claude-code",
            Some(usage("claude-code", Value::Null)),
            false,
        ),
        "PASS",
    )
    .remove(0);
    assert_eq!(record["provider"], "claude-code");
    assert_eq!(record["billed_cost_usd"], Value::Null);
    assert_eq!(record["billed_cost_status"], "subscription");
    assert_eq!(record["prompt_eval_count_semantics"], "uncached_only");

    let record = requests(
        &routed(
            "anthropic-api",
            Some(usage("anthropic-api", json!(0.0123))),
            false,
        ),
        "PASS",
    )
    .remove(0);
    assert_eq!(record["provider"], "anthropic-api");
    assert_eq!(record["billed_cost_usd"], 0.0123);
    assert_eq!(record["billed_cost_status"], "reported");

    let record = requests(
        &routed(
            "anthropic-api",
            Some(usage("anthropic-api", Value::Null)),
            false,
        ),
        "PASS",
    )
    .remove(0);
    assert_eq!(record["provider"], "anthropic-api");
    assert_eq!(record["billed_cost_usd"], Value::Null);
    assert_eq!(record["billed_cost_status"], "unknown");
}

#[test]
fn a_routed_request_without_usage_takes_the_provider_of_its_route() {
    // The reply names no usage, as a refusal or an unavailable provider does.
    let record = requests(&routed("claude-code", None, false), "PASS").remove(0);
    assert_eq!(record["provider"], "claude-code");
    assert_eq!(record["billed_cost_status"], "subscription");

    // A lost routed request keeps the provider of its route.
    let record = requests(&routed("anthropic-api", None, true), "NOT_RUN").remove(0);
    assert_eq!(record["outcome"], "interrupted");
    assert_eq!(record["provider"], "anthropic-api");
    assert_eq!(record["billed_cost_usd"], Value::Null);
    assert_eq!(record["billed_cost_status"], "unknown");
}

#[test]
fn a_routed_ollama_request_still_bills_nothing() {
    let record = requests(
        &routed("ollama", Some(usage("ollama", Value::Null)), false),
        "PASS",
    )
    .remove(0);
    assert_eq!(record["provider"], "ollama");
    assert_eq!(record["billed_cost_usd"], 0.0);
    assert_eq!(record["billed_cost_status"], "local_zero");
}
