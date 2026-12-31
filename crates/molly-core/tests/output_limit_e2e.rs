//! What a run does with an answer that Ollama cut off at its token limit (`done_reason:
//! "length"`): it asks again with more room, keeps the cut answer and the thinking of the
//! model, and ends with a blocker of its own when no room is left.

mod support;

use serde_json::{Value, json};
use support::secrets::{assert_clean, token};
use support::{FIXED, Reply, Run, fake_ollama};

const VARIABLE: &str = "MOLLY_OLLAMA_NUM_PREDICT";

/// One `molly-core run` with `MOLLY_OLLAMA_NUM_PREDICT` as `limit`, or without the variable.
fn once(run: &Run, limit: Option<&str>) -> (i32, Value) {
    let mut command = run.command();
    match limit {
        Some(limit) => command.env(VARIABLE, limit),
        None => command.env_remove(VARIABLE),
    };
    let output = command.output().expect("molly-core runs");
    let summary = serde_json::from_slice(&output.stdout).unwrap_or_else(
        |_| json!({"stdout": String::from_utf8_lossy(&output.stdout), "stderr": String::from_utf8_lossy(&output.stderr)}),
    );
    (output.status.code().unwrap_or(-1), summary)
}

/// The reply to the first model request, as the journal keeps it.
fn reply(run: &Run) -> Value {
    run.journal()
        .into_iter()
        .find(|entry| entry["phase"] == "result" && entry["command"] == "model_request")
        .map(|entry| entry["result"].clone())
        .expect("a reply")
}

#[test]
fn a_cut_answer_is_asked_again_with_more_room_and_kept_with_its_thinking() {
    let half: &'static str = format!("half a thought {}", token()).leak();
    let model = fake_ollama(vec![
        Reply::Counted(
            "```json\n{\"edits\": [",
            json!({"thinking": half, "prompt_eval_count": 100, "eval_count": 64, "done_reason": "length"}),
        ),
        Reply::Counted(
            FIXED,
            json!({"thinking": "the whole thought", "prompt_eval_count": 100, "eval_count": 90, "done_reason": "stop"}),
        ),
    ]);
    let run = Run::new("cut-then-whole", &model.url);
    let (code, summary) = once(&run, Some("64"));
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(model.hits(), 2, "the prompt was sent again once");
    let prompts = model.prompts.lock().expect("lock").clone();
    assert_eq!(prompts[0], prompts[1], "with the same prompt");

    let reply = reply(&run);
    assert_eq!(reply["response"], FIXED);
    assert_eq!(reply["thinking"], "the whole thought");
    assert_eq!(reply["done_reason"], "stop");
    assert_eq!(reply["num_predict"], 128, "twice the configured limit");
    assert!(reply.get("output_truncated").is_none());
    let cut = reply["cut_replies"].as_array().expect("cut replies");
    assert_eq!(cut.len(), 1);
    assert_eq!(cut[0]["response"], "```json\n{\"edits\": [");
    assert_eq!(cut[0]["thinking"], half);
    assert_eq!(cut[0]["done_reason"], "length");
    assert_eq!(cut[0]["num_predict"], 64);
    assert_eq!(cut[0]["completion_tokens"], 64);

    // The record of prompts and replies holds both answers with their thinking, and no secret.
    let recorded = std::fs::read_to_string(run.state().join("prompts.jsonl")).expect("prompts");
    assert!(
        recorded.contains("half a thought [redacted:github_token]"),
        "{recorded}"
    );
    assert!(recorded.contains("the whole thought"), "{recorded}");
    assert!(
        recorded.contains("\"done_reason\":\"length\""),
        "{recorded}"
    );
    assert_clean(&recorded);
}

#[test]
fn an_answer_cut_with_no_limit_left_ends_the_run_with_its_own_blocker() {
    // The code block is complete. A cut answer is still not applied.
    let model = fake_ollama(vec![Reply::Counted(
        FIXED,
        json!({"thinking": "thinking that filled the context", "prompt_eval_count": 100, "eval_count": 900, "done_reason": "length"}),
    )]);
    let run = Run::new("cut-for-good", &model.url);
    // The model of the fixture is a reasoning model, so its request has no limit to raise.
    let (code, summary) = once(&run, None);
    assert_eq!(code, 3, "{summary}");
    assert_eq!(summary["verdict"], "NOT_RUN");
    assert_eq!(model.hits(), 1, "nothing was sent again");

    let reply = reply(&run);
    assert_eq!(reply["output_truncated"], true);
    assert_eq!(reply["num_predict"], -1);
    assert_eq!(reply["done_reason"], "length");
    assert_eq!(reply["response"], FIXED, "the answer is kept");
    assert_eq!(reply["thinking"], "thinking that filled the context");
    let verdict: Value = serde_json::from_slice(
        &std::fs::read(
            run.root
                .join("evidence")
                .join(run.run_id)
                .join("verdict.json"),
        )
        .expect("verdict.json"),
    )
    .expect("json");
    assert_eq!(verdict["outcome"], "NOT_RUN");
    assert_eq!(verdict["blockers"], json!(["model_output_truncated"]));
}
