//! The request to the local model: what is sent, and what the journal gets to keep of the
//! answer or the error.

use serde_json::{Value, json};

use super::*;
use crate::testing;

const MODEL: &str = "nemotron-3.5-super:120b-a12b-nvfp4";

/// The fields of an object in the order they are written in.
fn fields(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect()
}

/// The value without how long the request took, which must be there.
fn untimed(mut value: Value) -> Value {
    let time = value.as_object_mut().expect("object").remove("request_ms");
    assert!(time.is_some_and(|time| time.is_u64()), "request_ms");
    value
}

#[test]
fn an_answer_is_kept_with_its_tokens_and_its_time() {
    let (url, sent) = testing::model(
        200,
        json!({"response": "hi", "prompt_eval_count": 7, "eval_count": 3, "total_duration": 9, "context": [1]}),
    );
    let reply = ask(&url, &testing::workflow("", ""), "the prompt");
    assert_eq!(
        fields(&reply),
        [
            "response",
            "prompt_tokens",
            "completion_tokens",
            "total_duration_ns",
            "request_ms"
        ]
    );
    assert_eq!(
        untimed(reply),
        json!({"response": "hi", "prompt_tokens": 7, "completion_tokens": 3, "total_duration_ns": 9})
    );
    let sent = sent.recv().expect("request");
    assert_eq!(sent["model"], MODEL);
    assert_eq!(sent["prompt"], "the prompt");
    assert_eq!(sent["keep_alive"], -1);
    assert_eq!(sent["options"], json!({"temperature": 0}));
}

#[test]
fn an_answer_without_counts_keeps_them_as_null() {
    let (url, _sent) = testing::model(200, json!({"response": "hi"}));
    let reply = ask(&url, &testing::workflow("", ""), "p");
    assert_eq!(
        untimed(reply),
        json!({"response": "hi", "prompt_tokens": null, "completion_tokens": null, "total_duration_ns": null})
    );
}

#[test]
fn an_error_is_redacted_before_anything_can_store_it() {
    let secret = format!("sk-{}", "a1".repeat(15));
    let named = testing::workflow(MODEL, &format!("modèle-{secret}"));
    let (url, _sent) = testing::model(404, json!({"error": "no such model"}));
    let reply = ask(&url, &named, "p");
    assert_eq!(fields(&reply), ["error", "request_ms"]);
    let error = reply["error"].as_str().expect("error");
    assert!(!error.contains(&secret), "{error}");
    assert!(error.contains("is not installed in Ollama"), "{error}");
    assert!(error.is_ascii(), "{error}");

    let (url, _sent) = testing::model(404, json!({}));
    let entry = warm(&url, &named);
    let error = entry["error"].as_str().expect("error");
    assert!(!error.contains(&secret) && error.is_ascii(), "{error}");
}

/// The environment of this process cannot be changed safely, so the test starts itself
/// again with the variable that it needs.
#[test]
fn an_error_has_no_value_of_a_variable_with_a_secret_name() {
    const THIS: &str = "model::tests::an_error_has_no_value_of_a_variable_with_a_secret_name";
    let Ok(secret) = std::env::var("PROBE_PASSWORD") else {
        let output = std::process::Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", THIS])
            .env("PROBE_PASSWORD", "value-".repeat(3))
            .output()
            .expect("starts");
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(printed.contains("1 passed"), "{printed}");
        return;
    };
    let named = testing::workflow(MODEL, &secret);
    let missing = || testing::model(404, json!({})).0;
    let broken = format!("{}/?key={secret}", testing::model(500, json!({})).0);
    for entry in [
        warm(&missing(), &named),
        ask(&missing(), &named, "p"),
        ask(&broken, &testing::workflow("", ""), "p"),
    ] {
        let error = entry["error"].as_str().expect("error");
        assert!(!error.contains(&secret), "{error}");
        assert!(error.contains("[redacted:PROBE_PASSWORD]"), "{error}");
    }
}

#[test]
fn a_warm_up_asks_for_one_token_and_says_only_how_long_it_took() {
    let (url, sent) = testing::model(200, json!({"response": "x", "eval_count": 1}));
    let entry = warm(&url, &testing::workflow("", ""));
    assert_eq!(fields(&entry), ["phase", "request_ms"]);
    assert_eq!(untimed(entry), json!({"phase": "warmup"}));
    let sent = sent.recv().expect("request");
    assert_eq!(sent["model"], MODEL);
    assert_eq!(sent["prompt"], "");
    assert_eq!(sent["options"]["num_predict"], 1);
    assert_eq!(sent["keep_alive"], -1);
}

#[test]
fn a_model_that_is_not_there_is_an_error_and_not_a_panic() {
    let url = "http://127.0.0.1:1";
    let workflow = testing::workflow("", "");
    let entry = warm(url, &workflow);
    assert_eq!(fields(&entry), ["phase", "request_ms", "error"]);
    assert!(ask(url, &workflow, "p")["error"].is_string());
}

#[test]
fn nothing_is_sent_to_another_machine() {
    let reply = ask("http://10.0.0.5:11434", &testing::workflow("", ""), "p");
    let error = reply["error"].as_str().expect("error");
    assert!(error.contains("local_only"), "{error}");
}

#[test]
fn only_loopback_http_model_endpoints_are_accepted() {
    for good in [
        "http://127.0.0.1:11434",
        "http://localhost:11434",
        "http://[::1]:11434",
        "http://127.0.0.2:11434/",
    ] {
        assert!(check_local_model_url(good).is_ok(), "{good}");
    }
    for bad in [
        "http://gage-nonlocal.invalid:11434",
        "https://127.0.0.1:11434",
        "http://10.0.0.5:11434",
        "http://127.0.0.1.example.com:11434",
        "http://user@evil.example:11434",
        "http://127.0.0.1@evil.example:11434",
        "http://localhost:1@10.0.0.45:11434",
        "http://localhost.:11434",
        "http://localhost.evil.com:11434",
        "http://127.0.0.1%2eevil.com:11434",
        "ftp://127.0.0.1",
        "",
    ] {
        assert!(check_local_model_url(bad).is_err(), "{bad}");
    }
}

/// The URL can hold a password or a token, and the message ends on a terminal, in a log or
/// in the journal.
#[test]
fn a_refused_endpoint_is_not_repeated() {
    for url in [
        "http://somebody:swordfish@models.example:11434",
        "http://somebody:swordfish@[models.example",
        "http://models.example:11434/?token=swordfish",
    ] {
        let error = check_local_model_url(url).expect_err(url).to_string();
        assert!(
            error.contains("local_only") && error.contains("--ollama"),
            "{error}"
        );
        for part in ["somebody", "swordfish", "models.example"] {
            assert!(!error.contains(part), "{error}");
        }
    }
}

#[test]
fn keep_alive_is_sent_only_when_the_workflow_sets_it() {
    let plain = generate_body("m", "p", None, false);
    assert!(plain.get("keep_alive").is_none());
    assert_eq!(plain["options"], json!({"temperature": 0}));

    let pinned = generate_body("m", "p", Some(-1), false);
    assert_eq!(pinned["keep_alive"], json!(-1));
}

#[test]
fn a_404_names_the_missing_model_and_the_pull_command() {
    let response = ureq::Response::new(404, "Not Found", "").expect("response");
    let message = request_error("nemotron-x:1b", ureq::Error::Status(404, response));
    assert!(
        message.contains("`nemotron-x:1b` is not installed"),
        "{message}"
    );
    assert!(message.contains("ollama pull nemotron-x:1b"), "{message}");

    let other = ureq::Response::new(500, "Server Error", "").expect("response");
    assert!(request_error("m", ureq::Error::Status(500, other)).contains("500"));
}

#[test]
fn a_warmup_request_asks_for_one_token_and_keeps_the_model_loaded() {
    let warm = generate_body("m", "", Some(-1), true);
    assert_eq!(warm["prompt"], json!(""));
    assert_eq!(warm["options"]["num_predict"], json!(1));
    assert_eq!(warm["keep_alive"], json!(-1));
}
