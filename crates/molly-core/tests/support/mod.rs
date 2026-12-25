//! Shared helpers for the journal and tracker end-to-end tests: the real `molly-core`
//! binary, a scripted fake Ollama and a fake Linear. Nothing here touches the network.
#![allow(dead_code)]

pub mod commits;
pub mod dashboard;
pub mod files;
pub mod journal_fixture;
pub mod php_oracle;
pub mod reworded;
pub mod secrets;
pub mod standalone;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const FIXED: &str = "```rust\n/// Returns the sum of `a` and `b`.\npub fn add(a: i64, b: i64) -> i64 {\n    a + b\n}\n\n/// Returns `a` minus `b`.\npub fn sub(a: i64, b: i64) -> i64 {\n    a - b\n}\n```\n";
/// `FIXED` as the files envelope a task with two or more authorized files must reply with.
pub const FIXED_FILES: &str = "```json\n{\"summary\": \"Subtract in sub.\", \"files\": [{\"path\": \"src/lib.rs\", \"content\": \"/// Returns the sum of `a` and `b`.\\npub fn add(a: i64, b: i64) -> i64 {\\n    a + b\\n}\\n\\n/// Returns `a` minus `b`.\\npub fn sub(a: i64, b: i64) -> i64 {\\n    a - b\\n}\\n\"}]}\n```\n";
pub const WRONG: &str = "```rust\n/// Returns the sum of `a` and `b`.\npub fn add(a: i64, b: i64) -> i64 {\n    a * b\n}\n\n/// Returns `a` minus `b`.\npub fn sub(a: i64, b: i64) -> i64 {\n    a - b\n}\n```\n";

#[derive(Clone)]
pub enum Reply {
    /// Accept the request and never answer, like a model mid-generation.
    Hang,
    Answer(&'static str),
    /// Answer after [`FakeOllama::release`].
    Held(&'static str),
    /// Answer with these counters in place of the usual ones, named as Ollama names them.
    Counted(&'static str, Value),
}

/// Closed until somebody opens it.
#[derive(Clone)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn new(closed: bool) -> Self {
        Self(Arc::new((Mutex::new(closed), Condvar::new())))
    }

    fn open(&self) {
        *self.0.0.lock().expect("lock") = false;
        self.0.1.notify_all();
    }

    fn wait(&self) {
        let mut closed = self.0.0.lock().expect("lock");
        while *closed {
            closed = self.0.1.wait(closed).expect("wait");
        }
    }
}

pub struct FakeOllama {
    pub url: String,
    hits: Arc<AtomicUsize>,
    warmups: Arc<AtomicUsize>,
    /// Every prompt that was sent, in order.
    pub prompts: Arc<Mutex<Vec<String>>>,
    gate: Gate,
}

impl FakeOllama {
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    /// How often the model was asked to load. [`FakeOllama::hits`] leaves those out.
    pub fn warmups(&self) -> usize {
        self.warmups.load(Ordering::SeqCst)
    }

    /// Let the held answers go.
    pub fn release(&self) {
        self.gate.open();
    }
}

/// Whether a request asks Ollama for its list of models, as a run does before its first request.
pub fn is_list(head: &str) -> bool {
    head.starts_with("GET /api/tags ")
}

/// The answer to `GET /api/tags`: the list of these models, or `404` for a scripted model that
/// gives no list. Either way it is no request to the model.
pub fn list_answer(models: Option<&[&str]>) -> String {
    match models {
        Some(models) => {
            let models: Vec<Value> = models
                .iter()
                .map(|name| json!({"name": name, "model": name}))
                .collect();
            let payload = json!({"models": models}).to_string();
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            )
        }
        None => {
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
        }
    }
}

/// A warm-up request is an empty prompt that asks for one token.
fn is_warmup(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|value| value["prompt"] == "" && value["options"]["num_predict"] == 1)
}

fn read_request(stream: &std::net::TcpStream) -> (String, Vec<u8>) {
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
    (head, body)
}

pub fn fake_ollama(script: Vec<Reply>) -> FakeOllama {
    fake_ollama_listing(script, None)
}

/// A fake Ollama that lists these models at `/api/tags`. [`fake_ollama`] gives no list, like a
/// scripted model.
pub fn fake_ollama_listing(
    script: Vec<Reply>,
    models: Option<&'static [&'static str]>,
) -> FakeOllama {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    let warmups = Arc::new(AtomicUsize::new(0));
    let loaded = Arc::clone(&warmups);
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let sent = Arc::clone(&prompts);
    let script = Arc::new(Mutex::new(script));
    let gate = Gate::new(true);
    let held = gate.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let counter = Arc::clone(&counter);
            let loaded = Arc::clone(&loaded);
            let sent = Arc::clone(&sent);
            let script = Arc::clone(&script);
            let held = held.clone();
            std::thread::spawn(move || {
                let (head, body) = read_request(&stream);
                if is_list(&head) {
                    let _ = write!(stream, "{}", list_answer(models));
                    return;
                }
                if is_warmup(&body) {
                    loaded.fetch_add(1, Ordering::SeqCst);
                    let payload = json!({"response": "", "done": true}).to_string();
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    return;
                }
                let request: Value = serde_json::from_slice(&body).unwrap_or_default();
                let prompt = request["prompt"].as_str().unwrap_or_default();
                sent.lock().expect("lock").push(prompt.to_owned());
                let index = counter.fetch_add(1, Ordering::SeqCst);
                let reply = {
                    let script = script.lock().expect("lock");
                    script[index.min(script.len() - 1)].clone()
                };
                let usual = |text: &str| json!({"response": text, "prompt_eval_count": 100, "eval_count": 10, "total_duration": 1_000_000, "done": true});
                let payload = match reply {
                    Reply::Hang => {
                        std::thread::sleep(Duration::from_secs(300));
                        return;
                    }
                    Reply::Answer(text) => usual(text),
                    Reply::Held(text) => {
                        held.wait();
                        usual(text)
                    }
                    Reply::Counted(text, mut counters) => {
                        counters["response"] = json!(text);
                        counters["done"] = json!(true);
                        counters
                    }
                }
                .to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
            });
        }
    });
    FakeOllama {
        url,
        hits,
        warmups,
        prompts,
        gate,
    }
}

/// A fake Linear GraphQL endpoint. It records every comment by id, refuses a repeated id
/// the way a unique key would, and can lose the response to the first comment (the post
/// lands, the caller sees a 500) to model a holder killed between post and record.
///
/// Each request is handled on its own thread so a held response does not block a later
/// holder. `fake_linear_holding_first_comment` and `fake_linear_holding_first_request`
/// withhold that HTTP response until [`FakeLinear::release`].
pub struct FakeLinear {
    pub url: String,
    pub comments: Arc<Mutex<Vec<(String, String)>>>,
    pub calls: Arc<AtomicUsize>,
    pub auth: Arc<Mutex<Vec<String>>>,
    hold: Gate,
}

pub fn fake_linear(lose_first_response: bool) -> FakeLinear {
    fake_linear_inner(lose_first_response, Hold::None)
}

/// Record the first comment, then hold the HTTP response until [`FakeLinear::release`].
pub fn fake_linear_holding_first_comment() -> FakeLinear {
    fake_linear_inner(false, Hold::FirstComment)
}

/// Record the comment about the conclusion, then hold its HTTP response until release.
/// The run has journaled its conclusion by then and has not exited.
pub fn fake_linear_holding_the_conclusion() -> FakeLinear {
    fake_linear_inner(false, Hold::Conclusion)
}

/// Hold the first HTTP response (the issue query on a tracker retry) until release.
pub fn fake_linear_holding_first_request() -> FakeLinear {
    fake_linear_inner(false, Hold::FirstRequest)
}

#[derive(Clone, Copy)]
enum Hold {
    None,
    FirstComment,
    FirstRequest,
    Conclusion,
}

fn fake_linear_inner(lose_first_response: bool, hold: Hold) -> FakeLinear {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}/graphql", listener.local_addr().expect("addr"));
    let comments: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let auth: Arc<Mutex<Vec<String>>> = Arc::default();
    let hold_kind = hold;
    let hold = Gate::new(!matches!(hold_kind, Hold::None));
    let (c, n, a, h) = (
        Arc::clone(&comments),
        Arc::clone(&calls),
        Arc::clone(&auth),
        hold.clone(),
    );
    let lose = Arc::new(std::sync::atomic::AtomicBool::new(lose_first_response));
    let still_holding_first = Arc::new(std::sync::atomic::AtomicBool::new(!matches!(
        hold_kind,
        Hold::None
    )));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (c, n, a, h, lose, still, hold_kind) = (
                Arc::clone(&c),
                Arc::clone(&n),
                Arc::clone(&a),
                h.clone(),
                Arc::clone(&lose),
                Arc::clone(&still_holding_first),
                hold_kind,
            );
            std::thread::spawn(move || {
                let mut stream = stream;
                let (head, body) = read_request(&stream);
                n.fetch_add(1, Ordering::SeqCst);
                for line in head.lines() {
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("authorization:") {
                        a.lock().expect("lock").push(value.trim().to_owned());
                    }
                }
                let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let query = request["query"].as_str().unwrap_or_default();
                let variables = &request["variables"];
                let (status, payload, wait) = if query.contains("commentCreate") {
                    let id = variables["id"].as_str().unwrap_or_default().to_owned();
                    let body = variables["body"].as_str().unwrap_or_default().to_owned();
                    let held = match hold_kind {
                        Hold::Conclusion => body.contains("concluded"),
                        _ => true,
                    };
                    let mut comments = c.lock().expect("lock");
                    if comments.iter().any(|(known, _)| *known == id) {
                        (
                            200,
                            json!({"errors": [{"message": "Comment with this id already exists"}]}),
                            false,
                        )
                    } else {
                        comments.push((id, body));
                        drop(comments);
                        if lose.swap(false, Ordering::SeqCst) {
                            (500, json!({"errors": [{"message": "lost"}]}), false)
                        } else {
                            let wait = held && still.swap(false, Ordering::SeqCst);
                            (
                                200,
                                json!({"data": {"commentCreate": {"success": true}}}),
                                wait,
                            )
                        }
                    }
                } else {
                    let wait = matches!(hold_kind, Hold::FirstRequest)
                        && still.swap(false, Ordering::SeqCst);
                    (
                        200,
                        json!({"data": {"issue": {"id": "00000000-0000-4000-8000-000000000001"}}}),
                        wait,
                    )
                };
                if wait {
                    h.wait();
                }
                let payload = payload.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
            });
        }
    });
    FakeLinear {
        url,
        comments,
        calls,
        auth,
        hold,
    }
}

impl FakeLinear {
    pub fn bodies(&self) -> Vec<String> {
        self.comments
            .lock()
            .expect("lock")
            .iter()
            .map(|(_, body)| body.clone())
            .collect()
    }

    /// Let a held first-comment response finish.
    pub fn release(&self) {
        self.hold.open();
    }
}

/// Long enough that no stall a loaded machine produces can expire the lease of a live run.
/// Tests that need an expired lease call [`Run::expire_lease`] instead of waiting.
pub const DEFAULT_LEASE_TTL_MS: u64 = 30_000;

/// Stderr without the line a run without a hand-off starts it with (`molly-core run: no gate
/// ran.`).
pub fn after_notice(stderr: &str) -> String {
    match stderr.split_once('\n') {
        Some((first, rest)) if first.starts_with("molly-core run: no gate ran.") => rest.to_owned(),
        _ => stderr.to_owned(),
    }
}

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1")
}

pub struct Run {
    pub root: PathBuf,
    pub task: PathBuf,
    /// The workflow file. The m1 workflow unless a test names another.
    pub workflow: PathBuf,
    pub run_id: &'static str,
    pub ollama: String,
    pub extra: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Lease TTL passed to `molly-core`. Long, so a run does not depend on machine load.
    pub lease_ttl_ms: u64,
}

impl Run {
    pub fn new(run_id: &'static str, ollama: &str) -> Self {
        // Two tests may use the same run id at the same moment, and the clock alone does
        // not tell them apart: it counts whole microseconds on macOS.
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        Self {
            root: std::env::temp_dir().join(format!(
                "molly-jt-{run_id}-{}-{nanos}-{made}",
                std::process::id()
            )),
            task: fixtures().join("task.json"),
            workflow: fixtures().join("workflow.yaml"),
            run_id,
            ollama: ollama.to_owned(),
            extra: Vec::new(),
            env: Vec::new(),
            lease_ttl_ms: DEFAULT_LEASE_TTL_MS,
        }
    }

    pub fn with_tracker(mut self, url: &str, token: &str) -> Self {
        self.extra = [
            "--tracker",
            "linear",
            "--tracker-issue",
            "MME-9531",
            "--tracker-url",
            url,
        ]
        .map(str::to_owned)
        .to_vec();
        self.env
            .push(("LINEAR_API_KEY".to_owned(), token.to_owned()));
        self
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_molly-core"));
        command
            .args(["run", "--task"])
            .arg(&self.task)
            .arg("--workflow")
            .arg(&self.workflow)
            .arg("--evidence")
            .arg(self.root.join("evidence"))
            .arg("--state")
            .arg(self.root.join("state"))
            .args([
                "--run-id",
                self.run_id,
                "--lease-ttl-ms",
                &self.lease_ttl_ms.to_string(),
                "--ollama",
                &self.ollama,
            ])
            .args(&self.extra);
        // Each run keeps its task ledger in its own Molly home. Otherwise every test that runs
        // the same fixture task binds it in the person's ~/.molly/task-ledgers, and the next
        // test, with a state root of its own, is refused with ledger_bound.
        if !self.env.iter().any(|(name, _)| name == "MOLLY_HOME") {
            command.env("MOLLY_HOME", self.root.join("molly-home"));
        }
        for (name, value) in &self.env {
            command.env(name, value);
        }
        command
    }

    pub fn spawn(&self) -> Child {
        self.command()
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn molly-core")
    }

    pub fn once(&self) -> (i32, Value) {
        let output = self.command().output().expect("molly-core runs");
        let document = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
            json!({"stdout": String::from_utf8_lossy(&output.stdout), "stderr": after_notice(&String::from_utf8_lossy(&output.stderr))})
        });
        (output.status.code().unwrap_or(-1), document)
    }

    pub fn state(&self) -> PathBuf {
        self.root.join("state").join(self.run_id)
    }

    fn lines(&self, file: &str) -> Vec<Value> {
        std::fs::read_to_string(self.state().join(file))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    pub fn journal(&self) -> Vec<Value> {
        self.lines("journal.jsonl")
    }

    /// A command that reads runs, such as `show` or `serve`, for the directories of this run.
    pub fn reader(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_molly-core"));
        command.args(args).arg("--state");
        command.arg(self.root.join("state")).arg("--evidence");
        command.arg(self.root.join("evidence"));
        command
    }

    /// What `molly-core show --json` does for this run.
    pub fn show(&self) -> std::process::Output {
        self.reader(&["show", self.run_id, "--json"])
            .output()
            .expect("molly-core show")
    }

    /// The run as `molly-core show --json` prints it.
    pub fn view(&self) -> Value {
        let output = self.show();
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
            panic!("{}", String::from_utf8_lossy(&output.stderr));
        })
    }

    /// The names of the events in the run's timeline.
    pub fn events(&self) -> Vec<String> {
        self.view()["timeline"]
            .as_array()
            .expect("timeline")
            .iter()
            .map(|line| line["event"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// Make the holder's lease read as expired now, without waiting out its TTL. Call it
    /// only once the holder can no longer renew: killed with SIGKILL or stopped with
    /// SIGSTOP. It backdates `renewed_at_ms` past the TTL, so the next process sees what
    /// it would see after the real wall-clock expiry. A real expiry is covered by
    /// `a_killed_holders_lease_expires_by_wall_clock_alone` and by the unit tests in molly-run.
    pub fn expire_lease(&self) {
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

    /// Wait out the lease by wall clock. Only for a test of real expiry, with a short TTL.
    pub fn wait_for_lease_expiry(&self) {
        let lease: Value = serde_json::from_slice(
            &std::fs::read(self.state().join("lease.json")).expect("lease.json"),
        )
        .expect("json");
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

pub fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// SIGKILL: no destructor, no cleanup, no lease release.
pub fn kill_9(child: &mut Child) {
    child.kill().expect("SIGKILL");
    let status = child.wait().expect("wait");
    assert!(
        status.code().is_none(),
        "the run ended on its own ({status}) before it was killed"
    );
}
