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

/// A reply in which Ollama reported none of its counters.
fn unreported(response: &str) -> Value {
    json!({
        "response": response,
        "prompt_tokens": null,
        "completion_tokens": null,
        "total_duration_ns": null,
        "prompt_tokens_evaluated": null,
        "prompt_tokens_cached": null,
        "load_duration_ns": null,
        "prompt_eval_duration_ns": null,
        "eval_duration_ns": null,
        "done_reason": null,
    })
}

#[test]
fn an_answer_is_kept_with_its_tokens_and_its_time() {
    let (url, sent) = testing::model(
        200,
        json!({"response": "hi", "prompt_eval_count": 7, "eval_count": 3, "total_duration": 9, "context": [1]}),
    );
    let reply = ask(&url, &testing::workflow("", ""), "the prompt", None);
    assert_eq!(
        fields(&reply),
        [
            "response",
            "prompt_tokens",
            "completion_tokens",
            "total_duration_ns",
            "request_ms",
            "prompt_tokens_evaluated",
            "prompt_tokens_cached",
            "load_duration_ns",
            "prompt_eval_duration_ns",
            "eval_duration_ns",
            "done_reason",
        ],
        "the fields of schema 1 keep their place"
    );
    let mut expected = unreported("hi");
    for (name, value) in [
        ("prompt_tokens", 7),
        ("prompt_tokens_evaluated", 7),
        ("completion_tokens", 3),
        ("total_duration_ns", 9),
    ] {
        expected[name] = json!(value);
    }
    assert_eq!(untimed(reply), expected);
    let sent = sent.recv().expect("request");
    assert_eq!(sent["model"], MODEL);
    assert_eq!(sent["prompt"], "the prompt");
    assert_eq!(sent["keep_alive"], -1);
    assert_eq!(
        sent["options"],
        json!({"temperature": 0, "num_predict": molly_provider::ollama::configured_num_predict().expect("a cap")})
    );
}

#[test]
fn an_answer_without_counts_keeps_them_as_null() {
    let (url, _sent) = testing::model(200, json!({"response": "hi"}));
    let reply = ask(&url, &testing::workflow("", ""), "p", None);
    assert_eq!(untimed(reply), unreported("hi"));
}

/// Whether `prompt_eval_count` includes a prefix that Ollama cached depends on its version, so
/// the two counts are kept as Ollama gave them, and neither is added to the other. Accounting
/// says how to read them (`prompt_eval_count_semantics`).
#[test]
fn evaluated_and_cached_prompt_tokens_are_kept_apart() {
    let (url, _sent) = testing::model(
        200,
        json!({
            "response": "hi",
            "prompt_eval_count": 12,
            "prompt_eval_cached_count": 88,
            "eval_count": 4,
            "total_duration": 900,
            "load_duration": 100,
            "prompt_eval_duration": 300,
            "eval_duration": 500,
            "done_reason": "stop",
        }),
    );
    let reply = untimed(ask(&url, &testing::workflow("", ""), "p", None));
    assert_eq!(reply["prompt_tokens_evaluated"], 12);
    assert_eq!(
        reply["prompt_tokens"], 12,
        "the schema 1 name of the same count"
    );
    assert_eq!(reply["prompt_tokens_cached"], 88);
    assert_eq!(reply["completion_tokens"], 4);
    assert_eq!(reply["load_duration_ns"], 100);
    assert_eq!(reply["prompt_eval_duration_ns"], 300);
    assert_eq!(reply["eval_duration_ns"], 500);
    assert_eq!(reply["done_reason"], "stop");
}

/// A count that is not a whole number is not a count.
#[test]
fn a_counter_that_is_not_a_whole_number_is_unknown() {
    for odd in [json!("7"), json!(-1), json!(1.5), json!(null), json!([7])] {
        let (url, _sent) = testing::model(
            200,
            json!({"response": "hi", "prompt_eval_count": odd, "eval_count": odd, "prompt_eval_cached_count": odd}),
        );
        let reply = untimed(ask(&url, &testing::workflow("", ""), "p", None));
        assert_eq!(reply, unreported("hi"), "{odd}");
    }
}

/// The response stops at the token limit. Ollama still says what it evaluated and generated.
#[test]
fn a_truncated_answer_keeps_its_counts_and_says_why_it_stopped() {
    let (url, _sent) = testing::model(
        200,
        json!({"response": "fn trunc", "prompt_eval_count": 40, "eval_count": 2, "done_reason": "length"}),
    );
    let reply = untimed(ask(&url, &testing::workflow("", ""), "p", None));
    assert_eq!(reply["done_reason"], "length");
    assert_eq!(reply["prompt_tokens_evaluated"], 40);
    assert_eq!(reply["completion_tokens"], 2);
}

/// A reply cut off in the middle of its JSON is an error, and its counts are not made up.
#[test]
fn a_reply_cut_off_in_its_json_is_an_error_without_counts() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    std::thread::spawn(move || {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        let (mut stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut length = 0;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; length];
        let _ = reader.read_exact(&mut body);
        let cut = r#"{"response":"fn x","prompt_eval_count":7,"eval_co"#;
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            cut.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(cut.as_bytes());
    });
    let reply = ask(&url, &testing::workflow("", ""), "p", None);
    assert_eq!(fields(&reply), ["error", "request_ms"]);
}

#[test]
fn a_prompt_is_measured_from_its_exact_bytes() {
    // Two bytes for é and four for the crab: 9 characters, 13 bytes.
    let prompt = "café 🦀 ok";
    let measured = request(prompt);
    assert_eq!(
        fields(&measured),
        [
            "provider",
            "prompt_bytes",
            "prompt_chars",
            "prompt_sha256",
            "logical_input_tokens",
            "logical_input_tokens_kind",
            "tokenizer",
            "billed_cost_usd",
            "billed_cost_status",
        ]
    );
    assert_eq!(measured["provider"], "ollama");
    assert_eq!(measured["prompt_bytes"], 13);
    assert_eq!(measured["prompt_chars"], 9);
    assert_eq!(
        measured["prompt_sha256"],
        molly_verify::sha256_hex(prompt.as_bytes())
    );
    assert_eq!(
        measured["logical_input_tokens"], 4,
        "13 bytes, four to a token, rounded up"
    );
    assert_eq!(measured["logical_input_tokens_kind"], "estimate");
    assert_eq!(measured["tokenizer"], TOKENIZER);
    assert_eq!(measured["billed_cost_usd"], 0.0);
    assert_eq!(measured["billed_cost_status"], "local_zero");

    let empty = request("");
    assert_eq!(
        [
            &empty["prompt_bytes"],
            &empty["prompt_chars"],
            &empty["logical_input_tokens"]
        ],
        [0, 0, 0]
    );
    assert_eq!(
        request(prompt),
        measured,
        "the same prompt, the same measurements"
    );
}

#[test]
fn an_error_is_redacted_before_anything_can_store_it() {
    let secret = format!("sk-{}", "a1".repeat(15));
    let named = testing::workflow(MODEL, &format!("modèle-{secret}"));
    let (url, _sent) = testing::model(404, json!({"error": "no such model"}));
    let reply = ask(&url, &named, "p", None);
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
        ask(&missing(), &named, "p", None),
        ask(&broken, &testing::workflow("", ""), "p", None),
    ] {
        let error = entry["error"].as_str().expect("error");
        assert!(!error.contains(&secret), "{error}");
        assert!(error.contains("[redacted:PROBE_PASSWORD]"), "{error}");
    }
}

#[test]
fn a_warm_up_asks_for_one_token_and_says_what_it_cost() {
    let (url, sent) = testing::model(200, json!({"response": "x", "eval_count": 1}));
    let entry = warm(&url, &testing::workflow("", ""));
    assert_eq!(
        fields(&entry),
        [
            "phase",
            "request_ms",
            "request",
            "prompt_tokens_evaluated",
            "prompt_tokens_cached",
            "completion_tokens",
            "total_duration_ns",
            "load_duration_ns",
            "prompt_eval_duration_ns",
            "eval_duration_ns",
            "done_reason",
        ]
    );
    assert_eq!(entry["request"], local_request(&url, ""));
    let mut measured = entry["request"].clone();
    let version = measured
        .as_object_mut()
        .expect("object")
        .shift_remove("ollama_version");
    assert_eq!(measured, request(""), "the empty prompt, and its version");
    assert_eq!(version, Some(json!(ollama_version(&url))));
    assert_eq!(entry["completion_tokens"], 1);
    assert_eq!(entry["prompt_tokens_evaluated"], Value::Null);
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
    assert_eq!(fields(&entry), ["phase", "request_ms", "error", "request"]);
    assert!(ask(url, &workflow, "p", None)["error"].is_string());
}

#[test]
fn nothing_is_sent_to_another_machine() {
    let reply = ask(
        "http://10.0.0.5:11434",
        &testing::workflow("", ""),
        "p",
        None,
    );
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
    let plain = generate_body("m", "p", None, false, None, None);
    assert!(plain.get("keep_alive").is_none());
    assert_eq!(plain["options"], json!({"temperature": 0}));

    let pinned = generate_body("m", "p", Some(-1), false, None, None);
    assert_eq!(pinned["keep_alive"], json!(-1));
}

#[test]
fn an_ordinary_request_sends_the_output_cap_and_stricter_limits_keep_their_own() {
    let capped = generate_body("m", "p", None, false, None, Some(4096));
    assert_eq!(
        capped["options"],
        json!({"temperature": 0, "num_predict": 4096})
    );
    assert!(capped.get("format").is_none(), "no JSON schema is forced");
    assert!(capped.get("think").is_none());

    let warm = generate_body("m", "", None, true, None, Some(4096));
    assert_eq!(warm["options"]["num_predict"], json!(1));

    let bounded = generate_body("m", "p", None, false, Some(512), Some(4096));
    assert_eq!(bounded["options"]["num_predict"], json!(512));
    let larger = generate_body("m", "p", None, false, Some(1024), Some(256));
    assert_eq!(
        larger["options"]["num_predict"],
        json!(1024),
        "the pinned mode validated its own limit"
    );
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
    let warm = generate_body("m", "", Some(-1), true, None, None);
    assert_eq!(warm["prompt"], json!(""));
    assert_eq!(warm["options"]["num_predict"], json!(1));
    assert_eq!(warm["keep_alive"], json!(-1));
}

/// With an empty prompt, Ollama only loads the model and reports no tokens.
#[test]
fn a_warm_up_that_only_loads_the_model_has_unknown_tokens() {
    let (url, _sent) = testing::model(
        200,
        json!({"response": "", "done": true, "done_reason": "load", "load_duration": 2_000}),
    );
    let entry = warm(&url, &testing::workflow("", ""));
    assert_eq!(entry["load_duration_ns"], 2_000);
    assert_eq!(entry["done_reason"], "load");
    for name in [
        "prompt_tokens_evaluated",
        "prompt_tokens_cached",
        "completion_tokens",
    ] {
        assert_eq!(entry[name], Value::Null, "{name}");
    }
}

/// `ollama --version` names the server's version first, and warns about the command's own when
/// it differs or when no server answers.
#[test]
fn the_version_is_the_one_the_server_reports() {
    assert_eq!(
        server_version("ollama version is 0.40.22\n"),
        Some("0.40.22".to_owned())
    );
    assert_eq!(
        server_version("ollama version is 0.40.21\nWarning: client version is 0.40.22\n"),
        Some("0.40.21".to_owned()),
        "the server evaluated the prompt, not the command"
    );
    for none in [
        "Warning: could not connect to a running Ollama instance\nWarning: client version is 0.40.22\n",
        "ollama version is \n",
        "ollama version is 0.40.22; rm -rf /\n",
        "",
    ] {
        assert_eq!(server_version(none), None, "{none}");
    }
}

#[test]
fn a_version_is_short_and_plain() {
    assert_eq!(version_text(" 0.40.22\n"), Some("0.40.22".to_owned()));
    assert_eq!(version_text("0.5.0-rc1"), Some("0.5.0-rc1".to_owned()));
    for odd in ["", " ", "0.40 22", "a/b", &"9".repeat(65)] {
        assert_eq!(version_text(odd), None, "{odd}");
    }
}

/// The command asks the server in `OLLAMA_HOST`, so it is run only when that is the run's model.
#[test]
fn ollama_is_asked_for_its_version_only_about_the_server_of_the_run() {
    for (url, host) in [
        ("http://127.0.0.1:11434", None),
        ("http://localhost:11434", Some("")),
        ("http://127.0.0.1:11434/", Some("127.0.0.1:11434")),
        ("http://127.0.0.1:11500", Some("http://localhost:11500")),
        ("http://[::1]:11434", Some("[::1]:11434")),
    ] {
        assert!(cli_asks(url, host), "{url} {host:?}");
    }
    for (url, host) in [
        ("http://127.0.0.1:43117", None),
        ("http://127.0.0.1:11434", Some("127.0.0.1:11500")),
        ("http://127.0.0.1:11434", Some("0.0.0.0:11434")),
        ("http://127.0.0.1:11434", Some("10.0.0.5:11434")),
        ("http://127.0.0.1:11434", Some("127.0.0.1")),
        ("http://10.0.0.5:11434", Some("10.0.0.5:11434")),
        ("https://127.0.0.1:11434", None),
        ("http://127.0.0.1", Some("127.0.0.1:80")),
    ] {
        assert!(!cli_asks(url, host), "{url} {host:?}");
    }
}

/// A fake model listens on a port of its own, so it is never asked for a version and the
/// version is unknown, whatever Ollama the machine has.
#[test]
fn a_fake_model_has_no_version_and_gets_one_connection() {
    if std::env::var_os(OLLAMA_VERSION_VARIABLE).is_some() {
        return;
    }
    let (url, sent) = testing::model(200, json!({"response": "x", "eval_count": 1}));
    let entry = warm(&url, &testing::workflow("", ""));
    assert_eq!(entry["request"]["ollama_version"], Value::Null);
    assert_eq!(entry["completion_tokens"], 1, "the warm-up got its answer");
    assert_eq!(sent.recv().expect("request")["prompt"], "");
}

/// The environment of this process cannot be changed safely, so the test starts itself again
/// with each value of the variable.
#[test]
fn a_test_can_set_the_ollama_version() {
    const THIS: &str = "model::tests::a_test_can_set_the_ollama_version";
    let Ok(set) = std::env::var(OLLAMA_VERSION_VARIABLE) else {
        for value in ["0.40.21", "none", "not a version"] {
            let output = std::process::Command::new(std::env::current_exe().expect("this program"))
                .args(["--exact", THIS])
                .env(OLLAMA_VERSION_VARIABLE, value)
                .output()
                .expect("starts");
            let printed = String::from_utf8_lossy(&output.stdout);
            assert!(printed.contains("1 passed"), "{value}: {printed}");
        }
        return;
    };
    let expected = match set.as_str() {
        "0.40.21" => Some("0.40.21".to_owned()),
        "none" | "not a version" => None,
        _ => version_text(&set),
    };
    // Any port: the variable decides before `ollama` would be asked.
    let url = "http://127.0.0.1:1";
    assert_eq!(ollama_version(url), expected);
    let request = local_request(url, "p");
    assert_eq!(request["ollama_version"], json!(expected));
    assert_eq!(request["prompt_bytes"], 1, "the measurements are kept");
}

#[test]
fn bounded_transport_requests_the_cap_and_no_thinking_without_changing_legacy() {
    let (url, sent) = testing::model(200, json!({"response": "{}"}));
    let workflow = testing::workflow("", "");
    let reply = ask(&url, &workflow, "p", Some(512));
    assert_eq!(reply["response"], "{}");
    let bounded = sent.recv().expect("bounded request");
    let (url, sent) = testing::model(200, json!({"response": "{}"}));
    let reply = ask(&url, &workflow, "p", None);
    assert_eq!(reply["response"], "{}");
    let legacy = sent.recv().expect("legacy request");
    assert_eq!(
        legacy,
        json!({"model":workflow.model(), "prompt":"p", "stream":false, "keep_alive":-1, "options":{"temperature":0, "num_predict": molly_provider::ollama::configured_num_predict().expect("a cap")}})
    );
    assert_eq!(
        bounded,
        json!({"model":workflow.model(), "prompt":"p", "stream":false, "keep_alive":-1, "think":false, "format":bounded_generation_request(512)["format"], "options":{"temperature":0, "num_predict":512}})
    );
    let (url, sent) = testing::model(200, json!({"response": "{}"}));
    let _ = ask(&url, &workflow, "p", Some(1024));
    let overridden = sent.recv().expect("bounded override");
    assert_eq!(overridden["options"]["num_predict"], 1024);
    let format = &overridden["format"];
    assert_eq!(
        format["properties"]["schema_version"]["enum"],
        json!(["molly.tier_zero.v1"])
    );
    assert_eq!(format["properties"]["edits"]["minItems"], 1);
    assert_eq!(format["properties"]["edits"]["maxItems"], 1);
    let edit = &format["properties"]["edits"]["items"];
    assert_eq!(edit["required"], json!(["path", "find", "replace"]));
    assert_eq!(edit["additionalProperties"], false);
}
