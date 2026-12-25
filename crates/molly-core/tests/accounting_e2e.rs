//! MME-9587: the real `molly-core` binary records what each model request consumed, against a
//! scripted Ollama whose cache is cold, warm or partly warm, that reports nothing, or that a crash
//! interrupts. The measurements are checked against the exact prompt that Ollama received.

mod support;

use molly_verify::sha256_hex;
use serde_json::{Value, json};
use support::{FIXED, FakeOllama, Reply, Run, fake_ollama, kill_9, wait_until};

/// A file of the evidence bundle.
fn evidence(run: &Run, name: &str) -> Value {
    let file = run.root.join("evidence").join(run.run_id).join(name);
    serde_json::from_slice(&std::fs::read(file).expect(name)).expect("json")
}

/// The prompts that the model received, in order.
fn received(model: &FakeOllama) -> Vec<String> {
    model.prompts.lock().expect("lock").clone()
}

/// A run whose one request the model answers with these counters, its summary, the request as
/// `accounting.json` records it, and the prompt the model received.
fn counted(run_id: &'static str, counters: Value) -> (Value, Value, String) {
    let model = fake_ollama(vec![Reply::Counted(FIXED, counters)]);
    let run = Run::new(run_id, &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let accounting = evidence(&run, "accounting.json");
    let requests = accounting["attempts"].as_array().expect("attempts");
    assert_eq!(requests.len(), 1, "{accounting}");
    let prompts = received(&model);
    assert_eq!(prompts.len(), 1);
    (summary, requests[0].clone(), prompts[0].clone())
}

#[test]
fn the_same_prompt_counts_the_same_cold_warm_and_partly_cached() {
    let times = json!({"eval_count": 50, "total_duration": 2_000_000, "load_duration": 900_000, "prompt_eval_duration": 600_000, "eval_duration": 500_000, "done_reason": "stop"});
    let with = |more: Value| {
        let mut counters = times.clone();
        for (name, value) in more.as_object().expect("object") {
            counters[name] = value.clone();
        }
        counters
    };
    let cold = counted("cache-cold", with(json!({"prompt_eval_count": 400})));
    let warm = counted(
        "cache-warm",
        with(json!({"prompt_eval_count": 6, "prompt_eval_cached_count": 394})),
    );
    let partial = counted(
        "cache-partial",
        with(json!({"prompt_eval_count": 150, "prompt_eval_cached_count": 250})),
    );

    let prompt = &cold.2;
    assert_eq!(&warm.2, prompt, "every run sends the same prompt");
    assert_eq!(&partial.2, prompt);
    for (state, (summary, record, _)) in [("cold", &cold), ("warm", &warm), ("partial", &partial)] {
        assert_eq!(record["prompt_bytes"], prompt.len(), "{state}");
        assert_eq!(record["prompt_chars"], prompt.chars().count(), "{state}");
        assert_eq!(
            record["prompt_sha256"],
            sha256_hex(prompt.as_bytes()),
            "{state}"
        );
        assert_eq!(
            record["logical_input_tokens"],
            prompt.len().div_ceil(4),
            "{state}"
        );
        assert_eq!(record["logical_input_tokens_kind"], "estimate", "{state}");
        assert_eq!(record["tokenizer"], "utf8_bytes_div_4_ceil_v1", "{state}");
        assert_eq!(record["request_category"], "implementation", "{state}");
        assert_eq!(record["request_id"], "model-001-e1", "{state}");
        assert_eq!(record["completion_tokens"], 50, "{state}");
        assert_eq!(record["load_duration_ns"], 900_000, "{state}");
        assert_eq!(record["prompt_eval_duration_ns"], 600_000, "{state}");
        assert_eq!(record["eval_duration_ns"], 500_000, "{state}");
        assert_eq!(record["done_reason"], "stop", "{state}");
        assert_eq!(record["billed_cost_usd"], 0.0, "{state}");
        assert_eq!(record["billed_cost_status"], "local_zero", "{state}");
        assert_eq!(summary["accounting"]["schema_version"], 2, "{state}");
        assert_eq!(summary["accounting"]["completeness"], "complete", "{state}");
        assert_eq!(
            summary["accounting"]["logical_input_tokens"],
            prompt.len().div_ceil(4),
            "{state}: a cached prefix is still part of the prompt"
        );
    }
    let evaluated = |run: &(Value, Value, String)| run.1["prompt_tokens_evaluated"].clone();
    let cached = |run: &(Value, Value, String)| run.1["prompt_tokens_cached"].clone();
    assert_eq!(
        [evaluated(&cold), evaluated(&warm), evaluated(&partial)],
        [400, 6, 150]
    );
    assert_eq!(
        [cached(&cold), cached(&warm), cached(&partial)],
        [Value::Null, json!(394), json!(250)]
    );
    assert_eq!(cold.1["prompt_cache_status"], "unknown");
    assert_eq!(warm.1["prompt_cache_status"], "reported");
    assert_eq!(
        [
            &cold.0["prompt_tokens"],
            &warm.0["prompt_tokens"],
            &partial.0["prompt_tokens"]
        ],
        [400, 6, 150],
        "the summary's prompt_tokens are the evaluated tokens, never the evaluated plus the cached"
    );
}

#[test]
fn a_model_that_reports_no_counters_leaves_them_unknown() {
    let (summary, record, prompt) = counted("no-counters", json!({}));
    assert_eq!(summary["prompt_tokens"], Value::Null, "{summary}");
    assert_eq!(summary["completion_tokens"], Value::Null, "{summary}");
    assert_eq!(summary["accounting"]["completeness"], "unknown");
    assert_eq!(
        summary["accounting"]["unknown_requests"],
        json!({"logical_input_tokens": 0, "prompt_tokens_evaluated": 1, "prompt_tokens_cached": 1, "completion_tokens": 1})
    );
    for name in [
        "prompt_tokens",
        "prompt_tokens_evaluated",
        "prompt_tokens_cached",
        "completion_tokens",
        "total_duration_ns",
        "load_duration_ns",
    ] {
        assert_eq!(record[name], Value::Null, "{name}");
    }
    assert_eq!(record["logical_input_tokens"], prompt.len().div_ceil(4));
    assert!(
        record["request_ms"].is_u64(),
        "Molly timed the request itself"
    );
}

/// The process dies while the model works on the request. The next process counts the lost
/// request, sends it again and passes. Both requests count, and the lost one is still measured.
#[test]
fn a_request_lost_in_a_crash_is_measured_and_its_tokens_stay_unknown() {
    let model = fake_ollama(vec![
        Reply::Hang,
        Reply::Counted(FIXED, json!({"prompt_eval_count": 90, "eval_count": 9})),
    ]);
    let run = Run::new("lost-and-measured", &model.url);
    let mut first = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut first);
    run.expire_lease();
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["model_requests"], 2);
    assert_eq!(summary["prompt_tokens"], 90);
    assert_eq!(summary["completion_tokens"], 9);
    assert_eq!(summary["accounting"]["interrupted_requests"], 1);
    assert_eq!(summary["accounting"]["completeness"], "partial");

    let accounting = evidence(&run, "accounting.json");
    let (lost, sent) = (&accounting["attempts"][0], &accounting["attempts"][1]);
    assert_eq!(lost["outcome"], "interrupted");
    assert_eq!(lost["request_id"], "model-001-e1");
    assert_eq!(sent["request_id"], "model-001-e2");
    for name in [
        "prompt_bytes",
        "prompt_chars",
        "prompt_sha256",
        "logical_input_tokens",
    ] {
        assert!(!lost[name].is_null(), "{name} of the lost request");
        assert_eq!(
            lost[name], sent[name],
            "{name}: the same prompt was sent twice"
        );
    }
    for name in ["prompt_tokens_evaluated", "completion_tokens", "request_ms"] {
        assert_eq!(lost[name], Value::Null, "{name} of the lost request");
    }
    let prompts = received(&model);
    assert_eq!(prompts.len(), 2);
    assert_eq!(lost["prompt_bytes"], prompts[0].len());
    assert_eq!(
        accounting["totals"]["counters"]["logical_input_tokens"]["sum"],
        2 * prompts[0].len().div_ceil(4),
        "both requests were sent"
    );

    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["accounting"], summary["accounting"]);
    assert_eq!(model.hits(), 2, "nothing was sent again");
}

/// The intent carries the Ollama version before the request is sent, and accounting reads the
/// prompt count with it. The test sets the version, so the Ollama of the machine does not
/// matter. The counters are those of 13 December 2026 on Ollama 0.40.21, warm.
#[test]
fn the_ollama_version_says_how_to_read_the_prompt_count() {
    let model = fake_ollama(vec![Reply::Counted(
        FIXED,
        json!({"prompt_eval_count": 2462, "prompt_eval_cached_count": 2457, "eval_count": 50}),
    )]);
    let mut run = Run::new("ollama-version", &model.url);
    run.env
        .push(("MOLLY_OLLAMA_VERSION".to_owned(), "0.40.21".to_owned()));
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let intent = run
        .journal()
        .into_iter()
        .find(|entry| entry["phase"] == "intent" && entry["command"] == "model_request")
        .expect("intent");
    assert_eq!(intent["request"]["ollama_version"], "0.40.21");

    let accounting = evidence(&run, "accounting.json");
    let record = &accounting["attempts"][0];
    assert_eq!(record["provider_version"], "0.40.21");
    assert_eq!(record["prompt_eval_count_semantics"], "whole_prompt");
    assert_eq!(record["prompt_input_tokens"], 2462);
    assert_eq!(record["prompt_tokens_uncached"], 5);
    assert_eq!(record["prompt_tokens_evaluated"], 2462);
    assert_eq!(record["prompt_tokens_cached"], 2457);
    assert_eq!(
        summary["prompt_tokens"], 2462,
        "the summary keeps the evaluated count"
    );
}
