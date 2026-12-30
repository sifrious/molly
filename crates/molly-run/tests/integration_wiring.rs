//! Wave 1 integration of the run loop: what `workflow.v1` may ask for and what the loop refuses
//! before a run starts (`Workflow::require_supported`), the per-file size limit
//! (`runtime.max_file_bytes`), the workflow's attempt budget, and the per-task lease. Every
//! model here is a fake on a loopback address; nothing calls a real model.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use molly_run::durable::Lease;
use molly_run::{Options, RunError, run};
use molly_verify::sha256_hex;
use serde_json::{Value, json};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "molly-run-wiring-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        Self(dir.canonicalize().expect("real path"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A model on a loopback address that gives these answers in turn, and the prompts it got.
fn model(responses: Vec<String>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let (sender, receiver) = channel();
    thread::spawn(move || {
        let mut responses = responses.into_iter();
        loop {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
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
            // A scripted model gives no list of models, and the list is no model request.
            if head.starts_with("GET /api/tags ") {
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            }
            let Some(response) = responses.next() else {
                break;
            };
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let _ = sender.send(body["prompt"].as_str().unwrap_or_default().to_owned());
            let answer = json!({
                "response": response, "done": true, "prompt_eval_count": 10, "eval_count": 5
            })
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (url, receiver)
}

/// A program in place of the verifier that counts its calls in `log` and gives `outcome`.
fn verifier(root: &Path, log: &Path, outcome: &str) -> PathBuf {
    let path = root.join("verifier.sh");
    std::fs::create_dir_all(log).expect("log");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nn=$(ls '{log}' | wc -l | tr -d ' ')\ntouch '{log}'/call-$n\nprintf '{{\"outcome\": \"{outcome}\", \"blockers\": [\"command_failed: cargo test; failing tests: adds\"]}}'\n",
            log = log.display()
        ),
    )
    .expect("script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
    path
}

fn calls(log: &Path) -> usize {
    std::fs::read_dir(log).map_or(0, Iterator::count)
}

/// A one-file task in `root`, and the fixture workflow without the warm-up, with `edit`
/// applied to its text.
fn task(root: &Path, edit: impl Fn(String) -> String) -> (PathBuf, PathBuf) {
    let repo = root.join("repo");
    for (path, text) in [
        (
            "src/lib.rs",
            "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n",
        ),
        (
            "tests/arith.rs",
            "#[test]\nfn adds() {\n    assert_eq!(calc::add(2, 3), 5);\n}\n",
        ),
        (
            "Cargo.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
    ] {
        let file = repo.join(path);
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        std::fs::write(file, text).expect("write");
    }
    let task = root.join("task.json");
    std::fs::write(
        &task,
        json!({
            "id": "wiring",
            "title": "Fix add",
            "description": "add returns the sum.",
            "repo": "repo",
            "symbols": ["add"],
            "acceptance": ["cargo test passes"],
            "authorized_files": ["src/lib.rs"],
            "protected": ["tests/**", "Cargo.toml"],
            "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 180}]
        })
        .to_string(),
    )
    .expect("task");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1/workflow.yaml");
    let text = std::fs::read_to_string(fixture).expect("workflow");
    let workflow = root.join("workflow.yaml");
    std::fs::write(
        &workflow,
        edit(text.replace("warmup: true", "warmup: false")),
    )
    .expect("workflow");
    (task, workflow)
}

fn options(
    root: &Path,
    task: PathBuf,
    workflow: PathBuf,
    url: String,
    verifier: PathBuf,
) -> Options {
    Options {
        consent: None,
        task,
        workflow,
        evidence_root: root.join("evidence"),
        verifier,
        ollama_url: url,
        state_root: root.join("state"),
        run_id: Some("wiring-1".to_owned()),
        lease_ttl_ms: 60_000,
        tracker: None,
    }
}

/// The fix as the exact edit that a task asks for by default.
const FIXED: &str = "```json\n{\"edits\": [{\"path\": \"src/lib.rs\", \"find\": \"a - b\", \"replace\": \"a + b\"}]}\n```\n";

#[test]
fn a_workflow_the_loop_cannot_run_is_refused_before_any_request() {
    for (edit, refusal) in [
        (
            ("inference: local-only", "inference: claude"),
            "inference_not_wired:claude",
        ),
        (
            (
                "  - { id: verify, uses: verification.independent }",
                "  - { id: route, uses: route.select }\n  - { id: verify, uses: verification.independent }",
            ),
            "stage_not_wired:route.select",
        ),
        // A Tarpit stage reviews with the model it names (`profile.model_source: stage`); one
        // that names none is refused before any request.
        (
            (
                "  - { id: verify, uses: verification.independent }",
                "  - { id: baseline, uses: tarpit.baseline }\n  - { id: verify, uses: verification.independent }",
            ),
            "profile_not_wired:baseline",
        ),
        (
            (
                "  - { id: verify, uses: verification.independent }",
                "  - { id: verify, uses: verification.independent }\n  - { id: critique, uses: tarpit.delta }",
            ),
            "profile_not_wired:critique",
        ),
    ] {
        let root = TempDir::new("refused");
        let (task, workflow) = task(&root.0, |text| {
            assert!(text.contains(edit.0), "{}", edit.0);
            text.replace(edit.0, edit.1).replacen(
                "version: 1\n",
                "version: 1\nschema_version: workflow.v1\n",
                1,
            )
        });
        let (url, prompts) = model(vec![FIXED.to_owned()]);
        let log = root.0.join("verified");
        let options = options(
            &root.0,
            task,
            workflow,
            url,
            verifier(&root.0, &log, "PASS"),
        );
        let error = run(&options).expect_err("refused");
        assert!(matches!(error, RunError::Workflow(_)), "{error}");
        assert!(error.to_string().contains(refusal), "{error}");
        assert!(prompts.try_recv().is_err(), "no request was sent");
        assert_eq!(calls(&log), 0);
    }
}

#[test]
fn a_file_over_the_workflow_size_limit_is_refused_unwritten() {
    let root = TempDir::new("size");
    let (task, workflow) = task(&root.0, |text| {
        text.replace("durable: false }", "durable: false, max_file_bytes: 16 }")
            .replacen(
                "version: 1\n",
                "version: 1\nschema_version: workflow.v1\n",
                1,
            )
    });
    let (url, _prompts) = model(vec![FIXED.to_owned(), FIXED.to_owned(), FIXED.to_owned()]);
    let log = root.0.join("verified");
    let options = options(
        &root.0,
        task,
        workflow,
        url,
        verifier(&root.0, &log, "PASS"),
    );
    let summary = run(&options).expect("run");
    assert_ne!(summary.verdict, "PASS");
    assert_eq!(
        calls(&log),
        0,
        "the verifier never sees a refused candidate"
    );
    let journal = std::fs::read_to_string(options.state_root.join("wiring-1/journal.jsonl"))
        .expect("journal");
    assert!(journal.contains("file_too_large: src/lib.rs"), "{journal}");
}

#[test]
fn the_workflow_budget_stops_the_run_with_exit_five_reasons() {
    let root = TempDir::new("budget");
    let (task, workflow) = task(&root.0, |text| {
        format!("{text}budget: {{ attempts_per_task: 1, attempts_per_fingerprint: 1 }}\n").replacen(
            "version: 1\n",
            "version: 1\nschema_version: workflow.v1\n",
            1,
        )
    });
    let (url, prompts) = model(vec![FIXED.to_owned(), FIXED.to_owned()]);
    let log = root.0.join("verified");
    let options = options(
        &root.0,
        task,
        workflow,
        url,
        verifier(&root.0, &log, "FAIL"),
    );
    let summary = run(&options).expect("run");
    let stop = summary.stop.expect("a budget stop");
    assert!(
        matches!(
            stop["reason"].as_str(),
            Some("task_attempts_exhausted" | "fingerprint_attempts_exhausted")
        ),
        "{stop}"
    );
    assert_eq!(calls(&log), 1);
    assert!(prompts.recv().is_ok());
    assert!(
        prompts.try_recv().is_err(),
        "the second request was never sent"
    );
}

#[test]
fn a_second_run_of_a_task_waits_for_the_live_one() {
    let root = TempDir::new("task-lease");
    let (task, workflow) = task(&root.0, |text| text);
    let (url, prompts) = model(vec![FIXED.to_owned()]);
    let log = root.0.join("verified");
    let options = options(
        &root.0,
        task,
        workflow,
        url,
        verifier(&root.0, &log, "PASS"),
    );
    // The task key: id, the repository's real path, revision (none).
    let repo = std::fs::canonicalize(options.task.with_file_name("repo")).expect("repo");
    let key = format!("wiring\0{}\0", repo.display());
    let dir = options
        .state_root
        .join(".task-leases")
        .join(sha256_hex(key.as_bytes()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (held, _) = Lease::acquire(&dir, "another-run", 60_000).expect("lease");
    let error = run(&options).expect_err("the task is held");
    assert!(matches!(error, RunError::Lease(_)), "{error}");
    assert!(prompts.try_recv().is_err(), "no request was sent");
    held.release().expect("release");
    assert_eq!(run(&options).expect("run").verdict, "PASS");
}
