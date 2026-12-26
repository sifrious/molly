//! The bundled workflows in `workflows/` load through the loader that `molly-core run` calls
//! ([`load_run_workflow`]). Each MOLLY-FLOW file is checked by the flow loader and projected onto
//! the Milestone 1 workflow the runner executes. Milestone 1 files keep their strict checks.

use std::path::{Path, PathBuf};

use molly_run::{RunWorkflow, WorkflowError, load_run_workflow};

fn workflows_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("workflows")
}

fn shipped_text(name: &str) -> String {
    std::fs::read_to_string(workflows_dir().join(name))
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn replace_once(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "{from:?} is not in the workflow");
    text.replacen(from, to, 1)
}

fn stage_pairs(loaded: &RunWorkflow) -> Vec<(&str, &str)> {
    loaded
        .workflow
        .stages
        .iter()
        .map(|stage| (stage.id.as_str(), stage.uses.as_str()))
        .collect()
}

#[test]
fn every_shipped_workflow_loads_through_the_run_loader() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(workflows_dir())
        .expect("workflows directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "yaml")
        })
        .collect();
    files.sort();
    assert_eq!(files.len(), 9, "the nine shipped workflows: {files:?}");
    for path in files {
        let bytes = std::fs::read(&path).expect("readable workflow");
        if let Err(error) = load_run_workflow(&bytes) {
            panic!("{} must load cleanly: {error}", path.display());
        }
    }
}

#[test]
fn feature_projects_onto_the_milestone_one_pipeline() {
    let loaded = load_run_workflow(shipped_text("feature.yaml").as_bytes()).expect("feature");
    assert_eq!(
        stage_pairs(&loaded),
        vec![
            ("inspect", "graph.retrieve"),
            ("acceptance", "verification.red"),
            ("implement", "agent.patch"),
            ("verify", "verification.independent"),
            ("repair", "agent.repair"),
            ("conclude", "evidence.finalize"),
        ],
        "agent.plan is dropped and tests.materialize runs as the RED gate"
    );
    assert!(loaded.approvals.is_empty());
    assert_eq!(loaded.workflow.retrieval.strategy, "three_graph");

    let patch = loaded.workflow.stage("agent.patch").expect("patch");
    assert_eq!(
        patch.model.as_deref(),
        Some("nemotron-3.5-super:120b-a12b-nvfp4")
    );
    assert_eq!(patch.request_timeout_s, Some(1800));
    assert_eq!(patch.keep_alive, Some(-1));
    assert_eq!(patch.max_attempts, Some(2));

    let repair = loaded.workflow.stage("agent.repair").expect("repair");
    assert_eq!(repair.when.as_deref(), Some("verification.failed"));
    assert_eq!(repair.retry_to.as_deref(), Some("verify"));
    assert_eq!(
        loaded
            .workflow
            .stage("evidence.finalize")
            .expect("finalize")
            .requires
            .as_deref(),
        Some("verification.passed")
    );
    assert!(loaded.workflow.requires_red());
}

/// A flow that asks for graphs keeps graph retrieval: the runner never downgrades it to lexical.
#[test]
fn hybrid_structural_and_three_graph_retrieval_keep_graph_retrieval() {
    let documentation =
        load_run_workflow(shipped_text("documentation.yaml").as_bytes()).expect("documentation");
    assert_eq!(documentation.workflow.retrieval.strategy, "three_graph");
    assert_eq!(documentation.workflow.retrieval.max_context_tokens, 12288);
    assert!(documentation.workflow.retrieval.require_provenance);

    let refactor = load_run_workflow(shipped_text("refactor.yaml").as_bytes()).expect("refactor");
    assert_eq!(refactor.workflow.retrieval.strategy, "three_graph");

    let feature = load_run_workflow(shipped_text("feature.yaml").as_bytes()).expect("feature");
    assert_eq!(feature.workflow.retrieval.strategy, "three_graph");
    assert!(feature.workflow.retrieval.require_provenance);

    let repair = load_run_workflow(shipped_text("bug-repair.yaml").as_bytes()).expect("bug-repair");
    assert_eq!(
        repair.workflow.retrieval.strategy, "lexical",
        "lexical stays lexical"
    );
}

#[test]
fn a_milestone_one_file_that_asks_for_three_graph_keeps_it() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1/workflow.yaml");
    let text = std::fs::read_to_string(&fixture).expect("fixture");
    let asked = text.replacen("strategy: lexical", "strategy: three_graph", 1);
    assert_ne!(asked, text, "the fixture asks for lexical retrieval");
    let loaded = load_run_workflow(asked.as_bytes()).expect("a Milestone 1 file loads");
    assert_eq!(loaded.workflow.retrieval.strategy, "three_graph");
}

#[test]
fn a_flow_approval_is_carried_to_the_runner() {
    let refactor = load_run_workflow(shipped_text("refactor.yaml").as_bytes()).expect("refactor");
    assert_eq!(refactor.approvals, vec!["implement".to_owned()]);
    assert!(refactor.workflow.requires_red());
}

#[test]
fn read_only_workflows_load_without_a_patch_stage() {
    for name in [
        "research.yaml",
        "independent-verification.yaml",
        "architecture-review.yaml",
        "security-review.yaml",
    ] {
        let loaded = load_run_workflow(shipped_text(name).as_bytes())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            loaded.workflow.stage("agent.patch").is_none(),
            "{name} has no patch stage, so read_inputs refuses to run it"
        );
        assert!(
            loaded.workflow.stage("verification.independent").is_some(),
            "{name}"
        );
        assert!(loaded.approvals.is_empty(), "{name}");
    }
}

#[test]
fn bug_repair_keeps_its_red_gate_and_repair_loop() {
    let loaded = load_run_workflow(shipped_text("bug-repair.yaml").as_bytes()).expect("bug-repair");
    let uses: Vec<&str> = loaded
        .workflow
        .stages
        .iter()
        .map(|stage| stage.uses.as_str())
        .collect();
    assert_eq!(
        uses,
        [
            "graph.retrieve",
            "verification.red",
            "agent.patch",
            "verification.independent",
            "agent.repair",
            "evidence.finalize",
        ]
    );
}

#[test]
fn a_flow_with_an_unknown_key_is_refused() {
    let typo = replace_once(
        &shipped_text("feature.yaml"),
        "max_total_attempts: 14",
        "max_total_attempts: 14, max_tokne: 1",
    );
    match load_run_workflow(typo.as_bytes()) {
        Err(WorkflowError::Parse(message)) => assert!(message.contains("max_tokne"), "{message}"),
        other => panic!("an unknown flow key must be refused: {other:?}"),
    }
}

#[test]
fn a_flow_that_drops_the_frozen_base_is_refused() {
    let weakened = replace_once(
        &shipped_text("bug-repair.yaml"),
        "freeze_base_revision: true",
        "freeze_base_revision: false",
    );
    match load_run_workflow(weakened.as_bytes()) {
        Err(WorkflowError::Policy(message)) => {
            assert!(message.contains("frozen base"), "{message}")
        }
        other => panic!("a flow that drops the frozen base must be refused: {other:?}"),
    }
}

#[test]
fn a_flow_with_another_policy_version_is_refused() {
    let other = replace_once(
        &shipped_text("feature.yaml"),
        "policy_version: molly-policy-v1",
        "policy_version: molly-policy-v0",
    );
    match load_run_workflow(other.as_bytes()) {
        Err(WorkflowError::Policy(message)) => {
            assert!(message.contains("policy_version"), "{message}")
        }
        other => panic!("another policy version must be refused: {other:?}"),
    }
}

#[test]
fn a_flow_stage_type_the_flow_loader_does_not_know_is_refused() {
    let unknown = replace_once(
        &shipped_text("feature.yaml"),
        "uses: verification.independent",
        "uses: verification.judge",
    );
    match load_run_workflow(unknown.as_bytes()) {
        Err(WorkflowError::Policy(message)) => {
            assert!(message.contains("unknown stage type"), "{message}")
        }
        other => panic!("an unknown stage type must be refused: {other:?}"),
    }
}

#[test]
fn milestone_one_rules_still_apply_after_projection() {
    // The flow loader accepts `requires: always`. The projection then has no
    // verification.passed gate on evidence.finalize, and the Milestone 1 rule refuses that.
    let ungated = replace_once(
        &shipped_text("feature.yaml"),
        "{ id: conclude, uses: evidence.finalize, requires: verification.passed }",
        "{ id: conclude, uses: evidence.finalize, requires: always }",
    );
    match load_run_workflow(ungated.as_bytes()) {
        Err(WorkflowError::Policy(message)) => {
            assert!(
                message.contains("evidence.finalize must require verification.passed"),
                "{message}"
            )
        }
        other => panic!("finalize without a verification gate must be refused: {other:?}"),
    }
}

#[test]
fn a_condition_the_runner_does_not_implement_is_refused() {
    let other_condition = replace_once(
        &shipped_text("feature.yaml"),
        "when: verification.failed, retry_to: verify",
        "when: stage.verify.passed, retry_to: verify",
    );
    match load_run_workflow(other_condition.as_bytes()) {
        Err(WorkflowError::Policy(message)) => {
            assert!(message.contains("when is not supported"), "{message}")
        }
        other => panic!("a repair gated on another condition must be refused: {other:?}"),
    }
}

#[test]
fn a_code_changing_flow_cannot_drop_its_reviewer() {
    let reviewed = replace_once(
        &shipped_text("feature.yaml"),
        "{ id: plan, uses: agent.plan,",
        "{ id: plan, uses: agent.review,",
    );
    match load_run_workflow(reviewed.as_bytes()) {
        Err(WorkflowError::Policy(message)) => {
            assert!(message.contains("has no Milestone 1 stage"), "{message}")
        }
        other => panic!("a reviewer in a code-changing flow must not be dropped: {other:?}"),
    }
}

#[test]
fn milestone_one_files_still_load_and_keep_their_strict_keys() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1/workflow.yaml");
    let text = std::fs::read_to_string(&fixture).expect("fixture");
    let loaded = load_run_workflow(text.as_bytes()).expect("the Milestone 1 fixture loads");
    assert!(loaded.approvals.is_empty());

    let unknown = text.replacen("version: 1", "version: 1\nbogus: 1", 1);
    match load_run_workflow(unknown.as_bytes()) {
        Err(WorkflowError::Parse(message)) => assert!(message.contains("bogus"), "{message}"),
        other => panic!("an unknown Milestone 1 key must be refused: {other:?}"),
    }

    let weakened = text.replacen(
        "freeze_base_revision: true",
        "freeze_base_revision: false",
        1,
    );
    match load_run_workflow(weakened.as_bytes()) {
        Err(WorkflowError::Policy(message)) => {
            assert!(message.contains("frozen base"), "{message}")
        }
        other => panic!("a Milestone 1 file without a frozen base must be refused: {other:?}"),
    }
}
