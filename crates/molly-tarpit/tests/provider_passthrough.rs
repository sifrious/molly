//! Tarpit through a real `molly-provider` adapter (Ollama over a fake HTTP transport): the
//! system prompt reaches the request body unchanged, and the reply text the review decodes is
//! the model's answer alone (requests/r4-to-r1.md). Nothing here opens a socket.

use std::sync::Arc;
use std::time::Duration;

use molly_provider::ollama::Ollama;
use molly_provider::testing::FakeHttp;
use molly_tarpit::provider::Tier;
use molly_tarpit::{Framing, NoCache, Reviewer, prompt};
use serde_json::{Value, json};

fn clean_reply() -> String {
    let mut checks = serde_json::Map::new();
    for code in ["A", "B", "C", "D", "E", "F", "G"] {
        checks.insert(
            code.into(),
            json!({"status": "clean", "evidence": "Read every line."}),
        );
    }
    json!({"checks": checks, "findings": []}).to_string()
}

#[test]
fn the_system_prompt_reaches_ollama_unchanged_and_the_answer_is_decoded() {
    let http = Arc::new(FakeHttp::default());
    // availability: the installed models; then the review itself.
    http.push(Ok(FakeHttp::json(
        200,
        &json!({"models": [{"name": "qwen3-coder:30b"}]}),
    )));
    http.push(Ok(FakeHttp::json(
        200,
        &json!({"model": "qwen3-coder:30b", "response": clean_reply(), "done": true,
            "prompt_eval_count": 900, "eval_count": 40}),
    )));
    let ollama = Ollama::new("http://127.0.0.1:11434", http.clone()).unwrap();
    let reviewer = Reviewer {
        provider: &ollama,
        tier: Tier::Local,
        model: "qwen3-coder:30b".into(),
        framing: Framing::Chat,
        max_output_tokens: 4096,
        max_prompt_tokens: None,
        timeout: Duration::from_secs(60),
        cache: &NoCache,
    };
    let file = |text: &str| vec![("app/Weight.php".to_owned(), Some(text.as_bytes().to_vec()))];
    let review = reviewer
        .review(
            "Add a count.",
            &file("<?php\n\nclass Weight {}\n"),
            &file("<?php\n\nclass Weight { public int $count = 0; }\n"),
            None,
        )
        .expect("the review decodes the answer");
    assert!(review.findings.is_empty());

    let sent = http.requests();
    let body: &Value = sent
        .iter()
        .rev()
        .find_map(|r| r.body.as_ref())
        .expect("a generate request with a body");
    assert_eq!(body["system"], json!(prompt::chat_system()));
    assert!(
        body["prompt"]
            .as_str()
            .unwrap()
            .starts_with("{\"task\":\"Add a count.\"")
    );
}
