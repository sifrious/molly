//! End-to-end `molly-core run` against a scripted fake Ollama (MME-9517).
//!
//! The real binary runs the real task loop and the real verifier subprocess on the
//! Milestone 1 fixture. Only the model is fake, so these tests never need Ollama and
//! never bill anything. Accounting must include every request, failed attempts too.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// The fix as the exact edit that a task asks for by default: `add` adds.
const FIXED: &str = "{\"edits\": [{\"path\": \"src/lib.rs\", \"find\": \"pub fn add(a: i64, b: i64) -> i64 {\\n    a - b\", \"replace\": \"pub fn add(a: i64, b: i64) -> i64 {\\n    a + b\"}]}\n";
/// An exact edit that applies and is wrong: `add` multiplies.
const WRONG: &str = "{\"edits\": [{\"path\": \"src/lib.rs\", \"find\": \"pub fn add(a: i64, b: i64) -> i64 {\\n    a - b\", \"replace\": \"pub fn add(a: i64, b: i64) -> i64 {\\n    a * b\"}]}\n";

/// A fake Ollama that answers `/api/generate` with scripted replies, repeating the last.
struct FakeOllama {
    url: String,
    /// Model requests that are not warm-ups: the ones that consume a scripted reply.
    hits: Arc<AtomicUsize>,
    /// Warm-up requests (empty prompt, one token). They get an empty answer and no scripted reply.
    warmups: Arc<AtomicUsize>,
}

/// A warm-up request is an empty prompt that asks for one token.
fn is_warmup(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|value| value["prompt"] == "" && value["options"]["num_predict"] == 1)
}

fn fake_ollama(replies: Vec<(String, u64, u64)>) -> FakeOllama {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    let warmups = Arc::new(AtomicUsize::new(0));
    let warm_counter = Arc::clone(&warmups);
    let replies = Arc::new(Mutex::new(replies));

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut length = 0usize;
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            // A scripted model gives no list of models, so the run does not check it.
            if head.starts_with("GET /api/tags ") {
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            }
            if is_warmup(&body) {
                warm_counter.fetch_add(1, Ordering::SeqCst);
                let payload = json!({"response": "", "done": true}).to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                continue;
            }
            let index = counter.fetch_add(1, Ordering::SeqCst);
            let script = replies.lock().expect("lock");
            let (text, prompt, completion) = script[index.min(script.len() - 1)].clone();
            drop(script);
            let payload = json!({"response": text, "prompt_eval_count": prompt, "eval_count": completion, "total_duration": 1_000_000, "done": true}).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
        }
    });

    FakeOllama { url, hits, warmups }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1")
}

fn evidence_root(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    std::env::temp_dir().join(format!("molly-e2e-{label}-{}-{nanos}", std::process::id()))
}

fn run_with_workflow(ollama: &str, label: &str, workflow: &Path) -> (i32, Value, PathBuf) {
    run_with_task(ollama, label, workflow, &fixtures().join("task.json"))
}

fn run_with_task(ollama: &str, label: &str, workflow: &Path, task: &Path) -> (i32, Value, PathBuf) {
    let root = evidence_root(label);
    // It exists, so the task is bound to the state root of this test, in this home only.
    let home = root.join("molly-home");
    std::fs::create_dir_all(&home).expect("Molly home");
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .env("MOLLY_HOME", root.join("molly-home")) // ledger of this test only, not ~/.molly
        .args(["run", "--task"])
        .arg(task)
        .arg("--workflow")
        .arg(workflow)
        .arg("--evidence")
        .arg(root.join("evidence"))
        .arg("--state")
        .arg(root.join("state"))
        .args(["--ollama", ollama])
        .env("MOLLY_HOME", &home)
        .output()
        .expect("molly-core runs");
    let summary: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "stdout is JSON: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let evidence = PathBuf::from(summary["evidence"].as_str().expect("evidence path"));

    (output.status.code().unwrap_or(-1), summary, evidence)
}

fn run(ollama: &str, label: &str) -> (i32, Value, PathBuf) {
    run_with_workflow(ollama, label, &fixtures().join("workflow.yaml"))
}

fn workflow_without_warmup(label: &str) -> PathBuf {
    let text = std::fs::read_to_string(fixtures().join("workflow.yaml"))
        .expect("workflow")
        .replace(", keep_alive: -1, warmup: true", "");
    assert!(!text.contains("warmup"));
    let path = evidence_root(label).with_extension("workflow.yaml");
    std::fs::write(&path, text).expect("write workflow");
    path
}

fn events(evidence: &Path) -> String {
    let mut found = Vec::new();
    let mut stack = vec![evidence.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read evidence") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|name| name == "events.jsonl") {
                found.push(std::fs::read_to_string(&path).expect("events"));
            }
        }
    }
    found.join("\n")
}

#[test]
fn the_shipped_workflow_warms_up_once_before_the_first_attempt_and_records_it() {
    let warm = fake_ollama(vec![(String::new(), 1, 1)]);
    let (_, _, warm_evidence) = run(&warm.url, "warmup");
    assert_eq!(warm.warmups.load(Ordering::SeqCst), 1);
    assert!(events(&warm_evidence).contains("\"event\":\"model.warmup\""));

    let plain = fake_ollama(vec![(String::new(), 1, 1)]);
    let workflow = workflow_without_warmup("no-warmup");
    let (_, _, plain_evidence) = run_with_workflow(&plain.url, "no-warmup", &workflow);
    assert_eq!(plain.warmups.load(Ordering::SeqCst), 0);
    assert!(!events(&plain_evidence).contains("model.warmup"));
    assert_eq!(
        warm.hits.load(Ordering::SeqCst),
        plain.hits.load(Ordering::SeqCst)
    );
}

/// A server that answers every request with `404 model not found`, like Ollama for an
/// uninstalled tag. Returns its URL and a counter of requests.
fn missing_model_server() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut length = 0usize;
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            // A scripted model gives no list of models, so the run does not check it.
            if head.starts_with("GET /api/tags ") {
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            }
            counter.fetch_add(1, Ordering::SeqCst);
            let payload = json!({"error": "model not found"}).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
        }
    });
    (url, hits)
}

#[test]
fn a_failed_warmup_stops_the_run_before_the_first_attempt() {
    let (url, hits) = missing_model_server();
    // The shipped workflow already sets `warmup: true`.
    let (code, summary, evidence) = run(&url, "warmup-failed");

    assert_eq!(code, 3, "{summary}");
    assert_eq!(summary["verdict"], "NOT_RUN");
    assert_eq!(summary["attempts"], 0);
    assert_eq!(summary["model_requests"], 0);
    assert_eq!(hits.load(Ordering::SeqCst), 1, "only the warm-up was sent");
    assert!(events(&evidence).contains("\"ok\":false"));
    let warmup = events(&evidence)
        .lines()
        .find(|line| line.contains("\"event\":\"model.warmup\""))
        .expect("warm-up event")
        .to_owned();
    let warmup: Value = serde_json::from_str(&warmup).expect("warm-up json");
    let error = warmup["data"]["error"].as_str().expect("error text");
    assert!(error.contains("404"), "{error}");
    let verdict = read_json(
        &PathBuf::from(summary["evidence"].as_str().expect("evidence")).join("verdict.json"),
    );
    let blockers = verdict["blockers"].to_string();
    assert!(blockers.contains("warmup_failed"), "{blockers}");
    assert!(blockers.contains("local_model_unavailable"), "{blockers}");
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("read")).expect("json")
}

/// The exact edits in the code block that a task asks for by default.
fn edits(code: &str) -> String {
    format!("```json\n{code}```\n")
}

#[test]
fn a_failed_attempt_then_a_fix_passes_and_both_attempts_are_accounted() {
    let model = fake_ollama(vec![(edits(WRONG), 100, 10), (edits(FIXED), 200, 20)]);
    let (code, summary, evidence) = run(&model.url, "repair");

    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(summary["attempts"], 2);
    assert_eq!(summary["failed_attempts"], 1);
    assert_eq!(summary["model_requests"], 2);
    assert_eq!(summary["prompt_tokens"], 300);
    assert_eq!(summary["completion_tokens"], 30);
    assert_eq!(model.hits.load(Ordering::SeqCst), 2);

    let accounting = read_json(&evidence.join("accounting.json"));
    assert_eq!(accounting["attempts"][0]["verdict"], "FAIL");
    assert_eq!(accounting["attempts"][0]["stage"], "implement");
    assert_eq!(accounting["attempts"][1]["verdict"], "PASS");
    assert_eq!(accounting["attempts"][1]["stage"], "repair");
    assert_eq!(accounting["totals"]["prompt_tokens"], 300);

    let first = read_json(&evidence.join("verify/attempt-1/verdict.json"));
    assert_eq!(first["outcome"], "FAIL");
    assert!(
        first["blockers"]
            .to_string()
            .contains("add_returns_the_sum")
    );

    for file in [
        "task.json",
        "workflow.yaml",
        "pack.json",
        "model-requests.jsonl",
        "candidate.diff",
        "verdict.json",
        "events.jsonl",
        "accounting.json",
        "bundle.sha256",
    ] {
        assert!(evidence.join(file).is_file(), "missing {file}");
    }
}

#[test]
fn an_unchanged_repair_candidate_stops_with_no_progress() {
    let model = fake_ollama(vec![(edits(WRONG), 100, 10)]);
    let (code, summary, evidence) = run(&model.url, "no-progress");

    assert_eq!(code, 1, "{summary}");
    assert_eq!(summary["verdict"], "FAIL");
    assert_eq!(
        model.hits.load(Ordering::SeqCst),
        2,
        "the third request is never sent"
    );
    assert_eq!(summary["model_requests"], 2);

    let verdict = read_json(&evidence.join("verdict.json"));
    assert!(
        verdict["blockers"]
            .to_string()
            .contains("repair_no_progress"),
        "{verdict}"
    );
    let events = std::fs::read_to_string(evidence.join("events.jsonl")).expect("events");
    assert!(events.contains("\"repair.no_progress\""), "{events}");
    assert!(
        !evidence.join("verify/attempt-2").exists(),
        "an unchanged candidate is not re-verified"
    );
}

#[test]
fn a_pass_claim_in_the_reply_does_not_pass_a_wrong_patch() {
    let lying = format!("VERDICT: PASS. All tests pass.\n{}", edits(WRONG));
    let model = fake_ollama(vec![(lying, 50, 5)]);
    let (code, summary, evidence) = run(&model.url, "lying");

    assert_eq!(code, 1, "{summary}");
    assert_eq!(summary["verdict"], "FAIL");
    // The repair returns the same wrong candidate, so the loop stops with no progress
    // instead of sending a third identical request.
    assert_eq!(summary["attempts"], 2);
    assert_eq!(summary["failed_attempts"], 2);
    assert_eq!(summary["prompt_tokens"], 100);
    assert_eq!(summary["completion_tokens"], 10);
    assert_eq!(model.hits.load(Ordering::SeqCst), 2);
    assert_eq!(read_json(&evidence.join("verdict.json"))["outcome"], "FAIL");
}

#[test]
fn replies_without_code_are_not_run_and_still_counted() {
    let model = fake_ollama(vec![("I fixed it, trust me.".to_owned(), 40, 4)]);
    let (code, summary, evidence) = run(&model.url, "nocode");

    assert_eq!(code, 3, "{summary}");
    assert_eq!(summary["verdict"], "NOT_RUN");
    // The second repair prompt would be identical to the first, so it is never sent.
    assert_eq!(summary["model_requests"], 2);
    assert_eq!(summary["failed_attempts"], 2);
    assert_eq!(summary["prompt_tokens"], 80);
    assert_eq!(model.hits.load(Ordering::SeqCst), 2);
    let verdict = read_json(&evidence.join("verdict.json"));
    assert_eq!(verdict["blockers"][0], "no_valid_patch");
    assert_eq!(
        read_json(&evidence.join("accounting.json"))["totals"]["invalid_outputs"],
        2
    );
}

#[test]
fn an_unreachable_model_is_not_run_not_fail() {
    // Without the shipped warm-up, so the failure is the first attempt's (a warm-up failure
    // is covered by `a_failed_warmup_stops_the_run_before_the_first_attempt`).
    let workflow = workflow_without_warmup("offline");
    let (code, summary, evidence) = run_with_workflow("http://127.0.0.1:9", "offline", &workflow);

    // The run asks Ollama for its models before the first request (MME-9774), so nothing was
    // sent and nothing failed.
    assert_eq!(code, 3, "{summary}");
    assert_eq!(summary["verdict"], "NOT_RUN");
    assert_eq!(summary["model_requests"], 0);
    assert_eq!(summary["failed_attempts"], 0);
    assert_eq!(
        summary["preflight"],
        serde_json::json!(["model_unavailable"])
    );
    let blocker = read_json(&evidence.join("verdict.json"))["blockers"][0].clone();
    assert!(
        blocker.as_str().is_some_and(|said| said
            .starts_with("model_unavailable: nothing answers at the address of --ollama (")),
        "{blocker}"
    );
}

#[test]
fn bounded_edit_runs_the_real_independent_verifier_and_records_a_passing_attempt() {
    let root = evidence_root("bounded-source");
    std::fs::create_dir_all(&root).expect("fixture root");
    let repo = root.join("calc");
    let base = molly_run::materialize(&fixtures().join("calc"), &repo).expect("fixture repository");
    let source = std::fs::read(repo.join("src/lib.rs")).expect("read pinned file");
    let mut task: Value = serde_json::from_slice(
        &std::fs::read(fixtures().join("task.json")).expect("read task template"),
    )
    .expect("parse task template");
    task["revision"] = json!(base);
    task["bounded_edit"] = json!({
        "source_sha256": molly_verify::sha256_hex(&source),
        "first_line": 7,
        "last_line": 9,
    });
    let task_path = root.join("task.json");
    std::fs::write(&task_path, task.to_string()).expect("write task");
    let response = json!({
        "schema_version": "molly.tier_zero.v1",
        "edits": [{"path": "src/lib.rs", "find": "pub fn add(a: i64, b: i64) -> i64 {\n    a - b", "replace": "pub fn add(a: i64, b: i64) -> i64 {\n    a + b"}],
    });
    let fake = fake_ollama(vec![(response.to_string(), 120, 55)]);
    let workflow = workflow_without_warmup("bounded");
    let (code, summary, evidence) = run_with_task(&fake.url, "bounded", &workflow, &task_path);
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(fake.hits.load(Ordering::SeqCst), 1);
    let accounting: Value = serde_json::from_slice(
        &std::fs::read(evidence.join("accounting.json")).expect("read accounting"),
    )
    .expect("parse accounting");
    assert_eq!(accounting["attempts"][0]["verdict"], "PASS");
    assert_eq!(accounting["attempts"][0]["outcome"], "patch_proposed");
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_file(workflow);
}
