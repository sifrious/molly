//! The nine predefined MOLLY-FLOW workflows (MME-9524): each one loads, passes the mandatory
//! policy, and runs to success in standalone mode with no service besides the local executor.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use molly_run::flow::loader::{FORBIDDEN_TOOLS, WRITE_TOOL};
use molly_run::flow::{
    ApprovalDecision, Condition, FlowEngine, FlowError, FlowStore, PredefinedWorkflow, RunReport,
    RunStatus, StageExecutor, StageKind, StageReport, StageRequest, TraceEvent, load_flow,
    load_predefined,
};

const CRITERIA: &[u8] = br#"{"acceptance":["the behavior the task describes"]}"#;

const NAMES: [&str; 9] = [
    "bug-repair",
    "feature",
    "refactor",
    "test-generation",
    "architecture-review",
    "security-review",
    "documentation",
    "independent-verification",
    "research",
];

/// Answers each stage with its success report, unless a report is queued for the stage.
#[derive(Default)]
struct Standalone {
    queued: HashMap<String, VecDeque<StageReport>>,
    calls: Vec<(String, StageKind)>,
}

impl Standalone {
    fn then(mut self, stage_id: &str, report: StageReport) -> Self {
        self.queued
            .entry(stage_id.to_owned())
            .or_default()
            .push_back(report);
        self
    }

    fn called(&self) -> Vec<&str> {
        self.calls.iter().map(|(id, _)| id.as_str()).collect()
    }
}

impl StageExecutor for Standalone {
    fn execute(&mut self, request: &StageRequest<'_>) -> StageReport {
        self.calls.push((request.stage_id.to_owned(), request.kind));
        if let Some(report) = self
            .queued
            .get_mut(request.stage_id)
            .and_then(VecDeque::pop_front)
        {
            return report;
        }
        match request.kind {
            StageKind::TestsMaterialize | StageKind::VerificationRed => {
                StageReport::red_confirmed(format!("red:{}", request.effect_id))
            }
            StageKind::VerificationIndependent => {
                StageReport::verified_green(format!("green:{}", request.effect_id))
            }
            StageKind::AgentPatch | StageKind::AgentRepair => StageReport::passed()
                .with_diff(format!("diff:{}", request.effect_id))
                .with_tokens(2_000),
            StageKind::AgentPlan | StageKind::AgentResearch | StageKind::AgentReview => {
                StageReport::passed().with_tokens(1_000)
            }
            StageKind::GraphRetrieve | StageKind::EvidenceFinalize => StageReport::passed(),
        }
    }
}

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run a predefined workflow, approving every approval it asks for.
fn run(
    store: &FlowStore,
    workflow: PredefinedWorkflow,
    run_id: &str,
    executor: &mut Standalone,
) -> RunReport {
    store
        .create_run_from_bytes(run_id, "task-1", workflow.yaml(), CRITERIA)
        .expect("the run is created");
    let engine = FlowEngine::new(store, "standalone");
    let mut report = engine.run(run_id, executor).expect("the engine runs");
    for _ in 0..10 {
        if report.record.status != RunStatus::WaitingApproval {
            break;
        }
        report = engine
            .approve(run_id, ApprovalDecision::Approved, executor)
            .expect("approve");
    }
    report
}

#[test]
fn all_nine_predefined_workflows_are_listed_and_embedded() {
    let names: Vec<&str> = PredefinedWorkflow::all()
        .iter()
        .map(|workflow| workflow.name())
        .collect();
    assert_eq!(names, NAMES);

    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("workflows");
    for workflow in PredefinedWorkflow::all() {
        assert_eq!(
            PredefinedWorkflow::from_name(workflow.name()),
            Some(*workflow)
        );
        let on_disk = std::fs::read(directory.join(format!("{}.yaml", workflow.name())))
            .expect("the workflow file");
        assert_eq!(workflow.yaml(), on_disk.as_slice(), "{}", workflow.name());
    }
    let files = std::fs::read_dir(&directory).expect("workflows").count();
    assert_eq!(
        files, 9,
        "every file in workflows/ is a predefined workflow"
    );
}

#[test]
fn every_predefined_workflow_passes_the_mandatory_policy() {
    for workflow in PredefinedWorkflow::all() {
        let name = workflow.name();
        let flow = load_predefined(name).unwrap_or_else(|error| panic!("{name}: {error}"));
        let definition = &flow.definition;

        assert_eq!(definition.name, name);
        assert_eq!(definition.version, 1);
        assert_eq!(definition.policy_version, "molly-policy-v1");
        assert_eq!(definition.runtime.inference, "local-only");
        assert!(definition.runtime.durable, "{name}");
        assert!(definition.workspace.protect_tests && definition.workspace.freeze_base_revision);
        assert!(definition.retrieval.require_provenance);
        assert!(
            definition.budgets.max_total_attempts.is_some(),
            "{name} bounds its attempts"
        );

        let verify: Vec<_> = flow
            .stages
            .iter()
            .filter(|stage| stage.kind == StageKind::VerificationIndependent)
            .collect();
        assert_eq!(verify.len(), 1, "{name}");
        assert_eq!(verify[0].when, Condition::Always, "{name}");
        let finalize = &flow.stages[flow.finalize_index()];
        assert!(
            finalize.requires.contains(&Condition::VerificationPassed),
            "{name}"
        );

        // A shipped workflow names its RED check, so it never needs the implicit gate.
        assert!(!flow.implicit_red_gate, "{name}");
        for stage in &flow.stages {
            for tool in &stage.source.tools {
                assert!(!FORBIDDEN_TOOLS.contains(&tool.as_str()), "{name}: {tool}");
                if tool == WRITE_TOOL {
                    assert!(stage.kind.is_mutating(), "{name}: {}", stage.id);
                }
            }
        }
    }
}

#[test]
fn review_workflows_never_change_code_and_repair_workflows_check_red_first() {
    let read_only = [
        "architecture-review",
        "security-review",
        "independent-verification",
        "research",
    ];
    for workflow in PredefinedWorkflow::all() {
        let flow = workflow.load().expect("loads");
        let name = workflow.name();
        if read_only.contains(&name) {
            assert!(!flow.mutating, "{name}");
            continue;
        }
        assert!(flow.mutating, "{name}");
        for (index, stage) in flow.stages.iter().enumerate() {
            if stage.kind.is_mutating() {
                let checked =
                    flow.stages.iter().enumerate().any(|(other, red)| {
                        red.kind.confirms_red() && flow.runs_before(other, index)
                    });
                assert!(checked, "{name}: {} needs a RED check before it", stage.id);
                assert!(stage.max_attempts >= 1 && stage.max_attempts <= 10);
            }
        }
    }
}

#[test]
fn every_predefined_workflow_runs_to_success_in_standalone_mode() {
    let root = Root(molly_verify::scratch_dir("flow-predefined"));
    let store = FlowStore::new(&root.0);

    for workflow in PredefinedWorkflow::all() {
        let name = workflow.name();
        let mut executor = Standalone::default();
        let report = run(&store, *workflow, name, &mut executor);
        let flow = workflow.load().expect("loads");

        assert_eq!(
            report.record.status,
            RunStatus::Succeeded,
            "{name}: {:?}",
            report.record.reason
        );
        assert!(report.record.independent_green, "{name}");
        assert_eq!(report.record.red_verified, flow.mutating, "{name}");
        assert_eq!(report.record.pinned.workflow_name, name);
        let budget = flow.definition.budgets.max_total_attempts.expect("bounded");
        assert!(report.record.total_attempts <= budget, "{name}");
        let last = executor.calls.last().map(|(_, kind)| *kind);
        assert_eq!(
            last,
            Some(StageKind::EvidenceFinalize),
            "{name} finalizes last"
        );
        let trace = store.read_trace(name).expect("trace");
        assert!(trace.iter().any(|line| matches!(
            &line.event,
            TraceEvent::RunFinished {
                status: RunStatus::Succeeded,
                ..
            }
        )));
    }
}

#[test]
fn a_predefined_repair_workflow_stops_before_changing_code_without_red() {
    let root = Root(molly_verify::scratch_dir("flow-predefined-red"));
    let store = FlowStore::new(&root.0);

    for (workflow, red_stage) in [
        (PredefinedWorkflow::BugRepair, "reproduce"),
        (PredefinedWorkflow::Feature, "acceptance"),
        (PredefinedWorkflow::Refactor, "structure"),
        (PredefinedWorkflow::TestGeneration, "gap"),
        (PredefinedWorkflow::Documentation, "doc-checks"),
    ] {
        let mut executor = Standalone::default()
            .then(
                red_stage,
                StageReport::failed("the check passes on the base"),
            )
            .then(
                red_stage,
                StageReport::failed("the check passes on the base"),
            );
        let report = run(
            &store,
            workflow,
            &format!("{}-no-red", workflow.name()),
            &mut executor,
        );

        assert_eq!(
            report.record.status,
            RunStatus::Failed,
            "{}",
            workflow.name()
        );
        assert!(
            !executor.calls.iter().any(|(_, kind)| kind.is_mutating()),
            "{}: no code may change",
            workflow.name()
        );
    }
}

#[test]
fn security_review_dispatches_its_reviews_as_one_batch() {
    let root = Root(molly_verify::scratch_dir("flow-predefined-batch"));
    let store = FlowStore::new(&root.0);
    let mut executor = Standalone::default();
    let report = run(
        &store,
        PredefinedWorkflow::SecurityReview,
        "security",
        &mut executor,
    );

    assert_eq!(
        report.trace.batches(),
        [(
            "reviews".to_owned(),
            vec![
                "review-authz".to_owned(),
                "review-injection".to_owned(),
                "review-secrets".to_owned()
            ]
        )]
    );
    assert_eq!(
        executor.called(),
        [
            "inspect",
            "review-authz",
            "review-injection",
            "review-secrets",
            "verify",
            "conclude"
        ]
    );
}

#[test]
fn refactor_waits_for_approval_before_it_changes_code() {
    let root = Root(molly_verify::scratch_dir("flow-predefined-approval"));
    let store = FlowStore::new(&root.0);
    store
        .create_run_from_bytes(
            "refactor",
            "task-1",
            PredefinedWorkflow::Refactor.yaml(),
            CRITERIA,
        )
        .expect("created");
    let engine = FlowEngine::new(&store, "standalone");

    let mut executor = Standalone::default();
    let paused = engine.run("refactor", &mut executor).expect("run");
    assert_eq!(paused.record.status, RunStatus::WaitingApproval);
    assert_eq!(executor.called(), ["inspect", "plan", "structure"]);

    let mut rest = Standalone::default();
    let done = engine
        .approve("refactor", ApprovalDecision::Approved, &mut rest)
        .expect("approve");
    assert_eq!(done.record.status, RunStatus::Succeeded);
    assert_eq!(rest.called(), ["implement", "verify", "conclude"]);
}

#[test]
fn bug_repair_repairs_until_verification_passes_within_its_bound() {
    let root = Root(molly_verify::scratch_dir("flow-predefined-repair"));
    let store = FlowStore::new(&root.0);
    let failing = |times: usize| {
        let mut executor = Standalone::default();
        for _ in 0..times {
            executor = executor.then("verify", StageReport::failed("1 protected test fails"));
        }
        executor
    };

    let mut twice = failing(2);
    let repaired = run(
        &store,
        PredefinedWorkflow::BugRepair,
        "repaired",
        &mut twice,
    );
    assert_eq!(repaired.record.status, RunStatus::Succeeded);
    assert_eq!(
        twice.called(),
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

    let mut thrice = failing(3);
    let exhausted = run(
        &store,
        PredefinedWorkflow::BugRepair,
        "exhausted",
        &mut thrice,
    );
    assert_eq!(exhausted.record.status, RunStatus::Failed);
    assert!(!thrice.called().contains(&"conclude"));
}

#[test]
fn research_revises_once_when_verification_fails() {
    let root = Root(molly_verify::scratch_dir("flow-predefined-research"));
    let store = FlowStore::new(&root.0);
    let mut executor =
        Standalone::default().then("verify", StageReport::failed("a claim cites no location"));
    let report = run(
        &store,
        PredefinedWorkflow::Research,
        "research",
        &mut executor,
    );

    assert_eq!(report.record.status, RunStatus::Succeeded);
    assert_eq!(
        executor.called(),
        [
            "inspect", "research", "verify", "revise", "verify", "conclude"
        ]
    );
}

#[test]
fn a_predefined_workflow_is_a_starting_point_for_a_custom_one() {
    let text = String::from_utf8(PredefinedWorkflow::BugRepair.yaml().to_vec()).expect("utf-8");
    let custom = text.replace("name: bug-repair", "name: bug-repair-strict");
    assert!(load_flow(custom.as_bytes()).is_ok());

    let weakened = text.replace("protect_tests: true", "protect_tests: false");
    assert!(matches!(
        load_flow(weakened.as_bytes()),
        Err(FlowError::Policy(_))
    ));

    assert!(matches!(
        load_predefined("deploy-to-production"),
        Err(FlowError::NotFound(message)) if message.contains("bug-repair")
    ));
}
