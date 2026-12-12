//! MME-9526: a run killed with SIGKILL (`kill -9`) mid-run restarts and finishes.
//!
//! These tests drive the real `molly-core` binary against a scripted fake Ollama, kill
//! it at a chosen point with `Child::kill` (SIGKILL on Unix, so no cleanup code runs),
//! and restart it with the same `--run-id`. They prove four things:
//! - the lease refuses a second live process,
//! - an expired lease is reclaimed under a new epoch,
//! - a model reply that has a receipt is never requested again, and one that was lost
//!   is requested again and still counted,
//! - a finished run replays without doing anything.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const FIXED: &str = "```rust\n/// Returns the sum of `a` and `b`.\npub fn add(a: i64, b: i64) -> i64 {\n    a + b\n}\n\n/// Returns `a` minus `b`.\npub fn sub(a: i64, b: i64) -> i64 {\n    a - b\n}\n```\n";

#[derive(Clone)]
enum Reply {
    /// Accept the request and never answer, like a model mid-generation.
    Hang,
    Answer(&'static str, u64, u64),
}

struct FakeOllama {
    url: String,
    /// Model requests that are not warm-ups: the ones that consume a scripted reply.
    hits: Arc<AtomicUsize>,
    /// Warm-up requests (empty prompt, one token), counted on the wire.
    warmups: Arc<AtomicUsize>,
}

/// A warm-up request is an empty prompt that asks for one token.
fn is_warmup(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|value| value["prompt"] == "" && value["options"]["num_predict"] == 1)
}

impl FakeOllama {
    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    fn warmups(&self) -> usize {
        self.warmups.load(Ordering::SeqCst)
    }
}

fn fake_ollama(script: Vec<Reply>) -> FakeOllama {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    let warmups = Arc::new(AtomicUsize::new(0));
    let warm_counter = Arc::clone(&warmups);
    let script = Arc::new(Mutex::new(script));

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let counter = Arc::clone(&counter);
            let warm_counter = Arc::clone(&warm_counter);
            let script = Arc::clone(&script);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                let mut length = 0usize;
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
                if is_warmup(&body) {
                    warm_counter.fetch_add(1, Ordering::SeqCst);
                    let payload = json!({"response": "", "done": true}).to_string();
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    return;
                }
                let index = counter.fetch_add(1, Ordering::SeqCst);
                let reply = {
                    let script = script.lock().expect("lock");
                    script[index.min(script.len() - 1)].clone()
                };
                match reply {
                    Reply::Hang => std::thread::sleep(Duration::from_secs(300)),
                    Reply::Answer(text, prompt, completion) => {
                        let payload = json!({"response": text, "prompt_eval_count": prompt, "eval_count": completion, "total_duration": 1_000_000, "done": true}).to_string();
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                            payload.len()
                        );
                    }
                }
            });
        }
    });

    FakeOllama { url, hits, warmups }
}

struct Run {
    root: PathBuf,
    run_id: &'static str,
    ollama: String,
    /// Lease TTL passed to `molly-core`. Long, so a live run never depends on machine load.
    lease_ttl_ms: u64,
}

impl Run {
    fn new(run_id: &'static str, ollama: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "molly-durable-{run_id}-{}-{nanos}",
            std::process::id()
        ));
        Self {
            root,
            run_id,
            ollama: ollama.to_owned(),
            lease_ttl_ms: 30_000,
        }
    }

    fn with_lease_ttl_ms(mut self, ttl_ms: u64) -> Self {
        self.lease_ttl_ms = ttl_ms;
        self
    }

    fn command(&self) -> Command {
        self.command_with(&self.root.join("evidence"))
    }

    fn command_with(&self, evidence: &Path) -> Command {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1");
        let mut command = Command::new(env!("CARGO_BIN_EXE_molly-core"));
        command
            .args(["run", "--task"])
            .arg(fixtures.join("task.json"))
            .arg("--workflow")
            .arg(fixtures.join("workflow.yaml"))
            .arg("--evidence")
            .arg(evidence)
            .arg("--state")
            .arg(self.root.join("state"))
            .args([
                "--run-id",
                self.run_id,
                "--lease-ttl-ms",
                &self.lease_ttl_ms.to_string(),
                "--ollama",
                &self.ollama,
            ]);
        command
    }

    fn spawn(&self) -> Child {
        self.command()
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn molly-core")
    }

    fn once(&self) -> (i32, Value) {
        let output = self.command().output().expect("molly-core runs");
        let document = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
            panic!(
                "stdout is JSON: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });
        (output.status.code().unwrap_or(-1), document)
    }

    fn state(&self) -> PathBuf {
        self.root.join("state").join(self.run_id)
    }

    fn checkpoints(&self) -> Vec<Value> {
        std::fs::read_to_string(self.state().join("checkpoints.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    fn events(&self) -> Vec<String> {
        self.checkpoints()
            .iter()
            .map(|line| line["event"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// Make the holder's lease read as expired now, without waiting out its TTL. Call it
    /// only once the holder can no longer renew: killed with SIGKILL or stopped with
    /// SIGSTOP. It backdates `renewed_at_ms` past the TTL, so the next process sees what
    /// it would see after the real wall-clock expiry. A real expiry is covered by
    /// `a_killed_holders_lease_expires_by_wall_clock_alone` and by the unit tests in molly-run.
    fn expire_lease(&self) {
        let path = self.state().join("lease.json");
        let mut lease: Value =
            serde_json::from_slice(&std::fs::read(&path).expect("lease.json")).expect("lease json");
        let ttl = lease["ttl_ms"].as_u64().expect("ttl");
        let now = u64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_millis(),
        )
        .expect("ms");
        lease["renewed_at_ms"] = Value::from(now.saturating_sub(ttl + 1000));
        std::fs::write(&path, serde_json::to_vec(&lease).expect("lease bytes")).expect("backdate");
    }

    /// Wait out the killed holder's lease by wall clock, which no heartbeat renews any more.
    fn wait_for_lease_expiry(&self) {
        let lease: Value = serde_json::from_slice(
            &std::fs::read(self.state().join("lease.json")).expect("lease.json"),
        )
        .expect("lease json");
        let expires = lease["renewed_at_ms"].as_u64().expect("renewed")
            + lease["ttl_ms"].as_u64().expect("ttl");
        loop {
            let now = u64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_millis(),
            )
            .expect("ms");
            if now > expires + 50 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn kill_9(child: &mut Child) {
    child.kill().expect("SIGKILL");
    let status = child.wait().expect("wait");
    assert!(
        status.code().is_none(),
        "the run ended on its own ({status}) before it was killed"
    );
}

/// The one end-to-end test of real expiry. Every other test backdates the lease with
/// `expire_lease`, so none of them waits out a TTL or depends on machine load. Here the
/// holder is killed at once, so a slow machine can only make the wait longer, never fail it.
#[test]
fn a_killed_holders_lease_expires_by_wall_clock_alone() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED, 100, 10)]);
    let run = Run::new("kill-wall-clock", &model.url).with_lease_ttl_ms(1500);
    let mut child = run.spawn();
    wait_until("the first model request", || model.hits() >= 1);
    kill_9(&mut child);

    run.wait_for_lease_expiry();

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["resumed"], true);
    assert_eq!(summary["epoch"], 2);
    assert!(
        run.events().iter().any(|event| event == "lease.recovered"),
        "an expired lease is reclaimed"
    );
}

#[test]
fn kill_9_during_a_model_request_then_restart_recovers_and_counts_the_lost_request() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED, 100, 10)]);
    let run = Run::new("kill-during-model", &model.url);
    let mut child = run.spawn();
    wait_until("the first model request", || model.hits() >= 1);

    // While the first process is alive, its lease refuses a second one.
    let (code, refused) = run.once();
    assert_eq!(code, 4, "{refused}");
    assert_eq!(refused["error"], "already_leased");

    kill_9(&mut child);
    run.expire_lease();

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(summary["resumed"], true);
    assert_eq!(summary["epoch"], 2);
    assert_eq!(summary["attempts"], 1);
    assert_eq!(summary["model_requests"], 2, "the lost request is counted");
    assert_eq!(summary["failed_attempts"], 1);
    assert_eq!(summary["prompt_tokens"], 100);
    assert_eq!(model.hits(), 2, "the lost request was sent again, once");

    let events = run.events();
    for expected in [
        "lease.acquired",
        "model.requested",
        "lease.recovered",
        "model.request_interrupted",
        "model.receipt",
        "verification.verdict",
        "run.concluded",
    ] {
        assert!(
            events.iter().any(|event| event == expected),
            "missing {expected}: {events:?}"
        );
    }
    let recovered = run
        .checkpoints()
        .into_iter()
        .find(|line| line["event"] == "lease.recovered")
        .expect("lease.recovered");
    assert_eq!(recovered["data"]["previous_epoch"], 1);
    assert_eq!(recovered["epoch"], 2);

    let evidence = PathBuf::from(summary["evidence"].as_str().expect("evidence"));
    let accounting: Value = serde_json::from_slice(
        &std::fs::read(evidence.join("accounting.json")).expect("accounting"),
    )
    .expect("json");
    assert_eq!(accounting["totals"]["interrupted_requests"], 1);
    assert_eq!(accounting["attempts"][0]["outcome"], "interrupted");
    assert_eq!(accounting["attempts"][1]["verdict"], "PASS");
    let state: Value =
        serde_json::from_slice(&std::fs::read(run.state().join("run.json")).expect("run.json"))
            .expect("json");
    assert_eq!(state["status"], "succeeded");
    let lease: Value =
        serde_json::from_slice(&std::fs::read(run.state().join("lease.json")).expect("lease"))
            .expect("json");
    let token = lease["token"].as_str().expect("token");
    let checkpoints =
        std::fs::read_to_string(run.state().join("checkpoints.jsonl")).expect("checkpoints");
    let events_file = std::fs::read_to_string(evidence.join("events.jsonl")).expect("events");
    for (name, text) in [
        ("run.json", state.to_string()),
        ("checkpoints", checkpoints),
        ("evidence", events_file),
    ] {
        assert!(!text.contains(token), "the lease token leaked into {name}");
    }
    assert_eq!(lease["released"], true);

    // No absolute local path is written into run state, receipts, checkpoints or the
    // evidence log: they are relative to their roots. The repository is public.
    assert_eq!(state["result"]["evidence"], run.run_id);
    assert!(
        state["trusted"]
            .as_str()
            .is_some_and(|path| path.starts_with("work/")),
        "{}",
        state["trusted"]
    );
    let finalize =
        std::fs::read_to_string(run.state().join("receipts/finalize.json")).expect("finalize");
    let all_state = std::fs::read_to_string(run.state().join("run.json")).expect("run.json");
    let root = run.root.to_string_lossy().into_owned();
    let real_root = run
        .root
        .canonicalize()
        .expect("root")
        .to_string_lossy()
        .into_owned();
    for (name, text) in [
        ("run.json", all_state.as_str()),
        ("finalize.json", finalize.as_str()),
        (
            "checkpoints",
            std::fs::read_to_string(run.state().join("checkpoints.jsonl"))
                .expect("checkpoints")
                .as_str(),
        ),
    ] {
        for absolute in [root.as_str(), real_root.as_str()] {
            assert!(
                !text.contains(absolute),
                "{name} holds an absolute local path"
            );
        }
    }

    // A finished run replays: same verdict, no model call, no new checkpoint.
    let before = run.checkpoints().len();
    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["verdict"], "PASS");
    assert_eq!(model.hits(), 2);
    assert_eq!(run.checkpoints().len(), before);
}

#[test]
fn kill_9_after_the_model_receipt_reuses_it_instead_of_asking_again() {
    let model = fake_ollama(vec![Reply::Answer(FIXED, 100, 10)]);
    let run = Run::new("kill-after-receipt", &model.url);
    let mut child = run.spawn();
    wait_until("the model receipt", || {
        run.events().iter().any(|event| event == "model.receipt")
    });
    kill_9(&mut child);
    run.expire_lease();

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(summary["epoch"], 2);
    assert_eq!(summary["model_requests"], 1);
    assert_eq!(summary["failed_attempts"], 0);
    assert_eq!(summary["prompt_tokens"], 100, "tokens are counted once");
    assert_eq!(
        model.hits(),
        1,
        "the reply had a receipt, so it was not requested again"
    );

    let events = run.events();
    assert!(
        events.iter().any(|event| event == "model.receipt_reused"),
        "{events:?}"
    );
    assert!(
        events.iter().any(|event| event == "lease.recovered"),
        "{events:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| *event == "model.requested")
            .count(),
        1
    );
}

#[test]
fn a_resumed_run_does_not_warm_the_model_again_once_the_first_request_has_a_receipt() {
    // The shipped workflow sets `warmup: true`. `hits` counts real requests and `warmups`
    // counts warm-up requests, both on the wire, so a repeated warm-up is caught even if
    // it is not recorded as a `model.warmup` event.
    let model = fake_ollama(vec![Reply::Answer(FIXED, 100, 10)]);
    let run = Run::new("kill-after-receipt-warm", &model.url);
    let mut child = run.spawn();
    wait_until("the model receipt", || {
        run.events().iter().any(|event| event == "model.receipt")
    });
    kill_9(&mut child);
    run.expire_lease();
    assert_eq!(model.hits(), 1, "one request");
    assert_eq!(model.warmups(), 1, "one warm-up before the first request");

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(model.hits(), 1, "the resume sent nothing to the model");
    assert_eq!(model.warmups(), 1, "the resume sent no second warm-up");
    let warmups = run
        .events()
        .iter()
        .filter(|event| *event == "model.warmup")
        .count();
    assert_eq!(warmups, 1, "the resume did not warm the model again");
}

#[test]
fn a_changed_task_cannot_resume_a_killed_run() {
    let model = fake_ollama(vec![Reply::Hang]);
    let run = Run::new("stale-task", &model.url);
    let mut child = run.spawn();
    wait_until("the first model request", || model.hits() >= 1);
    kill_9(&mut child);
    run.expire_lease();

    // Point the same run id at a different task.
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1");
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["run", "--task"])
        .arg(fixtures.join("words-task.json"))
        .arg("--workflow")
        .arg(fixtures.join("workflow.yaml"))
        .arg("--evidence")
        .arg(run.root.join("evidence"))
        .arg("--state")
        .arg(run.root.join("state"))
        .args(["--run-id", run.run_id, "--ollama", &model.url])
        .output()
        .expect("runs");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("stale_attempt"));
    assert_eq!(model.hits(), 1);
}

/// Kill a run during its first model request and leave it waiting for a restart.
fn killed_during_the_model(run_id: &'static str) -> (FakeOllama, Run) {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED, 100, 10)]);
    let run = Run::new(run_id, &model.url);
    let mut child = run.spawn();
    wait_until("the first model request", || model.hits() >= 1);
    kill_9(&mut child);
    run.expire_lease();
    (model, run)
}

#[test]
fn a_corrupt_middle_checkpoint_fails_loudly_and_nothing_is_dropped_or_resent() {
    let (model, run) = killed_during_the_model("corrupt-checkpoint");
    let path = run.state().join("checkpoints.jsonl");
    let original = std::fs::read_to_string(&path).expect("checkpoints");
    let mut lines: Vec<String> = original.lines().map(str::to_owned).collect();
    assert!(lines.len() >= 4, "{lines:?}");
    lines[1] = "{ this line is corrupt".to_owned();
    let corrupted = format!("{}\n", lines.join("\n"));
    std::fs::write(&path, &corrupted).expect("corrupt");

    let output = run.command().output().expect("molly-core runs");

    assert!(!output.status.success(), "must exit non-zero");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("checkpoints_corrupt: line 2"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        corrupted,
        "the log is left exactly as it was, so later lines (and the model request they record) are kept"
    );
    assert_eq!(model.hits(), 1, "no model request was repeated");
}

#[test]
fn a_corrupt_lease_blocks_the_run_instead_of_repeating_the_model_request() {
    let (model, run) = killed_during_the_model("corrupt-lease");
    std::fs::write(run.state().join("lease.json"), "{ not json").expect("corrupt");
    let checkpoints_before =
        std::fs::read_to_string(run.state().join("checkpoints.jsonl")).expect("checkpoints");

    let (code, refused) = run.once();

    assert_eq!(code, 4, "{refused}");
    assert_eq!(refused["error"], "lease_io_error");
    assert_eq!(model.hits(), 1, "no model request was repeated");
    assert_eq!(
        std::fs::read_to_string(run.state().join("checkpoints.jsonl")).expect("checkpoints"),
        checkpoints_before,
        "nothing was recorded by the refused attempt"
    );
}

#[test]
fn a_six_way_start_race_gives_the_losers_already_leased() {
    let model = fake_ollama(vec![Reply::Hang]);
    let run = Run::new("start-race", &model.url);
    let mut children: Vec<Child> = (0..6)
        .map(|_| {
            run.command()
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn")
        })
        .collect();

    wait_until("five starters have lost the race", || {
        children
            .iter_mut()
            .filter_map(|child| child.try_wait().ok().flatten())
            .count()
            >= 5
    });

    let mut codes = Vec::new();
    let mut still_running = 0;
    for child in &mut children {
        match child.try_wait().expect("try_wait") {
            Some(status) => {
                let code = status.code().unwrap_or(-1);
                // Drain stderr so a "holds no run" failure is visible.
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut pipe, &mut stderr);
                }
                assert_ne!(
                    code, 1,
                    "a loser must not exit 1 holds-no-run; got {code}: {stderr}"
                );
                codes.push(code);
            }
            None => still_running += 1,
        }
    }
    assert_eq!(
        still_running, 1,
        "exactly one holder should still be running: {codes:?}"
    );
    assert_eq!(codes.len(), 5, "{codes:?}");
    assert!(
        codes.iter().all(|code| *code == 4),
        "losers must exit 4 already_leased, not {codes:?}"
    );

    for child in &mut children {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[test]
fn replay_with_a_different_evidence_root_prints_a_path_that_exists_or_nothing() {
    let model = fake_ollama(vec![Reply::Answer(FIXED, 100, 10)]);
    let run = Run::new("replay-evidence", &model.url);
    let (code, first) = run.once();
    assert_eq!(code, 0, "{first}");
    let original = PathBuf::from(first["evidence"].as_str().expect("evidence"));
    assert!(original.is_dir(), "the real bundle is at {original:?}");
    assert!(original.join("accounting.json").is_file());

    let other = run.root.join("other-evidence");
    std::fs::create_dir_all(&other).expect("other root");
    let output = run.command_with(&other).output().expect("replay");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let replay: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(replay["replayed"], true);

    let printed = replay["evidence"].as_str().unwrap_or_default();
    let fake = other.join(run.run_id);
    assert_ne!(
        PathBuf::from(printed),
        fake,
        "must not print a path under the new root that is not there"
    );
    if !printed.is_empty() {
        assert!(
            Path::new(printed).is_dir(),
            "a printed evidence path must exist: {printed}"
        );
    }
    assert!(!fake.exists(), "nothing was written under the other root");
    assert!(
        original.join("accounting.json").is_file(),
        "the real bundle is untouched"
    );
}

#[test]
fn a_relative_default_state_root_is_resolved_against_the_caller_cwd() {
    // The default --state is `.molly/runs`. git worktree add runs with cwd set to the
    // trusted copy, so a relative state root used to be created inside that copy and
    // writing the candidate failed with "No such file or directory".
    let model = fake_ollama(vec![Reply::Answer(FIXED, 100, 10)]);
    let run = Run::new("relative-state", &model.url);
    let cwd = run.root.join("caller");
    std::fs::create_dir_all(&cwd).expect("caller cwd");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1");

    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .current_dir(&cwd)
        .args(["run", "--task"])
        .arg(fixtures.join("task.json"))
        .arg("--workflow")
        .arg(fixtures.join("workflow.yaml"))
        .arg("--evidence")
        .arg("evidence")
        .args([
            "--run-id",
            "relative-state",
            "--lease-ttl-ms",
            "30000",
            "--ollama",
        ])
        .arg(&run.ollama)
        .output()
        .expect("molly-core runs");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let summary: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(summary["verdict"], "PASS", "{summary}");

    let state = cwd.join(".molly/runs/relative-state");
    assert!(
        state.join("run.json").is_file(),
        "state is under the caller cwd"
    );
    assert!(
        cwd.join("evidence/relative-state/accounting.json")
            .is_file(),
        "relative --evidence is also under the caller cwd"
    );
    assert!(
        !cwd.join(".molly/runs/relative-state/work").exists()
            || std::fs::read_dir(cwd.join(".molly/runs/relative-state/work"))
                .into_iter()
                .flatten()
                .flatten()
                .all(|entry| {
                    let nested = entry.path().join(".molly");
                    !nested.exists()
                }),
        "the default state root was not created inside the trusted worktree"
    );
}

#[test]
fn a_tmp_to_run_json_flip_never_exits_1_holds_no_run() {
    // A flipper cycles a fresh run dir through empty → `.run.json.<pid>.tmp` →
    // `run.json` → gone, while 150 starters start. None of them may exit 1
    // "holds no run".
    // A short Answer, not Hang: a starter that wins must finish quickly so 150 starts stay bounded.
    let model = fake_ollama(vec![Reply::Answer(FIXED, 100, 10)]);
    let mut holds_no_run = 0;
    for n in 0..150 {
        let id: &'static str = Box::leak(format!("t-{n}").into_boxed_str());
        let run = Run::new(id, &model.url);
        let dir = run.state();
        std::fs::create_dir_all(&dir).expect("state dir");
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let flipper = {
            let dir = dir.clone();
            let stop = std::sync::Arc::clone(&stop);
            std::thread::spawn(move || {
                let tmp = dir.join(".run.json.1.tmp");
                let run_json = dir.join("run.json");
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::fs::remove_file(&run_json);
                    let _ = std::fs::remove_file(&tmp);
                    let _ = std::fs::write(&tmp, "{}");
                    let _ = std::fs::rename(&tmp, &run_json);
                    let _ = std::fs::remove_file(&run_json);
                }
            })
        };
        let output = run.command().output().expect("start");
        stop.store(true, Ordering::Relaxed);
        let _ = flipper.join();
        let code = output.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if code == 1 && stderr.contains("holds no run") {
            holds_no_run += 1;
        }
    }
    assert_eq!(
        holds_no_run, 0,
        "{holds_no_run} of 150 starters exited 1 holds-no-run"
    );
}
