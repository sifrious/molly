//! MOLLY-FLOW (MME-9524): the loader's mandatory policy, run pinning, the engine's
//! safeguards, and durable resume.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use molly_run::flow::contract::LeaseRejection;
use molly_run::flow::store::{CRITERIA_FILE, PINNED_FILE, STATE_FILE, WORKFLOW_FILE, write_atomic};
use molly_run::flow::{
    ApprovalDecision, Condition, FlowEngine, FlowError, FlowStore, LeaseContract, ReconcileAction,
    RunReport, RunStatus, StageExecutor, StageKind, StageOutcome, StageReport, StageRequest,
    StageStatus, TraceEvent, WorkflowRunRecord, load_flow,
};
use molly_verify::sha256_hex;
use serde_json::Value;

const CRITERIA: &[u8] = br#"{"acceptance":["add returns the sum of its arguments"]}"#;

/// A code-changing workflow with an explicit RED check and a one-repair loop.
const REPAIR: &str = r#"version: 1
name: custom-repair
runtime: { execution: native-rust, inference: local-only, durable: true }
workspace: { isolation: required, protect_tests: true, freeze_base_revision: true }
retrieval: { strategy: lexical, max_context_tokens: 4096, require_provenance: true }
stages:
  - { id: inspect, uses: graph.retrieve }
  - { id: reproduce, uses: verification.red }
  - { id: implement, uses: agent.patch, model: "qwen2.5-coder:7b" }
  - { id: verify, uses: verification.independent }
  - { id: repair, uses: agent.repair, when: verification.failed, retry_to: verify, max_attempts: 1 }
  - { id: conclude, uses: evidence.finalize, requires: verification.passed }
supervision: { mode: exception_only, report: [blocked, budget_exhausted, completed] }
"#;

/// A workflow that changes nothing, with a branch on the plan's failure.
const BRANCH: &str = r#"version: 1
name: custom-branch
runtime: { execution: native-rust, inference: local-only, durable: true }
workspace: { isolation: required, protect_tests: true, freeze_base_revision: true }
retrieval: { strategy: hybrid, max_context_tokens: 4096, require_provenance: true }
stages:
  - { id: inspect, uses: graph.retrieve }
  - { id: plan, uses: agent.plan, model: "qwen2.5-coder:7b" }
  - { id: fallback, uses: agent.research, model: "qwen2.5-coder:7b", when: stage.plan.failed }
  - { id: verify, uses: verification.independent }
  - { id: conclude, uses: evidence.finalize, requires: verification.passed }
supervision: { mode: exception_only }
"#;

/// Replace `from` with `to`, and fail when `from` is not there, so a test never checks an
/// unchanged workflow by accident.
fn with(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "{from:?} is not in the workflow");
    text.replacen(from, to, 1)
}

fn m1_workflow() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1/workflow.yaml");
    std::fs::read_to_string(path).expect("the Milestone 1 workflow")
}

fn refused(text: &str) -> FlowError {
    load_flow(text.as_bytes()).expect_err("the workflow must be refused")
}

fn policy_message(text: &str) -> String {
    match refused(text) {
        FlowError::Policy(message) => message,
        other => panic!("expected a policy error, got {other:?}"),
    }
}

fn ids(flow: &molly_run::flow::Flow) -> Vec<&str> {
    flow.stages.iter().map(|stage| stage.id.as_str()).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Call {
    stage_id: String,
    effect_id: String,
    reconciling: bool,
}

/// An executor that answers from a script: queued reports per stage, then the success
/// report of each stage kind. It can stop the process in the middle of one effect.
#[derive(Default)]
struct Script {
    queued: HashMap<String, VecDeque<StageReport>>,
    calls: Vec<Call>,
    crash_at: Option<String>,
}

impl Script {
    fn then(mut self, stage_id: &str, report: StageReport) -> Self {
        self.queued
            .entry(stage_id.to_owned())
            .or_default()
            .push_back(report);
        self
    }

    fn crash_at(mut self, effect_id: &str) -> Self {
        self.crash_at = Some(effect_id.to_owned());
        self
    }

    fn called(&self) -> Vec<&str> {
        self.calls
            .iter()
            .map(|call| call.stage_id.as_str())
            .collect()
    }
}

fn success(kind: StageKind) -> StageReport {
    match kind {
        StageKind::TestsMaterialize | StageKind::VerificationRed => {
            StageReport::red_confirmed("red-evidence")
        }
        StageKind::VerificationIndependent => StageReport::verified_green("green-verdict"),
        StageKind::AgentPatch | StageKind::AgentRepair => {
            StageReport::passed().with_diff("diff").with_tokens(100)
        }
        StageKind::AgentPlan | StageKind::AgentResearch | StageKind::AgentReview => {
            StageReport::passed().with_tokens(50)
        }
        StageKind::GraphRetrieve | StageKind::EvidenceFinalize => StageReport::passed(),
    }
}

impl StageExecutor for Script {
    fn execute(&mut self, request: &StageRequest<'_>) -> StageReport {
        self.calls.push(Call {
            stage_id: request.stage_id.to_owned(),
            effect_id: request.effect_id.to_owned(),
            reconciling: request.reconciling,
        });
        if self.crash_at.as_deref() == Some(request.effect_id) {
            self.crash_at = None;
            panic!("simulated crash during {}", request.effect_id);
        }
        self.queued
            .get_mut(request.stage_id)
            .and_then(VecDeque::pop_front)
            .unwrap_or_else(|| success(request.kind))
    }
}

struct Harness {
    root: PathBuf,
    store: FlowStore,
}

impl Harness {
    fn new(label: &str) -> Self {
        let root = molly_verify::scratch_dir(label);
        Self {
            store: FlowStore::new(&root),
            root,
        }
    }

    fn create(&self, run_id: &str, yaml: &str) -> WorkflowRunRecord {
        self.store
            .create_run_from_bytes(run_id, "task-1", yaml.as_bytes(), CRITERIA)
            .expect("the run is created")
    }

    fn engine(&self) -> FlowEngine<'_> {
        FlowEngine::new(&self.store, "test-holder")
    }

    fn run(&self, run_id: &str, yaml: &str, script: &mut Script) -> RunReport {
        self.create(run_id, yaml);
        self.engine().run(run_id, script).expect("the engine runs")
    }

    fn dir(&self, run_id: &str) -> PathBuf {
        self.root.join(run_id)
    }

    fn state(&self, run_id: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir(run_id).join(STATE_FILE)).expect("state"))
            .expect("state json")
    }

    fn write_state(&self, run_id: &str, state: &Value) {
        std::fs::write(
            self.dir(run_id).join(STATE_FILE),
            serde_json::to_vec_pretty(state).expect("encode"),
        )
        .expect("write state");
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn statuses(report: &RunReport) -> Vec<(String, StageStatus)> {
    report
        .record
        .stages
        .iter()
        .map(|attempt| (attempt.effect_id.clone(), attempt.status))
        .collect()
}

// Loading and the mandatory policy.

#[test]
fn the_milestone_1_workflow_loads_unchanged_with_an_engine_red_gate() {
    let text = m1_workflow();
    let flow = load_flow(text.as_bytes()).expect("the Milestone 1 workflow loads");

    assert!(molly_run::load_workflow(text.as_bytes()).is_ok());
    assert_eq!(flow.definition.name, "m1-bug-repair");
    assert_eq!(flow.definition.policy_version, "molly-policy-v1");
    assert!(flow.mutating);
    assert!(flow.implicit_red_gate);
    assert_eq!(
        ids(&flow),
        [
            "inspect",
            "red.gate",
            "implement",
            "verify",
            "repair",
            "conclude"
        ]
    );
    let gate = flow.stage("red.gate").expect("the RED gate");
    assert_eq!(gate.kind, StageKind::VerificationRed);
    assert!(gate.implicit);
    assert_eq!(
        flow.stage("implement").map(|stage| stage.max_attempts),
        Some(2)
    );
    assert_eq!(
        flow.stage("repair").map(|stage| stage.when.clone()),
        Some(Condition::VerificationFailed)
    );
    assert_eq!(
        flow.model_for(flow.index_of("repair").expect("repair")),
        Some("nemotron-3.5-super:120b-a12b-nvfp4")
    );
}

fn workflow_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read fixtures").flatten() {
        let path = entry.path();
        if path.is_dir() {
            workflow_files(&path, found);
        } else if path.file_name().is_some_and(|name| name == "workflow.yaml") {
            found.push(path);
        }
    }
}

/// Every workflow file in the fixtures that the Milestone 1 loader accepts loads here too.
#[test]
fn every_workflow_the_milestone_1_loader_accepts_loads_here() {
    let mut found = Vec::new();
    workflow_files(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures"),
        &mut found,
    );
    let accepted: Vec<&PathBuf> = found
        .iter()
        .filter(|path| molly_run::load_workflow(&std::fs::read(path).expect("read")).is_ok())
        .collect();

    assert!(accepted.len() >= 5, "found {found:?}");
    for path in accepted {
        let bytes = std::fs::read(path).expect("read");
        if let Err(error) = load_flow(&bytes) {
            panic!("{} no longer loads: {error}", path.display());
        }
    }
}

#[test]
fn unknown_keys_are_refused_at_every_level() {
    let cases = [
        format!("{REPAIR}skip_verification: true\n"),
        with(
            REPAIR,
            "{ id: inspect, uses: graph.retrieve }",
            "{ id: inspect, uses: graph.retrieve, bypass: true }",
        ),
        with(REPAIR, "durable: true }", "durable: true, gpu: remote }"),
        with(
            REPAIR,
            "freeze_base_revision: true }",
            "freeze_base_revision: true, allow_writes: everywhere }",
        ),
        with(
            REPAIR,
            "stages:\n",
            "budgets: { max_tokens: 10, max_cost_usd: 5 }\nstages:\n",
        ),
        with(
            REPAIR,
            "report: [blocked",
            "auto_approve: true, report: [blocked",
        ),
    ];
    for (index, text) in cases.iter().enumerate() {
        assert!(
            matches!(refused(text), FlowError::Parse(_)),
            "case {index} should not parse"
        );
    }
}

#[test]
fn unknown_stage_types_and_escalations_are_refused() {
    assert!(
        policy_message(&with(REPAIR, "uses: graph.retrieve", "uses: shell.exec"))
            .contains("unknown stage type shell.exec")
    );
    assert!(matches!(
        refused(&with(
            REPAIR,
            "max_attempts: 1 }",
            "max_attempts: 1, escalation: ignore }"
        )),
        FlowError::Parse(_)
    ));
}

#[test]
fn a_workflow_without_independent_verification_is_refused() {
    let text = with(
        REPAIR,
        "  - { id: verify, uses: verification.independent }\n",
        "",
    );

    assert!(policy_message(&text).contains("verification.independent"));
}

#[test]
fn independent_verification_cannot_be_skipped_with_when() {
    for condition in ["diff.non_empty", "red.meaningful", "stage.implement.passed"] {
        let text = with(
            REPAIR,
            "{ id: verify, uses: verification.independent }",
            &format!("{{ id: verify, uses: verification.independent, when: {condition} }}"),
        );

        assert!(
            policy_message(&text).contains("cannot be skipped"),
            "{condition}"
        );
    }
    let always = with(
        REPAIR,
        "{ id: verify, uses: verification.independent }",
        "{ id: verify, uses: verification.independent, when: always }",
    );
    assert!(load_flow(always.as_bytes()).is_ok());
}

#[test]
fn finalizing_without_verification_passed_is_refused() {
    for requires in [
        "{ id: conclude, uses: evidence.finalize }",
        "{ id: conclude, uses: evidence.finalize, requires: red.meaningful }",
        "{ id: conclude, uses: evidence.finalize, requires: [diff.non_empty] }",
    ] {
        let text = with(
            REPAIR,
            "{ id: conclude, uses: evidence.finalize, requires: verification.passed }",
            requires,
        );

        assert!(
            policy_message(&text).contains("verification.passed"),
            "{requires}"
        );
    }
    let skipped = with(
        REPAIR,
        "requires: verification.passed }",
        "requires: verification.passed, when: diff.non_empty }",
    );
    assert!(policy_message(&skipped).contains("not by when"));
}

#[test]
fn requires_accepts_one_condition_or_a_list() {
    let text = with(
        REPAIR,
        "requires: verification.passed }",
        "requires: [verification.passed, red.meaningful] }",
    );
    let flow = load_flow(text.as_bytes()).expect("loads");

    assert_eq!(
        flow.stage("conclude").map(|stage| stage.requires.clone()),
        Some(vec![
            Condition::VerificationPassed,
            Condition::RedMeaningful
        ])
    );
}

#[test]
fn paid_or_remote_inference_is_refused() {
    assert!(
        policy_message(&with(REPAIR, "inference: local-only", "inference: hosted"))
            .contains("local-only")
    );
    assert!(
        policy_message(&with(
            REPAIR,
            "execution: native-rust",
            "execution: cloud-worker"
        ))
        .contains("native-rust")
    );
    for model in [
        "openai:gpt-4o",
        "anthropic:large",
        "OpenAI/gpt-4o",
        "bedrock:some-model",
        "https://api.example.com/v1/models/large",
        "http://10.0.0.5:11434/llama",
    ] {
        let text = with(REPAIR, "\"qwen2.5-coder:7b\"", &format!("{model:?}"));

        assert!(policy_message(&text).contains("remote or paid"), "{model}");
    }
    for local in ["mistral:7b", "hf.co/org/model:Q4_K_M", "llama3.3"] {
        let text = with(REPAIR, "\"qwen2.5-coder:7b\"", &format!("{local:?}"));

        assert!(
            load_flow(text.as_bytes()).is_ok(),
            "{local} is a local model"
        );
    }
}

#[test]
fn a_weakened_workspace_or_retrieval_policy_is_refused() {
    let cases = [
        (
            "protect_tests: true",
            "protect_tests: false",
            "protected tests",
        ),
        ("isolation: required", "isolation: optional", "isolation"),
        (
            "freeze_base_revision: true",
            "freeze_base_revision: false",
            "frozen base",
        ),
        (
            "require_provenance: true",
            "require_provenance: false",
            "provenance",
        ),
        ("strategy: lexical", "strategy: web_search", "strategy"),
        (
            "max_context_tokens: 4096",
            "max_context_tokens: 0",
            "max_context_tokens",
        ),
        ("version: 1", "version: 2", "version 1"),
    ];
    for (from, to, expected) in cases {
        let message = policy_message(&with(REPAIR, from, to));

        assert!(message.contains(expected), "{to}: {message}");
    }
    for strategy in ["three_graph", "hybrid", "structural"] {
        let text = with(
            REPAIR,
            "strategy: lexical",
            &format!("strategy: {strategy}"),
        );

        assert!(load_flow(text.as_bytes()).is_ok(), "{strategy}");
    }
}

#[test]
fn only_the_supported_policy_version_loads() {
    let pinned = with(
        REPAIR,
        "name: custom-repair\n",
        "name: custom-repair\npolicy_version: molly-policy-v1\n",
    );
    assert!(load_flow(pinned.as_bytes()).is_ok());

    let other = with(
        REPAIR,
        "name: custom-repair\n",
        "name: custom-repair\npolicy_version: molly-policy-v0\n",
    );
    assert!(policy_message(&other).contains("molly-policy-v0"));
}

#[test]
fn cyclic_depends_on_is_refused() {
    let text = with(
        &with(
            BRANCH,
            "{ id: inspect, uses: graph.retrieve }",
            "{ id: inspect, uses: graph.retrieve, depends_on: [verify] }",
        ),
        "{ id: verify, uses: verification.independent }",
        "{ id: verify, uses: verification.independent, depends_on: [plan] }",
    );

    assert!(policy_message(&text).contains("cycle"));
}

#[test]
fn depends_on_must_name_other_existing_stages() {
    let missing = with(
        BRANCH,
        "{ id: plan, uses: agent.plan,",
        "{ id: plan, uses: agent.plan, depends_on: [ghost],",
    );
    assert!(policy_message(&missing).contains("\"ghost\", which is not a stage"));

    let itself = with(
        BRANCH,
        "{ id: plan, uses: agent.plan,",
        "{ id: plan, uses: agent.plan, depends_on: [PLAN],",
    );
    assert!(policy_message(&itself).contains("depends on itself"));
}

#[test]
fn retry_to_must_name_an_earlier_stage() {
    let missing = with(REPAIR, "retry_to: verify", "retry_to: ghost");
    assert!(policy_message(&missing).contains("does not name a stage"));

    let itself = with(REPAIR, "retry_to: verify", "retry_to: repair");
    assert!(policy_message(&itself).contains("cannot name the stage itself"));

    let later = with(REPAIR, "retry_to: verify", "retry_to: conclude");
    assert!(policy_message(&later).contains("runs before"));
}

#[test]
fn retry_to_cannot_run_the_red_check_again_after_a_change() {
    let text = with(REPAIR, "retry_to: verify", "retry_to: inspect");

    assert!(policy_message(&text).contains("RED check"));
}

#[test]
fn privilege_widening_tools_are_refused() {
    for tool in [
        "shell.unrestricted",
        "network.egress",
        "tests.modify",
        "tests.delete",
        "inference.paid",
        "workspace.escape",
        "verification.bypass",
    ] {
        let text = with(
            REPAIR,
            "model: \"qwen2.5-coder:7b\" }",
            &format!("model: \"qwen2.5-coder:7b\", tools: [repo.read, {tool}] }}"),
        );

        assert!(
            policy_message(&text).contains("widens privileges"),
            "{tool}"
        );
    }
    let unknown = with(
        REPAIR,
        "model: \"qwen2.5-coder:7b\" }",
        "model: \"qwen2.5-coder:7b\", tools: [browser.open] }",
    );
    assert!(policy_message(&unknown).contains("unknown tool"));

    let write_scope = with(
        BRANCH,
        "{ id: plan, uses: agent.plan, model: \"qwen2.5-coder:7b\" }",
        "{ id: plan, uses: agent.plan, model: \"qwen2.5-coder:7b\", tools: [workspace.write] }",
    );
    assert!(policy_message(&write_scope).contains("only agent.patch and agent.repair"));

    let allowed = with(
        REPAIR,
        "model: \"qwen2.5-coder:7b\" }",
        "model: \"qwen2.5-coder:7b\", tools: [repo.read, repo.search, graph.query, docs.read, tests.run, workspace.write] }",
    );
    assert!(load_flow(allowed.as_bytes()).is_ok());
}

#[test]
fn a_malformed_when_is_refused_at_load_time() {
    for condition in [
        "verification.maybe",
        "stage..passed",
        "stage.plan.finished",
        "\"verification.failed || always\"",
        "stage.ghost.passed",
    ] {
        let text = with(
            BRANCH,
            "when: stage.plan.failed",
            &format!("when: {condition}"),
        );

        assert!(
            matches!(refused(&text), FlowError::Policy(message) if message.contains("fallback")),
            "{condition}"
        );
    }
    let own = with(
        BRANCH,
        "when: stage.plan.failed",
        "when: stage.fallback.failed",
    );
    assert!(policy_message(&own).contains("its own result"));
}

#[test]
fn attempts_are_bounded() {
    assert!(
        policy_message(&with(REPAIR, "max_attempts: 1 }", "max_attempts: 0 }"))
            .contains("at least 1")
    );
    assert!(
        policy_message(&with(REPAIR, "max_attempts: 1 }", "max_attempts: 11 }"))
            .contains("at most 10")
    );
    assert!(load_flow(with(REPAIR, "max_attempts: 1 }", "max_attempts: 10 }").as_bytes()).is_ok());
    assert!(
        policy_message(&with(
            REPAIR,
            "stages:\n",
            "budgets: { max_total_attempts: 0 }\nstages:\n"
        ))
        .contains("max_total_attempts")
    );
}

#[test]
fn a_code_change_must_follow_a_red_check() {
    let bypass = with(
        &with(
            REPAIR,
            "{ id: implement, uses: agent.patch,",
            "{ id: implement, uses: agent.patch, depends_on: [inspect],",
        ),
        "{ id: verify, uses: verification.independent }",
        "{ id: verify, uses: verification.independent, depends_on: [implement, reproduce] }",
    );
    assert!(
        policy_message(&bypass).contains("must run after a tests.materialize or verification.red")
    );

    let skippable = with(
        REPAIR,
        "{ id: reproduce, uses: verification.red }",
        "{ id: reproduce, uses: verification.red, when: diff.non_empty }",
    );
    assert!(policy_message(&skippable).contains("RED check cannot be skipped"));

    let materialized = with(REPAIR, "uses: verification.red", "uses: tests.materialize");
    let flow = load_flow(materialized.as_bytes()).expect("tests.materialize is a RED check");
    assert!(!flow.implicit_red_gate);
}

#[test]
fn duplicate_and_non_ascii_stage_ids_are_refused() {
    assert!(
        policy_message(&with(REPAIR, "{ id: conclude,", "{ id: Inspect,")).contains("duplicate")
    );
    assert!(
        policy_message(&with(REPAIR, "{ id: conclude,", "{ id: \"Straße\","))
            .contains("[A-Za-z0-9_-]")
    );
}

#[test]
fn a_parallel_group_is_listed_together_and_has_no_inner_dependencies() {
    let split = with(
        &with(
            BRANCH,
            "{ id: plan, uses: agent.plan,",
            "{ id: plan, uses: agent.plan, parallel_group: think,",
        ),
        "{ id: verify, uses: verification.independent }",
        "{ id: other, uses: agent.review, parallel_group: think, model: \"m:1\" }\n  - { id: verify, uses: verification.independent }",
    );
    assert!(policy_message(&split).contains("next to each other"));

    let inner = with(
        &with(
            BRANCH,
            "{ id: plan, uses: agent.plan,",
            "{ id: plan, uses: agent.plan, parallel_group: think,",
        ),
        "{ id: fallback, uses: agent.research, model: \"qwen2.5-coder:7b\", when: stage.plan.failed }",
        "{ id: fallback, uses: agent.research, model: \"qwen2.5-coder:7b\", parallel_group: think, depends_on: [plan] }",
    );
    assert!(policy_message(&inner).contains("cannot depend on each other"));
}

// Changing the workflow changes what runs.

#[test]
fn max_attempts_changes_the_recorded_execution() {
    let harness = Harness::new("flow-attempts");
    let failing_twice = || {
        Script::default()
            .then("verify", StageReport::failed("2 tests fail"))
            .then("verify", StageReport::failed("1 test fails"))
    };

    let mut once = failing_twice();
    let one = harness.run("attempts-one", REPAIR, &mut once);
    let mut thrice = failing_twice();
    let three = harness.run(
        "attempts-three",
        &with(REPAIR, "max_attempts: 1 }", "max_attempts: 3 }"),
        &mut thrice,
    );

    assert_eq!(one.record.status, RunStatus::Failed);
    assert!(
        one.record
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("repair")
    );
    assert_eq!(
        one.trace.dispatched(),
        [
            "inspect",
            "reproduce",
            "implement",
            "verify",
            "repair",
            "verify"
        ]
    );
    assert_eq!(one.trace.retry_loops(), 1);
    assert!(one.trace.any(|event| matches!(event, TraceEvent::AttemptsExhausted { stage_id, .. } if stage_id == "repair")));

    assert_eq!(three.record.status, RunStatus::Succeeded);
    assert_eq!(
        three.trace.dispatched(),
        [
            "inspect",
            "reproduce",
            "implement",
            "verify",
            "repair",
            "verify",
            "repair",
            "verify",
            "conclude"
        ]
    );
    assert_eq!(three.trace.retry_loops(), 2);
    assert_eq!(three.trace.skipped(), ["repair"]);
    assert!(three.record.independent_green);
}

#[test]
fn omitting_or_skipping_the_plan_stage_changes_the_execution() {
    let harness = Harness::new("flow-plan");
    let planned = with(
        REPAIR,
        "  - { id: reproduce,",
        "  - { id: plan, uses: agent.plan, model: \"qwen2.5-coder:7b\" }\n  - { id: reproduce,",
    );
    let skipped = with(
        &planned,
        "{ id: plan, uses: agent.plan,",
        "{ id: plan, uses: agent.plan, when: stage.inspect.failed,",
    );

    let with_plan = harness.run("with-plan", &planned, &mut Script::default());
    let plan_skipped = harness.run("plan-skipped", &skipped, &mut Script::default());
    let plan_omitted = harness.run("plan-omitted", REPAIR, &mut Script::default());

    for report in [&with_plan, &plan_skipped, &plan_omitted] {
        assert_eq!(report.record.status, RunStatus::Succeeded);
    }
    assert_eq!(
        with_plan.trace.dispatched(),
        [
            "inspect",
            "plan",
            "reproduce",
            "implement",
            "verify",
            "conclude"
        ]
    );
    assert_eq!(
        plan_skipped.trace.dispatched(),
        ["inspect", "reproduce", "implement", "verify", "conclude"]
    );
    assert_eq!(plan_skipped.trace.skipped(), ["plan", "repair"]);
    assert_eq!(plan_omitted.trace.skipped(), ["repair"]);
    assert_eq!(with_plan.record.total_tokens_used, 150);
    assert_eq!(plan_skipped.record.total_tokens_used, 100);
}

#[test]
fn a_conditional_branch_runs_only_when_its_condition_holds() {
    let harness = Harness::new("flow-branch");

    let mut failing_plan = Script::default().then("plan", StageReport::failed("no plan"));
    let branched = harness.run("plan-fails", BRANCH, &mut failing_plan);
    let straight = harness.run("plan-passes", BRANCH, &mut Script::default());

    assert_eq!(branched.record.status, RunStatus::Succeeded);
    assert_eq!(
        branched.trace.dispatched(),
        ["inspect", "plan", "fallback", "verify", "conclude"]
    );
    assert_eq!(straight.record.status, RunStatus::Succeeded);
    assert_eq!(
        straight.trace.dispatched(),
        ["inspect", "plan", "verify", "conclude"]
    );
    assert_eq!(straight.trace.skipped(), ["fallback"]);
}

#[test]
fn an_unhandled_stage_failure_is_retried_within_max_attempts_then_ends_the_run() {
    let harness = Harness::new("flow-unhandled");
    let text = with(
        REPAIR,
        "model: \"qwen2.5-coder:7b\" }",
        "model: \"qwen2.5-coder:7b\", max_attempts: 2 }",
    );
    let mut script = Script::default()
        .then("implement", StageReport::failed("no code in the reply"))
        .then("implement", StageReport::failed("no code in the reply"));
    let report = harness.run("no-code", &text, &mut script);

    assert_eq!(report.record.status, RunStatus::Failed);
    assert_eq!(
        report.trace.dispatched(),
        ["inspect", "reproduce", "implement", "implement"]
    );
    assert!(report.trace.any(|event| matches!(event, TraceEvent::StageRetried { stage_id, failed_attempt: 1, .. } if stage_id == "implement")));
    assert_eq!(
        report.trace.dispatched_effects()[3],
        "no-code:implement:attempt-2"
    );
}

#[test]
fn a_parallel_group_is_dispatched_as_one_batch() {
    let harness = Harness::new("flow-batch");
    let grouped = with(
        BRANCH,
        "  - { id: plan, uses: agent.plan, model: \"qwen2.5-coder:7b\" }\n  - { id: fallback, uses: agent.research, model: \"qwen2.5-coder:7b\", when: stage.plan.failed }\n",
        "  - { id: review-a, uses: agent.review, parallel_group: reviews, model: \"m:1\" }\n  - { id: review-b, uses: agent.review, parallel_group: reviews, model: \"m:1\" }\n  - { id: review-c, uses: agent.review, parallel_group: reviews, model: \"m:1\" }\n",
    );
    let sequential = grouped.replace(", parallel_group: reviews", "");

    let batch_flow = load_flow(grouped.as_bytes()).expect("loads");
    let chain_flow = load_flow(sequential.as_bytes()).expect("loads");
    let verify = batch_flow.index_of("verify").expect("verify");
    assert_eq!(batch_flow.stages[verify].deps, [1, 2, 3]);
    assert_eq!(chain_flow.stages[verify].deps, [3]);
    assert_eq!(
        batch_flow.stages[2].deps,
        [0],
        "review-b waits only for inspect"
    );

    let batched = harness.run("batched", &grouped, &mut Script::default());
    let chained = harness.run("chained", &sequential, &mut Script::default());

    assert_eq!(batched.record.status, RunStatus::Succeeded);
    assert_eq!(
        batched.trace.batches(),
        [(
            "reviews".to_owned(),
            vec![
                "review-a".to_owned(),
                "review-b".to_owned(),
                "review-c".to_owned()
            ]
        )]
    );
    assert_eq!(
        batched.trace.dispatched(),
        [
            "inspect", "review-a", "review-b", "review-c", "verify", "conclude"
        ]
    );
    assert!(chained.trace.batches().is_empty());
}

#[test]
fn the_trace_file_records_every_decision_in_order() {
    let harness = Harness::new("flow-trace");
    let report = harness.run("traced", REPAIR, &mut Script::default());
    let lines = harness.store.read_trace("traced").expect("trace");

    assert_eq!(report.record.status, RunStatus::Succeeded);
    let seqs: Vec<u64> = lines.iter().map(|line| line.seq).collect();
    assert_eq!(seqs, (0..lines.len() as u64).collect::<Vec<_>>());
    assert!(lines.iter().all(|line| line.run_id == "traced"));
    let kinds: Vec<&str> = lines
        .iter()
        .map(|line| match &line.event {
            TraceEvent::RunCreated { .. } => "created",
            TraceEvent::RunStarted { .. } => "started",
            TraceEvent::BudgetChecked { .. } => "budget",
            TraceEvent::StageDispatched { .. } => "dispatched",
            TraceEvent::StageCompleted { .. } => "completed",
            TraceEvent::StageSkipped { .. } => "skipped",
            TraceEvent::VerificationAuthority { .. } => "authority",
            TraceEvent::RunFinished { .. } => "finished",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds.first(), Some(&"created"));
    assert_eq!(kinds.last(), Some(&"finished"));
    assert_eq!(
        kinds.iter().filter(|kind| **kind == "dispatched").count(),
        5
    );
    assert_eq!(kinds.iter().filter(|kind| **kind == "budget").count(), 5);
    assert_eq!(kinds.iter().filter(|kind| **kind == "authority").count(), 2);
    assert!(kinds.contains(&"skipped"));
    let text = std::fs::read_to_string(harness.dir("traced").join("trace.jsonl")).expect("text");
    assert!(text.contains("\"event\":\"stage_dispatched\""));
    assert!(text.contains("\"effect_id\":\"traced:verify:attempt-1\""));
}

// Pinning a run.

#[test]
fn editing_the_source_workflow_does_not_change_a_resumed_run() {
    let harness = Harness::new("flow-pin-source");
    let source = harness.root.join("source.yaml");
    std::fs::create_dir_all(&harness.root).expect("root");
    let gated = with(
        REPAIR,
        "model: \"qwen2.5-coder:7b\" }",
        "model: \"qwen2.5-coder:7b\", approval_required: true }",
    );
    std::fs::write(&source, &gated).expect("source");
    harness
        .store
        .create_run("pinned", "task-1", &source, CRITERIA)
        .expect("created");

    let first = harness
        .engine()
        .run("pinned", &mut Script::default())
        .expect("run");
    assert_eq!(first.record.status, RunStatus::WaitingApproval);

    // Weaken the source file in every way the loader would refuse, and change attempts.
    std::fs::write(
        &source,
        with(
            &with(&gated, "protect_tests: true", "protect_tests: false"),
            "max_attempts: 1 }",
            "max_attempts: 5 }",
        ),
    )
    .expect("edit");
    let mut script = Script::default()
        .then("verify", StageReport::failed("still red"))
        .then("verify", StageReport::failed("still red"));
    let resumed = harness
        .engine()
        .approve("pinned", ApprovalDecision::Approved, &mut script)
        .expect("resume");

    assert_eq!(
        resumed.record.pinned.workflow_sha256,
        sha256_hex(gated.as_bytes())
    );
    assert_eq!(resumed.record.pinned.workflow_yaml, gated);
    assert_eq!(
        script.called(),
        ["implement", "verify", "repair", "verify"],
        "the pinned max_attempts: 1 for repair still applies"
    );
    assert_eq!(resumed.record.status, RunStatus::Failed);
    assert_eq!(
        std::fs::read_to_string(harness.dir("pinned").join(WORKFLOW_FILE)).expect("pinned"),
        gated
    );
}

fn paused_run(harness: &Harness, run_id: &str) {
    let gated = with(
        REPAIR,
        "requires: verification.passed }",
        "requires: verification.passed, approval_required: true }",
    );
    let report = harness.run(run_id, &gated, &mut Script::default());
    assert_eq!(report.record.status, RunStatus::WaitingApproval);
}

/// A named change to a run directory.
type Tamper<'a> = (&'a str, &'a dyn Fn(&Path));

#[test]
fn tampering_with_a_pinned_file_fails_closed_on_resume() {
    let harness = Harness::new("flow-pin-tamper");
    let tamper: [Tamper; 5] = [
        ("workflow.yaml", &|dir: &Path| {
            let path = dir.join(WORKFLOW_FILE);
            let text = std::fs::read_to_string(&path).expect("read");
            std::fs::write(&path, text.replace("max_attempts: 1", "max_attempts: 9"))
                .expect("write");
        }),
        ("criteria", &|dir: &Path| {
            std::fs::write(dir.join(CRITERIA_FILE), b"{\"acceptance\":[]}").expect("write");
        }),
        ("pinned.json", &|dir: &Path| {
            let path = dir.join(PINNED_FILE);
            let mut pinned: Value =
                serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
            pinned["criteria_sha256"] = Value::from(sha256_hex(b"other"));
            std::fs::write(&path, serde_json::to_vec(&pinned).expect("encode")).expect("write");
        }),
        ("policy", &|dir: &Path| {
            for file in [PINNED_FILE, STATE_FILE] {
                let path = dir.join(file);
                let text = std::fs::read_to_string(&path).expect("read");
                std::fs::write(
                    &path,
                    text.replace("\"policy_sha256\": \"", "\"policy_sha256\": \"0"),
                )
                .expect("write");
            }
        }),
        ("state pin", &|dir: &Path| {
            let path = dir.join(STATE_FILE);
            let mut state: Value =
                serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
            state["pinned"]["workflow_yaml"] = Value::from("version: 1\n");
            std::fs::write(&path, serde_json::to_vec(&state).expect("encode")).expect("write");
        }),
    ];

    for (index, (what, change)) in tamper.iter().enumerate() {
        let run_id = format!("tampered-{index}");
        paused_run(&harness, &run_id);
        change(&harness.dir(&run_id));

        let error = harness
            .engine()
            .approve(&run_id, ApprovalDecision::Approved, &mut Script::default())
            .expect_err("a tampered run must not resume");
        assert!(matches!(error, FlowError::Pin(_)), "{what}: {error}");
    }
    let criteria = harness.run("criteria-check", REPAIR, &mut Script::default());
    assert_eq!(criteria.record.pinned.criteria_sha256, sha256_hex(CRITERIA));
    assert!(
        harness
            .store
            .check_criteria("criteria-check", CRITERIA)
            .is_ok()
    );
    assert!(matches!(
        harness.store.check_criteria("criteria-check", b"{\"acceptance\":[\"other\"]}"),
        Err(FlowError::Pin(message)) if message.contains("frozen")
    ));
}

#[test]
fn a_recorded_outcome_the_pinned_workflow_would_judge_differently_stops_the_run() {
    let harness = Harness::new("flow-history");
    paused_run(&harness, "history");
    let mut state = harness.state("history");
    let verify = state["stages"]
        .as_array_mut()
        .expect("stages")
        .iter_mut()
        .find(|attempt| attempt["stage_id"] == "verify")
        .expect("verify");
    verify["outcome"] = serde_json::json!({"outcome": "passed"});
    harness.write_state("history", &state);

    let error = harness
        .engine()
        .approve(
            "history",
            ApprovalDecision::Approved,
            &mut Script::default(),
        )
        .expect_err("the edited record must be refused");

    assert!(matches!(error, FlowError::History(_)), "{error}");
}

#[test]
fn a_refused_workflow_or_bad_run_id_leaves_nothing_behind() {
    let harness = Harness::new("flow-refused");
    let error = harness
        .store
        .create_run_from_bytes(
            "weak",
            "task-1",
            with(REPAIR, "protect_tests: true", "protect_tests: false").as_bytes(),
            CRITERIA,
        )
        .expect_err("refused");
    assert!(matches!(error, FlowError::Policy(_)));
    assert!(!harness.dir("weak").exists());

    for run_id in ["../escape", "Upper", "", "a/b"] {
        assert!(
            matches!(
                harness
                    .store
                    .create_run_from_bytes(run_id, "task-1", REPAIR.as_bytes(), CRITERIA),
                Err(FlowError::Store(_))
            ),
            "{run_id:?}"
        );
    }
    assert!(matches!(
        harness.store.create_run_from_bytes("no-criteria", "task-1", REPAIR.as_bytes(), b""),
        Err(FlowError::Store(message)) if message.contains("criteria")
    ));

    harness.create("once", REPAIR);
    assert!(matches!(
        harness.store.create_run_from_bytes("once", "task-1", REPAIR.as_bytes(), CRITERIA),
        Err(FlowError::Store(message)) if message.contains("exists")
    ));
    assert!(matches!(
        harness
            .engine()
            .run("never-created", &mut Script::default()),
        Err(FlowError::NotFound(_))
    ));
}

// Safeguards the engine enforces while it runs.

#[test]
fn a_model_self_report_cannot_unlock_finalize() {
    let harness = Harness::new("flow-self-report");
    let mut script = Script::default().then("verify", StageReport::passed());
    let report = harness.run(
        "self-report",
        &with(
            REPAIR,
            "retry_to: verify, max_attempts: 1",
            "max_attempts: 1",
        ),
        &mut script,
    );

    assert_eq!(report.record.status, RunStatus::Failed);
    assert!(!report.record.independent_green);
    assert!(!script.called().contains(&"conclude"));
    assert!(report.trace.any(|event| matches!(
        event,
        TraceEvent::VerificationAuthority { stage_id, accepted: false, .. } if stage_id == "verify"
    )));
    let verify = report
        .record
        .stages
        .iter()
        .find(|attempt| attempt.stage_id == "verify")
        .expect("verify");
    assert_eq!(verify.status, StageStatus::Failed);
    assert!(
        verify
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("Only VerifiedGreen")
    );
}

#[test]
fn only_the_independent_verifier_can_report_green() {
    let harness = Harness::new("flow-authority");
    let mut script = Script::default().then(
        "implement",
        StageReport::verified_green("i-checked-it-myself").with_diff("diff"),
    );
    let report = harness.run("claims-green", REPAIR, &mut script);

    assert_eq!(report.record.status, RunStatus::Failed);
    assert!(
        report
            .record
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("only verification.independent may")
    );
    assert_eq!(script.called(), ["inspect", "reproduce", "implement"]);
    assert!(report.trace.any(|event| matches!(
        event,
        TraceEvent::VerificationAuthority { claim, accepted: false, .. } if claim == "verified_green"
    )));

    let mut red_claim =
        Script::default().then("inspect", StageReport::red_confirmed("not mine to say"));
    let red = harness.run("claims-red", REPAIR, &mut red_claim);
    assert_eq!(red.record.status, RunStatus::Failed);
    assert_eq!(red_claim.called(), ["inspect"]);

    let mut change = Script::default().then("plan", StageReport::passed().with_diff("sneaky"));
    let changed = harness.run("review-changes-code", BRANCH, &mut change);
    assert_eq!(changed.record.status, RunStatus::Failed);
    assert!(
        changed
            .record
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("only agent.patch and agent.repair may change code")
    );
}

#[test]
fn a_code_change_without_meaningful_red_is_blocked() {
    let harness = Harness::new("flow-red");
    for (run_id, report) in [
        (
            "red-failed",
            StageReport::failed("the tests already pass on the base"),
        ),
        ("red-self-report", StageReport::passed()),
        ("red-empty", StageReport::red_confirmed("  ")),
    ] {
        let mut script = Script::default().then("reproduce", report);
        let outcome = harness.run(run_id, REPAIR, &mut script);

        assert_eq!(outcome.record.status, RunStatus::Failed, "{run_id}");
        assert!(!outcome.record.red_verified);
        assert_eq!(script.called(), ["inspect", "reproduce"], "{run_id}");
        assert!(
            outcome
                .record
                .reason
                .as_deref()
                .unwrap_or_default()
                .contains("no meaningful RED"),
            "{run_id}: {:?}",
            outcome.record.reason
        );
    }

    // The Milestone 1 workflow gets the same gate from the engine.
    let mut m1 = Script::default().then("red.gate", StageReport::failed("no failing test"));
    let blocked = harness.run("m1-blocked", &m1_workflow(), &mut m1);
    assert_eq!(blocked.record.status, RunStatus::Failed);
    assert_eq!(m1.called(), ["inspect", "red.gate"]);

    let passed = harness.run("m1-passes", &m1_workflow(), &mut Script::default());
    assert_eq!(passed.record.status, RunStatus::Succeeded);
    assert!(passed.record.red_verified);
    assert_eq!(
        passed.trace.dispatched(),
        ["inspect", "red.gate", "implement", "verify", "conclude"]
    );
}

#[test]
fn a_green_verdict_does_not_survive_a_later_code_change() {
    let harness = Harness::new("flow-stale");
    let text = with(
        REPAIR,
        "{ id: repair, uses: agent.repair, when: verification.failed, retry_to: verify, max_attempts: 1 }",
        "{ id: polish, uses: agent.repair }",
    );
    let mut script = Script::default();
    let report = harness.run("stale-green", &text, &mut script);

    assert_eq!(report.record.status, RunStatus::Failed);
    assert!(!report.record.independent_green);
    assert!(!script.called().contains(&"conclude"));
    assert!(report.trace.any(|event| matches!(
        event,
        TraceEvent::VerificationAuthority { claim, accepted: false, .. } if claim == "finalize"
    )));
}

#[test]
fn approval_pauses_the_run_and_only_approval_continues_it() {
    let harness = Harness::new("flow-approval");
    let gated = with(
        REPAIR,
        "model: \"qwen2.5-coder:7b\" }",
        "model: \"qwen2.5-coder:7b\", approval_required: true }",
    );
    let mut first = Script::default();
    let paused = harness.run("approval", &gated, &mut first);

    assert_eq!(paused.record.status, RunStatus::WaitingApproval);
    assert_eq!(first.called(), ["inspect", "reproduce"]);
    assert!(paused.trace.any(|event| matches!(event, TraceEvent::ApprovalRequested { stage_id, .. } if stage_id == "implement")));
    assert_eq!(
        statuses(&paused).last(),
        Some(&(
            "approval:implement:attempt-1".to_owned(),
            StageStatus::WaitingApproval
        ))
    );

    let mut idle = Script::default();
    let still = harness.engine().run("approval", &mut idle).expect("run");
    assert_eq!(still.record.status, RunStatus::WaitingApproval);
    assert!(idle.calls.is_empty(), "nothing runs without a decision");

    let mut second = Script::default();
    let done = harness
        .engine()
        .approve("approval", ApprovalDecision::Approved, &mut second)
        .expect("approve");
    assert_eq!(done.record.status, RunStatus::Succeeded);
    assert_eq!(second.called(), ["implement", "verify", "conclude"]);
    assert_eq!(
        done.trace.replayed(),
        ["approval:inspect:attempt-1", "approval:reproduce:attempt-1"]
    );
    assert_eq!(done.record.approvals.len(), 1);

    assert!(matches!(
        harness.engine().approve(
            "approval",
            ApprovalDecision::Approved,
            &mut Script::default()
        ),
        Err(FlowError::Decision(_))
    ));
}

#[test]
fn a_rejected_approval_ends_the_run_without_running_the_stage() {
    let harness = Harness::new("flow-reject");
    let gated = with(
        REPAIR,
        "supervision: { mode: exception_only,",
        "supervision: { mode: approval_gated, approval_before: [implement],",
    );
    harness.run("rejected", &gated, &mut Script::default());

    let mut script = Script::default();
    let report = harness
        .engine()
        .approve("rejected", ApprovalDecision::Rejected, &mut script)
        .expect("reject");

    assert_eq!(report.record.status, RunStatus::Failed);
    assert!(script.calls.is_empty());
    assert!(
        report
            .record
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("rejected")
    );
    assert_eq!(
        statuses(&report).last(),
        Some(&(
            "rejected:implement:attempt-1".to_owned(),
            StageStatus::Skipped
        ))
    );
    assert!(matches!(
        harness
            .engine()
            .reconcile("rejected", ReconcileAction::Retry, &mut Script::default()),
        Err(FlowError::Decision(_))
    ));
}

#[test]
fn exhausted_budgets_escalate_the_run() {
    let harness = Harness::new("flow-budget");
    let budget = |budgets: &str| {
        with(
            REPAIR,
            "stages:\n",
            &format!("budgets: {{ {budgets} }}\nstages:\n"),
        )
    };

    let mut tokens = Script::default().then(
        "implement",
        StageReport::passed().with_diff("diff").with_tokens(1000),
    );
    let by_tokens = harness.run("budget-tokens", &budget("max_tokens: 500"), &mut tokens);
    let mut time = Script::default().then(
        "implement",
        StageReport::passed().with_diff("diff").with_elapsed(120),
    );
    let by_time = harness.run("budget-time", &budget("max_duration_s: 60"), &mut time);
    let mut attempts = Script::default();
    let by_attempts = harness.run(
        "budget-attempts",
        &budget("max_total_attempts: 3"),
        &mut attempts,
    );

    for (report, script, limit) in [
        (&by_tokens, &tokens, "max_tokens"),
        (&by_time, &time, "max_duration_s"),
        (&by_attempts, &attempts, "max_total_attempts"),
    ] {
        assert_eq!(report.record.status, RunStatus::Escalated, "{limit}");
        assert!(
            report
                .record
                .reason
                .as_deref()
                .unwrap_or_default()
                .contains(limit)
        );
        assert_eq!(
            script.called(),
            ["inspect", "reproduce", "implement"],
            "{limit}"
        );
        assert!(
            report
                .trace
                .any(|event| matches!(event, TraceEvent::BudgetChecked { within: false, .. }))
        );
    }
    assert_eq!(by_tokens.record.total_tokens_used, 1000);
    assert_eq!(by_time.record.total_elapsed_s, 120);
}

#[test]
fn stage_limits_and_escalations_are_enforced() {
    let harness = Harness::new("flow-stage-limits");
    let capped = with(
        REPAIR,
        "model: \"qwen2.5-coder:7b\" }",
        "model: \"qwen2.5-coder:7b\", max_tokens: 10, timeout_s: 30 }",
    );

    let mut tokens = Script::default().then(
        "implement",
        StageReport::passed().with_diff("diff").with_tokens(11),
    );
    let over_tokens = harness.run("stage-tokens", &capped, &mut tokens);
    assert_eq!(over_tokens.record.status, RunStatus::Failed);
    assert!(
        over_tokens
            .record
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("over the stage limit of 10")
    );

    let mut slow = Script::default().then(
        "implement",
        StageReport::passed().with_diff("diff").with_elapsed(31),
    );
    let over_time = harness.run("stage-time", &capped, &mut slow);
    assert!(
        over_time
            .record
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("over timeout_s 30")
    );

    let mut asks = Script::default().then(
        "implement",
        StageReport::escalate("the task contradicts a protected test"),
    );
    let escalated = harness.run("stage-escalates", REPAIR, &mut asks);
    assert_eq!(escalated.record.status, RunStatus::Escalated);
    assert!(
        escalated
            .record
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("protected test")
    );

    let human = with(
        REPAIR,
        "model: \"qwen2.5-coder:7b\" }",
        "model: \"qwen2.5-coder:7b\", escalation: human }",
    );
    let mut fails = Script::default().then("implement", StageReport::failed("no code"));
    let handed_over = harness.run("stage-human", &human, &mut fails);
    assert_eq!(handed_over.record.status, RunStatus::Escalated);
}

// Durable resume.

fn crash(harness: &Harness, run_id: &str, yaml: &str, effect_id: &str) -> Vec<Call> {
    harness.create(run_id, yaml);
    let mut script = Script::default().crash_at(effect_id);
    let engine = harness.engine();
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.run(run_id, &mut script)
    }));
    assert!(crashed.is_err(), "the executor stops the process");
    script.calls
}

#[test]
fn an_interrupted_stage_becomes_an_unknown_outcome_that_needs_reconciliation() {
    let harness = Harness::new("flow-crash");
    let calls = crash(&harness, "crashed", REPAIR, "crashed:verify:attempt-1");
    assert_eq!(
        calls.last().map(|call| call.stage_id.as_str()),
        Some("verify")
    );

    let state = harness.state("crashed");
    assert_eq!(state["status"], "running");
    assert_eq!(state["stages"][3]["effect_id"], "crashed:verify:attempt-1");
    assert_eq!(
        state["stages"][3]["status"], "running",
        "Running is written before the executor runs"
    );

    assert!(matches!(
        FlowEngine::new(&harness.store, "another-holder").run("crashed", &mut Script::default()),
        Err(FlowError::Lease(LeaseRejection::AlreadyLeased { .. }))
    ));

    let mut idle = Script::default();
    let unknown = harness.engine().run("crashed", &mut idle).expect("resume");
    assert_eq!(unknown.record.status, RunStatus::UnknownOutcome);
    assert!(
        idle.calls.is_empty(),
        "an unknown outcome is never assumed to have passed"
    );
    assert_eq!(unknown.record.stages[3].status, StageStatus::UnknownOutcome);
    assert_eq!(
        unknown.trace.replayed(),
        [
            "crashed:inspect:attempt-1",
            "crashed:reproduce:attempt-1",
            "crashed:implement:attempt-1"
        ]
    );

    let mut retry = Script::default();
    let done = harness
        .engine()
        .reconcile("crashed", ReconcileAction::Retry, &mut retry)
        .expect("reconcile");
    assert_eq!(done.record.status, RunStatus::Succeeded);
    assert_eq!(
        retry.calls,
        [
            Call {
                stage_id: "verify".to_owned(),
                effect_id: "crashed:verify:attempt-1".to_owned(),
                reconciling: true
            },
            Call {
                stage_id: "conclude".to_owned(),
                effect_id: "crashed:conclude:attempt-1".to_owned(),
                reconciling: false
            },
        ]
    );
    assert_eq!(done.record.reconciliations.len(), 1);
    assert_eq!(done.record.total_attempts, 5);
}

#[test]
fn aborting_an_unknown_outcome_ends_the_run_and_keeps_the_outcome_unknown() {
    let harness = Harness::new("flow-abort");
    crash(&harness, "aborted", REPAIR, "aborted:implement:attempt-1");

    let mut script = Script::default();
    let report = harness
        .engine()
        .reconcile("aborted", ReconcileAction::Abort, &mut script)
        .expect("abort");

    assert_eq!(report.record.status, RunStatus::Failed);
    assert!(script.calls.is_empty());
    assert_eq!(report.record.stages[2].status, StageStatus::UnknownOutcome);
    assert!(
        report
            .record
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("unknown outcome")
    );
}

#[test]
fn replay_never_executes_a_recorded_effect_again() {
    let harness = Harness::new("flow-replay");
    let first_calls = crash(&harness, "replayed", REPAIR, "replayed:conclude:attempt-1");
    assert_eq!(
        first_calls
            .iter()
            .map(|call| call.stage_id.as_str())
            .collect::<Vec<_>>(),
        ["inspect", "reproduce", "implement", "verify", "conclude"]
    );

    let mut retry = Script::default();
    let done = harness
        .engine()
        .reconcile("replayed", ReconcileAction::Retry, &mut retry)
        .expect("reconcile");

    assert_eq!(done.record.status, RunStatus::Succeeded);
    assert_eq!(retry.called(), ["conclude"]);
    assert_eq!(
        done.trace.replayed(),
        [
            "replayed:inspect:attempt-1",
            "replayed:reproduce:attempt-1",
            "replayed:implement:attempt-1",
            "replayed:verify:attempt-1"
        ]
    );
    let effects: Vec<&str> = done
        .record
        .stages
        .iter()
        .map(|attempt| attempt.effect_id.as_str())
        .collect();
    let mut unique = effects.clone();
    unique.dedup();
    assert_eq!(effects, unique, "every effect id is recorded once");

    let mut again = Script::default();
    let finished = harness.engine().run("replayed", &mut again).expect("run");
    assert_eq!(finished.record.status, RunStatus::Succeeded);
    assert!(again.calls.is_empty());
    assert!(finished.trace.events.is_empty());
}

#[test]
fn state_files_are_replaced_atomically_with_a_temporary_file_per_write() {
    let harness = Harness::new("flow-atomic");
    harness.run("atomic", REPAIR, &mut Script::default());
    let leftovers: Vec<String> = std::fs::read_dir(harness.dir("atomic"))
        .expect("dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp.") || name.ends_with(".lock"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    let path = harness.root.join("contended.json");
    std::thread::scope(|scope| {
        for writer in 0..8u8 {
            let path = &path;
            scope.spawn(move || {
                let payload = vec![b'a' + writer; 64 * 1024];
                for _ in 0..20 {
                    write_atomic(path, &payload).expect("write");
                }
            });
        }
    });
    let bytes = std::fs::read(&path).expect("read");
    assert_eq!(bytes.len(), 64 * 1024);
    assert!(
        bytes.iter().all(|byte| *byte == bytes[0]),
        "one writer's bytes, never a mix"
    );
    let temps = std::fs::read_dir(&harness.root)
        .expect("root")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
        .count();
    assert_eq!(temps, 0);
}

// Leases.

#[test]
fn a_lease_expires_and_a_newer_fencing_token_wins() {
    let none = None;
    let first = LeaseContract::acquire(none, "run-1", "holder-a", 100, 30).expect("acquire");
    assert_eq!(first.fencing_token, 1);
    assert_eq!(first.expires_at_s, 130);
    assert_eq!(first.lease_id, "lease:run-1:1");

    assert!(matches!(
        LeaseContract::acquire(Some(&first), "run-1", "holder-b", 129, 30),
        Err(LeaseRejection::AlreadyLeased { holder, expires_at_s: 130 }) if holder == "holder-a"
    ));
    let second =
        LeaseContract::acquire(Some(&first), "run-1", "holder-b", 130, 30).expect("expired");
    assert_eq!(second.fencing_token, 2);

    assert!(matches!(
        first.check_fence(Some(&second), 131),
        Err(LeaseRejection::StaleFence {
            presented: 1,
            current: 2
        })
    ));
    assert!(matches!(
        first.renew(Some(&second), 131, 30),
        Err(LeaseRejection::StaleFence { .. })
    ));
    assert!(second.check_fence(Some(&second), 159).is_ok());
    assert!(matches!(
        second.check_fence(Some(&second), 160),
        Err(LeaseRejection::Expired {
            expires_at_s: 160,
            now_s: 160
        })
    ));
    let renewed = second.renew(Some(&second), 150, 60).expect("renew");
    assert_eq!((renewed.fencing_token, renewed.expires_at_s), (2, 210));

    let restarted =
        LeaseContract::acquire(Some(&renewed), "run-1", "holder-b", 151, 30).expect("same holder");
    assert_eq!(restarted.fencing_token, 3);
    assert!(matches!(
        LeaseContract::acquire(None, "run-1", "holder-a", 1, 0),
        Err(LeaseRejection::InvalidTtl)
    ));
}

#[test]
fn the_store_fences_every_write_with_the_lease() {
    let harness = Harness::new("flow-fence");
    let record = harness.create("fenced", REPAIR);
    let store = &harness.store;

    let a = store
        .acquire_lease("fenced", "holder-a", 1_000, 30)
        .expect("a");
    assert!(store.commit(&a, 1_010, &record, &[]).is_ok());
    assert!(matches!(
        store.acquire_lease("fenced", "holder-b", 1_010, 30),
        Err(FlowError::Lease(LeaseRejection::AlreadyLeased { .. }))
    ));
    let b = store
        .acquire_lease("fenced", "holder-b", 1_031, 30)
        .expect("b after expiry");
    assert_eq!(b.fencing_token, 2);

    assert!(matches!(
        store.commit(&a, 1_032, &record, &[]),
        Err(FlowError::Lease(LeaseRejection::StaleFence {
            presented: 1,
            current: 2
        }))
    ));
    assert!(matches!(
        store.renew_lease(&a, 1_032, 30),
        Err(FlowError::Lease(LeaseRejection::StaleFence { .. }))
    ));
    assert!(matches!(
        store.commit(&b, 1_062, &record, &[]),
        Err(FlowError::Lease(LeaseRejection::Expired { .. }))
    ));
    store.release_lease(&b, 1_040).expect("release");
    let c = store
        .acquire_lease("fenced", "holder-c", 1_040, 30)
        .expect("released lease is free");
    assert_eq!(c.fencing_token, 3);
    assert_eq!(store.lease("fenced").expect("lease"), Some(c));

    std::fs::write(harness.dir("fenced").join("lease.json"), b"{not json").expect("corrupt");
    assert!(matches!(
        store.acquire_lease("fenced", "holder-d", 9_999, 30),
        Err(FlowError::Store(message)) if message.contains("corrupt")
    ));
}

#[test]
fn stage_outcomes_are_stored_verbatim_in_portable_json() {
    let harness = Harness::new("flow-portable");
    let report = harness.run("portable", REPAIR, &mut Script::default());
    let state = harness.state("portable");

    assert_eq!(state["status"], "succeeded");
    assert_eq!(
        state["stages"][3]["outcome"],
        serde_json::json!({"outcome": "verified_green", "verdict_digest": "green-verdict"})
    );
    assert_eq!(state["stages"][3]["verdict_digest"], "green-verdict");
    assert_eq!(state["pinned"]["policy_version"], "molly-policy-v1");
    let record: WorkflowRunRecord = serde_json::from_value(state).expect("the record reads back");
    assert_eq!(record, report.record);
    assert_eq!(
        record.stages[1].outcome,
        Some(StageOutcome::RedConfirmed {
            evidence_digest: "red-evidence".to_owned()
        })
    );
}
