//! A hand-off from Merry, end to end, as `molly-core run --handoff --routing` runs it: the gate
//! check, then `molly_run::run_wired` with the route, the Tarpit baseline and delta, a patch from
//! the provider the route chose and the real `molly-core verify` as verifier (its commands run
//! in the macOS sandbox, with `cargo test` on a small crate), and the run-result document and
//! exit code the command prints.
//!
//! Two things differ from the command, and only these: the gate home is a temp folder
//! (`molly_gate::testing::TestGate`; the command always reads the gate home of the account that
//! runs it), and the provider is a fake in this process (`molly-core` builds the real ones).
//! Nothing calls a model or the network, and no state is written outside temp folders.
//!
//! The verifier confirms a test only from `cargo test`, `vendor/bin/pest` or
//! `vendor/bin/phpunit`, so the task is a Rust crate whose locked test `cargo test` runs.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use jsonschema::{Retrieve, Uri};
use molly_gate::testing::TestGate;
use molly_provider::{Availability, Provider, ProviderError, ProviderKind, Reply, Request, Usage};
use molly_run::wiring::{Providers, Refused, Wiring};
use molly_run::workflow::Workflow;
use molly_run::{Options, RunError, run_wired};
use serde_json::{Value, json};

fn wave0(path: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/wave0")
        .join(path);
    serde_json::from_slice(&std::fs::read(&path).expect("contract file")).expect("JSON")
}

/// Serves the wave 0 schemas from disk by their `$id`; nothing is fetched.
struct Schemas;

impl Retrieve for Schemas {
    fn retrieve(
        &self,
        uri: &Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let prefix = "https://github.com/sifrious/molly/contracts/wave0/schemas/";
        let name = uri
            .as_str()
            .strip_prefix(prefix)
            .ok_or_else(|| format!("not a wave 0 schema: {uri}"))?;
        Ok(wave0(&format!("schemas/{name}")))
    }
}

fn assert_valid(schema: &str, document: &Value) {
    let validator = jsonschema::options()
        .with_retriever(Schemas)
        .build(&wave0(&format!("schemas/{schema}.schema.json")))
        .expect("schema compiles");
    let errors: Vec<String> = validator
        .iter_errors(document)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{schema}: {errors:?}\n{document}");
}

/// Every check clean, and these findings: a Tarpit review reply.
fn review(findings: &[Value]) -> String {
    let mut checks = serde_json::Map::new();
    for code in ["A", "B", "C", "D", "E", "F", "G"] {
        checks.insert(
            code.into(),
            json!({"status": "clean", "evidence": "Read every line."}),
        );
    }
    for finding in findings {
        let code = finding["code"].as_str().expect("code").to_owned();
        checks[&code] = json!({"status": "findings", "evidence": "See the finding."});
    }
    json!({"checks": checks, "findings": findings}).to_string()
}

/// A provider in this process: a request with a system message is a Tarpit review, any other
/// a patch request; each gets the next scripted answer.
struct Script {
    reviews: Mutex<VecDeque<String>>,
    patches: Mutex<VecDeque<Result<String, ProviderError>>>,
    sent: Mutex<Vec<Request>>,
}

impl Provider for Script {
    fn kind(&self) -> ProviderKind {
        ProviderKind::ClaudeCode
    }

    fn availability(&self, _model: &str) -> Availability {
        Availability::Ready
    }

    fn warm(&self, _model: &str, _keep_alive: Option<i64>) -> Result<(), ProviderError> {
        Ok(())
    }

    fn ask(&self, request: &Request) -> Result<Reply, ProviderError> {
        self.sent.lock().expect("lock").push(request.clone());
        let text = if request.system.is_some() {
            self.reviews
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or_else(|| review(&[]))
        } else {
            self.patches
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or(Err(ProviderError::Unavailable {
                    reason: "no scripted reply left".to_owned(),
                }))?
        };
        Ok(Reply {
            text,
            model: request.model.clone(),
            usage: Usage {
                input_tokens: Some(100),
                output_tokens: Some(20),
                cache_read_tokens: None,
                cache_write_tokens: None,
            },
            request_ms: 2,
            total_duration_ns: None,
            cost_usd: None,
            truncated: false,
        })
    }
}

struct Fakes(Arc<Script>);

impl Providers for Fakes {
    fn get(&self, _workflow: &Workflow, _kind: ProviderKind) -> Result<Arc<dyn Provider>, Refused> {
        Ok(self.0.clone())
    }
}

const TEST: &str = "tests/greeting.rs";
const JUNIT_FAIL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites><testsuite name="Tests" tests="1">
<testcase name="it greets" file="tests/greeting.rs::it greets" assertions="0">
<error type="Error" message="Class &quot;App\Greeting&quot; not found"/>
</testcase></testsuite></testsuites>"#;

const WORKFLOW: &str = r#"schema_version: workflow.v1
version: 1
name: handoff-e2e
runtime: { execution: native-rust, inference: claude, providers: [claude-code], durable: false }
workspace: { isolation: required, protect_tests: true, freeze_base_revision: true }
retrieval: { strategy: lexical, max_context_tokens: 4096, require_provenance: true }
stages:
  - { id: inspect, uses: graph.retrieve }
  - id: baseline
    uses: tarpit.baseline
    model: claude-sonnet-5-5
    profile: { model_source: stage, tools: [], write_paths: [], token_cap: null, output_schema: tarpit.review.v1 }
  - id: route
    uses: route.select
    profile: { model_source: none, tools: [], write_paths: [], token_cap: null, output_schema: none }
  - id: implement
    uses: agent.patch
    max_attempts: 1
    retry_to: route
    profile: { model_source: route, tools: [], write_paths: [authorized_files], token_cap: null, output_schema: molly.multi_patch.v1 }
  - { id: verify, uses: verification.independent }
  - id: repair
    uses: agent.repair
    when: verification.failed
    retry_to: verify
    max_attempts: 2
    profile: { model_source: route, tools: [], write_paths: [authorized_files], token_cap: null, output_schema: molly.multi_patch.v1 }
  - id: critique
    uses: tarpit.delta
    model: claude-sonnet-5-5
    retry_to: route
    profile: { model_source: stage, tools: [], write_paths: [], token_cap: null, output_schema: tarpit.review.v1 }
  - { id: conclude, uses: evidence.finalize, requires: verification.passed }
supervision: { mode: exception_only, report: [blocked, budget_exhausted, completed] }
"#;

/// The reply that makes the verification command pass: both authorized files changed.
fn fixed() -> String {
    files(
        "pub mod bye;\n\npub fn hello() -> &'static str {\n    \"Hello\"\n}\n",
        BYE,
    )
}

const BYE: &str = "pub fn bye() -> &'static str {\n    \"Bye\"\n}\n";

/// A reply that changes both files and leaves the verification command failing.
fn wrong(n: usize) -> String {
    files(
        &format!("pub mod bye;\n\npub fn hello() -> &'static str {{\n    \"try {n}\"\n}}\n"),
        BYE,
    )
}

fn files(greeting: &str, farewell: &str) -> String {
    format!(
        "```json\n{}\n```\n",
        json!({"summary": "s", "files": [
            {"path": "src/lib.rs", "content": greeting},
            {"path": "src/bye.rs", "content": farewell},
        ]})
    )
}

const LIB: &str = "pub fn hello() -> &'static str {\n    \"\"\n}\n";

/// A two-file task whose protected test a person locked, the hand-off Merry would write for it,
/// and everything a run needs, in a temp folder.
struct Handoff {
    root: PathBuf,
    task: PathBuf,
    handoff: Value,
    handoff_file: PathBuf,
    routing: PathBuf,
    workflow: PathBuf,
    gate: TestGate,
    script: Arc<Script>,
}

impl Drop for Handoff {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// How the task's repository is given to the run.
#[derive(Clone, Copy, PartialEq)]
enum Repo {
    /// A folder with no git: the run copies it.
    Plain,
    /// A git repository whose commit the task names as `revision`.
    Committed,
    /// As `Committed`, but the commit holds a weak test and the work tree the strong test the
    /// person locked.
    WeakTestCommitted,
}

const STRONG_TEST: &str =
    "#[test]\nfn it_greets() {\n    assert_eq!(greeting::hello(), \"Hello\");\n}\n";

/// Run git in `dir` with no user or system configuration.
fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = std::process::Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

impl Handoff {
    fn new(label: &str, workflow: &str) -> Self {
        Self::with_repo(label, workflow, Repo::Plain)
    }

    fn with_repo(label: &str, workflow: &str, given: Repo) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "molly-handoff-e2e-{label}-{}-{nanos}",
            std::process::id()
        ));
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join("tests")).expect("tests");
        std::fs::create_dir_all(repo.join("src")).expect("src");
        let root = root.canonicalize().expect("real path");
        let repo = root.join("repo");
        let committed_test = if given == Repo::WeakTestCommitted {
            "#[test]\nfn it_greets() {}\n"
        } else {
            STRONG_TEST
        };
        std::fs::write(repo.join(TEST), committed_test).expect("test");
        std::fs::write(
            repo.join("Cargo.toml"),
            "[package]\nname = \"greeting\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .expect("manifest");
        std::fs::write(repo.join("src/lib.rs"), LIB).expect("lib");
        std::fs::write(repo.join("src/bye.rs"), "").expect("bye");
        let revision = if given == Repo::Plain {
            None
        } else {
            git(&repo, &["init", "-q"]);
            git(&repo, &["add", "-A"]);
            let tree = String::from_utf8(git(&repo, &["write-tree"])).expect("tree");
            let commit = git(&repo, &["commit-tree", tree.trim(), "-m", "base"]);
            let id = String::from_utf8(commit).expect("id");
            git(&repo, &["update-ref", "HEAD", id.trim()]);
            // The person locks the strong test, which the work tree now holds.
            std::fs::write(repo.join(TEST), STRONG_TEST).expect("test");
            Some(id.trim().to_owned())
        };
        let mut task = json!({
            "id": "greeting", "title": "Greet", "description": "Say hello and goodbye.",
            "repo": "repo", "symbols": [], "acceptance": ["the greeting test passes"],
            "authorized_files": ["src/lib.rs", "src/bye.rs"],
            "protected": [TEST],
            "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 300}],
        });
        if let Some(revision) = revision {
            task["revision"] = json!(revision);
        }
        let task_file = root.join("task.json");
        std::fs::write(&task_file, task.to_string()).expect("task");
        let red = root.join("red.sh");
        std::fs::write(
            &red,
            format!("#!/bin/sh\ncat > \"$1\" <<'XML'\n{JUNIT_FAIL}\nXML\nexit 1\n"),
        )
        .expect("red");
        let gate = TestGate::at(root.join("gate"));
        let lock = gate
            .lock(
                &task_file,
                TEST,
                vec![
                    "/bin/sh".into(),
                    red.to_string_lossy().into_owned(),
                    "{junit}".into(),
                ],
            )
            .expect("a person locks the test");
        let mut handoff = wave0("fixtures/handoff/minimal.json");
        handoff["mapping"]["native_files"] = task["authorized_files"].clone();
        handoff["test_lock"] = lock;
        handoff["task"] = task;
        let handoff_file = root.join("handoff.json");
        std::fs::write(&handoff_file, handoff.to_string()).expect("handoff");
        let routing = root.join("routing.json");
        std::fs::write(
            &routing,
            wave0("fixtures/routing-config/minimal.json").to_string(),
        )
        .expect("routing");
        let workflow_file = root.join("workflow.yaml");
        std::fs::write(&workflow_file, workflow).expect("workflow");
        Self {
            task: task_file,
            handoff,
            handoff_file,
            routing,
            workflow: workflow_file,
            gate,
            script: Arc::new(Script {
                reviews: Mutex::new(VecDeque::new()),
                patches: Mutex::new(VecDeque::new()),
                sent: Mutex::new(Vec::new()),
            }),
            root,
        }
    }

    fn patch(&self, reply: Result<String, ProviderError>) {
        self.script.patches.lock().expect("lock").push_back(reply);
    }

    fn review(&self, reply: String) {
        self.script.reviews.lock().expect("lock").push_back(reply);
    }

    fn options(&self, run_id: &str) -> Options {
        Options {
            consent: None,
            task: self.task.clone(),
            workflow: self.workflow.clone(),
            evidence_root: self.root.join("evidence"),
            verifier: PathBuf::from(env!("CARGO_BIN_EXE_molly-core")),
            ollama_url: "http://127.0.0.1:9".to_owned(),
            state_root: self.root.join("state"),
            run_id: Some(run_id.to_owned()),
            lease_ttl_ms: 30_000,
            tracker: None,
        }
    }

    /// What `molly-core run --handoff --routing` prints and exits with.
    fn run(&self, run_id: &str) -> (Value, u8) {
        if let Err(refusal) = self.gate.check_handoff(&self.handoff, &self.task) {
            return (refusal.to_json(), 6);
        }
        let fakes = Fakes(self.script.clone());
        let gate = &self.gate;
        let resolve = move |pin: &Value, repo: &Path, task: &str| gate.resolve_pin(pin, repo, task);
        let wiring = Wiring {
            handoff: Some(self.handoff_file.clone()),
            routing: Some(self.routing.clone()),
            providers: &fakes,
            allow_metered: false,
            allow_list: molly_provider::AllowList::default(),
            resolve_pin: &resolve,
            ledger_index: None,
            loop_gate: None,
        };
        match run_wired(&self.options(run_id), None, &wiring) {
            Ok(summary) => molly_run::result::run_result(&summary),
            Err(RunError::Lease(error)) => molly_run::result::lease_refusal(&error),
            // molly-core prints the error and exits 1: nothing ran.
            Err(error) => (json!({"error": error.to_string()}), 1),
        }
    }

    fn evidence(&self, run_id: &str, file: &str) -> Value {
        let path = self.root.join("evidence").join(run_id).join(file);
        serde_json::from_slice(&std::fs::read(&path).unwrap_or_else(|error| {
            panic!("{}: {error}", path.display());
        }))
        .expect("json")
    }

    fn patches_sent(&self) -> usize {
        self.script
            .sent
            .lock()
            .expect("lock")
            .iter()
            .filter(|request| request.system.is_none())
            .count()
    }
}

#[test]
fn a_hand_off_runs_to_a_pass_and_every_document_meets_its_contract() {
    let run = Handoff::new("pass", WORKFLOW);
    assert_valid("handoff", &run.handoff);
    run.patch(Ok(fixed()));
    let (document, code) = run.run("e2e-pass");
    assert_eq!(code, 0, "{document}");
    assert_eq!(document["verdict"], "PASS");
    assert_valid("run-result", &document);

    let route = run.evidence("e2e-pass", "route-1.json");
    assert_valid("route", &route);
    assert_eq!(route["decision"]["tier"], "sonnet");
    let attempts = run.evidence("e2e-pass", "attempts.json");
    for record in attempts["attempts"].as_array().expect("records") {
        assert_valid("attempt", record);
    }
    assert_eq!(attempts["attempts"][0]["verdict"], "PASS");
    assert_eq!(attempts["attempts"][0]["provider"], "claude-code");
    assert_eq!(
        attempts["attempts"][0]["route_sha256"],
        route_sha256(&run, "e2e-pass")
    );
    // The Tarpit receipts: no wave 0 schema covers them yet (open issue in revision 4).
    assert_eq!(
        run.evidence("e2e-pass", "tarpit-baseline.json")["schema_version"],
        "tarpit-baseline.v1"
    );
    assert_eq!(
        run.evidence("e2e-pass", "tarpit-delta-1.json")["outcome"],
        "no_new_accidental"
    );
    // The real verifier ran the locked test on the candidate and confirmed it.
    let verdict = run.evidence("e2e-pass", "verify/attempt-1/verdict.json");
    assert_eq!(verdict["outcome"], "PASS", "{verdict}");
    // Merry's `Lifecycle` judges stage 11 from the run's own `verdict.json`.
    let judged = run.evidence("e2e-pass", "verdict.json");
    assert_eq!(
        (judged["outcome"].as_str(), judged["verifier"].as_str()),
        (Some("PASS"), Some("molly-verify"))
    );
    // The repository itself is untouched.
    assert_eq!(
        std::fs::read_to_string(run.root.join("repo/src/lib.rs")).expect("read"),
        LIB
    );
}

fn route_sha256(run: &Handoff, run_id: &str) -> String {
    let bytes =
        std::fs::read(run.root.join("evidence").join(run_id).join("route-1.json")).expect("route");
    molly_verify::sha256_hex(&bytes)
}

#[test]
fn a_hand_off_whose_lock_is_not_on_record_is_refused_with_exit_6() {
    let mut run = Handoff::new("gate", WORKFLOW);
    run.handoff["test_lock"]["decision_id"] = json!("dec-made-up");
    run.patch(Ok(fixed()));
    let (document, code) = run.run("e2e-gate");
    assert_eq!(code, 6, "{document}");
    assert_valid("run-result", &document);
    assert_eq!(run.patches_sent(), 0);
    assert!(
        !run.root.join("state/e2e-gate").exists(),
        "no state was written"
    );
}

#[test]
fn a_workflow_the_loop_cannot_run_is_exit_1_before_any_request() {
    let workflow = WORKFLOW.replacen("tools: [], write_paths: [], token_cap: null, output_schema: tarpit.review.v1 }\n  - { id: conclude", "tools: [Read], write_paths: [], token_cap: null, output_schema: tarpit.review.v1 }\n  - { id: conclude", 1);
    assert_ne!(workflow, WORKFLOW);
    let run = Handoff::new("unsupported", &workflow);
    run.patch(Ok(fixed()));
    let (document, code) = run.run("e2e-unsupported");
    assert_eq!(code, 1, "{document}");
    assert!(
        document["error"]
            .as_str()
            .unwrap_or("")
            .contains("profile_not_wired:critique"),
        "{document}"
    );
    assert!(run.script.sent.lock().expect("lock").is_empty());
}

#[test]
fn a_task_whose_budget_is_spent_stops_with_exit_5() {
    let run = Handoff::new("budget", WORKFLOW);
    for n in 0..3 {
        run.patch(Ok(wrong(n)));
    }
    let (first, code) = run.run("e2e-budget-a");
    assert_eq!(code, 1, "three failed attempts: {first}");
    assert_valid("run-result", &first);
    let (document, code) = run.run("e2e-budget-b");
    assert_eq!(code, 5, "{document}");
    assert_valid("run-result", &document);
    let reason = document["stop"]["reason"].as_str().unwrap_or("");
    assert!(
        matches!(
            reason,
            "task_attempts_exhausted" | "fingerprint_attempts_exhausted"
        ),
        "{document}"
    );
    assert_eq!(run.patches_sent(), 3, "the second run sent nothing");
}

#[test]
fn a_failed_opus_attempt_stops_with_escalation_exhausted() {
    let mut run = Handoff::new("escalation", WORKFLOW);
    let decision = run.gate.pin(&run.task, "opus").expect("pin");
    run.handoff["pinned_tier"] = json!({
        "tier": "opus", "pinned_by": "Mary", "decision_id": decision,
        "reason": "A person pinned Opus."
    });
    std::fs::write(&run.handoff_file, run.handoff.to_string()).expect("handoff");
    run.patch(Ok(wrong(0)));
    let (document, code) = run.run("e2e-escalation");
    assert_eq!(code, 5, "{document}");
    assert_valid("run-result", &document);
    assert_eq!(document["stop"]["reason"], "escalation_exhausted");
    assert_eq!(
        run.evidence("e2e-escalation", "route-1.json")["decision"]["tier"],
        "opus"
    );
    assert_eq!(run.patches_sent(), 1);
}

#[test]
fn a_delta_review_that_fails_is_not_a_pass() {
    let run = Handoff::new("review-failed", WORKFLOW);
    run.patch(Ok(fixed()));
    run.review(review(&[]));
    run.review(review(&[]));
    run.review("not json".to_owned());
    let (document, code) = run.run("e2e-review-failed");
    assert_eq!(code, 3, "{document}");
    assert_eq!(document["verdict"], "NOT_RUN");
    assert_valid("run-result", &document);
    assert_eq!(
        run.evidence("e2e-review-failed", "tarpit-delta-1.json")["outcome"],
        "review_failed"
    );
}

#[test]
fn replies_that_are_not_replies_are_invalid_output_and_never_pass() {
    let run = Handoff::new("invalid", WORKFLOW);
    for _ in 0..3 {
        run.patch(Err(ProviderError::Invalid {
            detail: "the reply is not JSON".to_owned(),
        }));
    }
    let (document, code) = run.run("e2e-invalid");
    assert_ne!(code, 0, "{document}");
    assert_ne!(document["verdict"], "PASS");
    assert_valid("run-result", &document);
    let attempts = run.evidence("e2e-invalid", "attempts.json");
    let records = attempts["attempts"].as_array().expect("records");
    assert!(!records.is_empty());
    for record in records {
        assert_valid("attempt", record);
        assert_eq!(record["outcome"], "invalid_output", "{record}");
    }
}

#[test]
fn a_task_another_run_holds_is_exit_4() {
    let run = Handoff::new("lease", WORKFLOW);
    run.patch(Ok(fixed()));
    // The task key: id, the repository's real path, revision (none).
    let repo = std::fs::canonicalize(run.root.join("repo")).expect("repo");
    let dir = run
        .root
        .join("state/.task-leases")
        .join(molly_verify::sha256_hex(
            format!("greeting\0{}\0", repo.display()).as_bytes(),
        ));
    std::fs::create_dir_all(&dir).expect("dir");
    let (held, _) = molly_run::durable::Lease::acquire(&dir, "another-run", 60_000).expect("lease");
    let (document, code) = run.run("e2e-lease");
    assert_eq!(code, 4, "{document}");
    assert!(document["error"].is_string(), "{document}");
    assert_eq!(run.patches_sent(), 0);
    held.release().expect("release");
}

/// `molly-core run` itself, with the Molly home in the temp folder so no settings of the
/// account are read.
fn molly_core(run: &Handoff, extra: &[&str]) -> (i32, String) {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .arg("run")
        .arg("--task")
        .arg(&run.task)
        .arg("--workflow")
        .arg(&run.workflow)
        .arg("--evidence")
        .arg(run.root.join("evidence"))
        .arg("--state")
        .arg(run.root.join("state"))
        .args(["--ollama", "http://127.0.0.1:9", "--run-id", "e2e-cli"])
        .args(extra)
        .env("MOLLY_HOME", run.root.join("molly-home"))
        .output()
        .expect("molly-core");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr),
    )
}

/// The reviewer's probe: a fresh `--state` gave a task a fresh budget. With a Molly home, the
/// first run binds the task to its state root, and a run with another one is refused before
/// anything else; without a Molly home nothing is created and nothing is bound.
#[test]
fn a_task_keeps_its_attempts_in_the_state_root_it_started_in() {
    let run = Handoff::new("bound", WORKFLOW);
    let home = run.root.join("molly-home");
    let in_state = |state: &str| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .arg("run")
            .arg("--task")
            .arg(&run.task)
            .arg("--workflow")
            .arg(&run.workflow)
            .arg("--evidence")
            .arg(run.root.join("evidence"))
            .arg("--state")
            .arg(run.root.join(state))
            .args(["--ollama", "http://127.0.0.1:9", "--run-id", "e2e-bound"])
            .env("MOLLY_HOME", &home)
            .output()
            .expect("molly-core");
        String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr)
    };
    let output = in_state("state-a");
    assert!(output.contains("route_inputs_missing"), "{output}");
    assert!(!home.exists(), "no Molly home is created");

    std::fs::create_dir_all(&home).expect("home");
    let output = in_state("state-a");
    assert!(output.contains("route_inputs_missing"), "{output}");
    let output = in_state("state-b");
    assert!(output.contains("ledger_bound"), "{output}");
    assert!(output.contains("state-a"), "{output}");
    let output = in_state("state-a");
    assert!(!output.contains("ledger_bound"), "{output}");
}

#[test]
fn the_command_refuses_a_routed_workflow_without_a_hand_off() {
    let run = Handoff::new("cli", WORKFLOW);
    let (code, output) = molly_core(&run, &[]);
    assert_eq!(code, 1, "{output}");
    assert!(output.contains("route_inputs_missing"), "{output}");
    // Without a hand-off the command says that no gate ran.
    assert!(output.contains("no gate ran"), "{output}");
    let routing = run.routing.to_string_lossy().into_owned();
    let (code, output) = molly_core(&run, &["--routing", &routing]);
    assert_eq!(code, 2, "{output}");
    assert!(output.contains("give --handoff too"), "{output}");
    assert!(!run.root.join("molly-home").exists(), "nothing was created");
}

/// A task with a `revision` runs on the commit, so the commit must hold the test the person
/// locked. A weak test in the commit and the strong one locked in the work tree is refused
/// before any request; without the check, a wrong candidate passed the weak test.
#[test]
fn a_revision_whose_test_is_not_the_locked_one_is_refused() {
    let run = Handoff::with_repo("weak-commit", WORKFLOW, Repo::WeakTestCommitted);
    run.patch(Ok(wrong(1)));
    let (document, code) = run.run("e2e-weak");
    assert_eq!(code, 6, "{document}");
    assert_eq!(document["code"], "APPROVAL_DIGEST_MISMATCH", "{document}");
    assert!(
        document["message"]
            .as_str()
            .unwrap_or("")
            .contains("is not the locked test"),
        "{document}"
    );
    assert_eq!(run.patches_sent(), 0);
}

/// The verdict a run writes is what `molly-gate approve --verdict --evidence` reads: a person applies the
/// run's candidate.diff to the work tree and approves it against that verdict. Anything else in
/// an authorized file is refused.
#[test]
fn a_real_runs_verdict_approves_exactly_the_change_it_verified() {
    let run = Handoff::with_repo("approve", WORKFLOW, Repo::Committed);
    run.patch(Ok(fixed()));
    let (document, code) = run.run("e2e-approve");
    assert_eq!(code, 0, "{document}");
    let evidence = run.root.join("evidence/e2e-approve");
    let repo = run.root.join("repo");
    git(
        &repo,
        &["apply", &evidence.join("candidate.diff").to_string_lossy()],
    );
    let root = run.root.join("evidence");
    run.gate
        .approve(&run.task, "e2e-approve", Some(&root))
        .expect("the run's own PASS approves the change it verified");

    std::fs::write(repo.join("src/bye.rs"), format!("{BYE}// more\n")).expect("edit");
    let refused = run
        .gate
        .approve(&run.task, "e2e-approve", Some(&root))
        .expect_err("a change the run did not verify");
    assert!(refused.starts_with("APPROVAL_DIGEST_MISMATCH"), "{refused}");
}

/// `mapping.confirmed_by: "person"` routes to Opus. The gate takes it only with a person's
/// confirmation of these native files for this task in the decisions log.
#[test]
fn a_person_mapping_needs_the_persons_confirmation_on_record() {
    let mut run = Handoff::new("mapping", WORKFLOW);
    run.handoff["mapping"]["confirmed_by"] = json!("person");
    run.handoff["mapping"]["person"] = json!("Mary");
    std::fs::write(&run.handoff_file, run.handoff.to_string()).expect("handoff");
    let (document, code) = run.run("e2e-mapping-claimed");
    assert_eq!(code, 6, "{document}");
    assert_eq!(document["code"], "HUMAN_APPROVAL_REQUIRED", "{document}");
    assert_eq!(run.patches_sent(), 0);

    run.gate.confirm_mapping(&run.task).expect("confirmed");
    run.patch(Ok(fixed()));
    let (document, code) = run.run("e2e-mapping");
    assert_eq!(code, 0, "{document}");
    assert_eq!(
        run.evidence("e2e-mapping", "route-1.json")["decision"]["rule"],
        "opus.person_mapping"
    );
}

/// With the two Opus rules off, a change whose mapping a person confirmed gets every attempt of
/// the task. With them on, the first attempt runs on Opus and its failure ends the run
/// (`a_failed_opus_attempt_stops_with_escalation_exhausted`).
#[test]
fn a_person_mapping_with_its_opus_rules_off_gets_three_attempts() {
    let mut run = Handoff::new("three-tries", WORKFLOW);
    run.handoff["change"]["verdict"] = json!("diverged");
    run.handoff["mapping"]["confirmed_by"] = json!("person");
    run.handoff["mapping"]["person"] = json!("Mary");
    std::fs::write(&run.handoff_file, run.handoff.to_string()).expect("handoff");
    run.gate.confirm_mapping(&run.task).expect("confirmed");
    for n in 0..3 {
        run.patch(Ok(wrong(n)));
    }
    let mut routing = wave0("fixtures/routing-config/minimal.json");
    routing["opus"]["on_diverged"] = json!(false);
    routing["opus"]["on_person_mapping"] = json!(false);
    std::fs::write(&run.routing, routing.to_string()).expect("routing");
    let (document, code) = run.run("e2e-three");
    assert_eq!(code, 1, "{document}");
    assert_valid("run-result", &document);
    assert_eq!(run.patches_sent(), 3);
    assert_eq!(
        run.evidence("e2e-three", "route-1.json")["decision"]["rule"],
        "sonnet.default"
    );
}
