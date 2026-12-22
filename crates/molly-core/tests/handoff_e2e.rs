//! A hand-off from Merry, end to end, as `molly-core run --handoff --routing` runs it: the gate
//! check, then `molly_run::run_wired` with the route, the Tarpit baseline and delta, a patch from
//! the provider the route chose and the real `molly-core verify` as verifier (its commands run
//! with `PATH=/bin:/usr/bin`), and the run-result document and exit code the command prints.
//!
//! Two things differ from the command, and only these: the gate home is a temp folder
//! (`molly_gate::testing::TestGate`; the command always reads the gate home of the account that
//! runs it), and the provider is a fake in this process (`molly-core` builds the real ones).
//! Nothing calls a model or the network, and no state is written outside temp folders.
//!
//! The real verifier confirms a test only from `cargo test`, `vendor/bin/pest` or
//! `vendor/bin/phpunit`, and runs commands with `PATH=/bin:/usr/bin`, where none of them is.
//! So with it a passing candidate is `REVIEW_REQUIRED` (`test_run_unconfirmed`), and a failing
//! one is `FAIL`. The tests that need a `PASS` from the verifier use a stand-in that says
//! `PASS`, as the run loop's own tests do; everything else uses the real one.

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

const TEST: &str = "tests/greeting.sh";
const JUNIT_FAIL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites><testsuite name="Tests" tests="1">
<testcase name="it greets" file="tests/greeting.sh::it greets" assertions="0">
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
    files("<?php\n// Hello\n", "<?php\n// Bye\n")
}

/// A reply that changes both files and leaves the verification command failing.
fn wrong(n: usize) -> String {
    files(&format!("<?php\n// try {n}\n"), "<?php\n// Bye\n")
}

fn files(greeting: &str, farewell: &str) -> String {
    format!(
        "```json\n{}\n```\n",
        json!({"summary": "s", "files": [
            {"path": "app/Greeting.php", "content": greeting},
            {"path": "app/Farewell.php", "content": farewell},
        ]})
    )
}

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
    verifier: PathBuf,
}

impl Drop for Handoff {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Handoff {
    fn new(label: &str, workflow: &str) -> Self {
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
        std::fs::create_dir_all(repo.join("app")).expect("app");
        let root = root.canonicalize().expect("real path");
        let repo = root.join("repo");
        std::fs::write(
            repo.join(TEST),
            "#!/bin/sh\ngrep -q Hello app/Greeting.php\n",
        )
        .expect("test");
        std::fs::write(repo.join("app/Greeting.php"), "<?php\n").expect("greeting");
        std::fs::write(repo.join("app/Farewell.php"), "<?php\n").expect("farewell");
        let task = json!({
            "id": "greeting", "title": "Greet", "description": "Say hello and goodbye.",
            "repo": "repo", "symbols": [], "acceptance": ["the greeting test passes"],
            "authorized_files": ["app/Greeting.php", "app/Farewell.php"],
            "protected": [TEST],
            "verification": [{"cmd": ["/bin/sh", TEST], "timeout_s": 30}],
        });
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
            verifier: PathBuf::from(env!("CARGO_BIN_EXE_molly-core")),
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

    /// Verify with a stand-in that says `PASS` to every candidate.
    fn verifier_says_pass(&mut self) {
        let path = self.root.join("verifier.sh");
        std::fs::write(
            &path,
            "#!/bin/sh\nprintf '{\"outcome\": \"PASS\", \"blockers\": []}'\n",
        )
        .expect("verifier");
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .expect("mode");
        self.verifier = path;
    }

    fn patch(&self, reply: Result<String, ProviderError>) {
        self.script.patches.lock().expect("lock").push_back(reply);
    }

    fn review(&self, reply: String) {
        self.script.reviews.lock().expect("lock").push_back(reply);
    }

    fn options(&self, run_id: &str) -> Options {
        Options {
            task: self.task.clone(),
            workflow: self.workflow.clone(),
            evidence_root: self.root.join("evidence"),
            verifier: self.verifier.clone(),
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
        let resolve = move |pin: &Value, repo: &Path| gate.resolve_pin(pin, repo);
        let wiring = Wiring {
            handoff: Some(self.handoff_file.clone()),
            routing: Some(self.routing.clone()),
            providers: &fakes,
            allow_metered: false,
            resolve_pin: &resolve,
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
    let mut run = Handoff::new("pass", WORKFLOW);
    run.verifier_says_pass();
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
    // The repository itself is untouched.
    assert_eq!(
        std::fs::read_to_string(run.root.join("repo/app/Greeting.php")).expect("read"),
        "<?php\n"
    );
}

#[test]
fn the_real_verifier_runs_the_task_command_on_the_routed_candidate() {
    let run = Handoff::new("real-verifier", WORKFLOW);
    run.patch(Ok(fixed()));
    let (document, code) = run.run("e2e-real");
    assert_valid("run-result", &document);
    let verdict = run.evidence("e2e-real", "verify/attempt-1/verdict.json");
    // The command passed on the candidate; the verifier cannot read which tests a shell
    // script ran, so it asks a person.
    assert_eq!(verdict["outcome"], "REVIEW_REQUIRED", "{verdict}");
    assert!(
        verdict["blockers"][0]
            .as_str()
            .unwrap_or("")
            .starts_with("test_run_unconfirmed: /bin/sh tests/greeting.sh exited 0"),
        "{verdict}"
    );
    assert_eq!(code, 3, "{document}");
    assert_eq!(document["verdict"], "REVIEW_REQUIRED");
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
    let decision = run.gate.choose("tier", "opus").expect("choice");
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
    let mut run = Handoff::new("review-failed", WORKFLOW);
    run.verifier_says_pass();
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
    // The task key as the task file writes it: id, repo, revision (none).
    let dir = run
        .root
        .join("state/.task-leases")
        .join(molly_verify::sha256_hex(b"greeting\0repo\0"));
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

#[test]
fn the_command_refuses_a_routed_workflow_without_a_hand_off() {
    let run = Handoff::new("cli", WORKFLOW);
    let (code, output) = molly_core(&run, &[]);
    assert_eq!(code, 1, "{output}");
    assert!(output.contains("route_inputs_missing"), "{output}");
    let routing = run.routing.to_string_lossy().into_owned();
    let (code, output) = molly_core(&run, &["--routing", &routing]);
    assert_eq!(code, 2, "{output}");
    assert!(output.contains("give --handoff too"), "{output}");
    assert!(!run.root.join("molly-home").exists(), "nothing was created");
}
