//! The Milestone 1 workflow loader and lexical retrieval.

use std::path::PathBuf;

use molly_run::{WorkflowError, extract_code, load_task, load_workflow, materialize, retrieve};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1")
}

fn workflow_text() -> String {
    std::fs::read_to_string(fixture().join("workflow.yaml")).expect("workflow")
}

fn refused(text: &str) -> WorkflowError {
    load_workflow(text.as_bytes()).expect_err("workflow must be refused")
}

#[test]
fn the_fixture_workflow_loads() {
    let workflow = load_workflow(workflow_text().as_bytes()).expect("loads");

    assert_eq!(workflow.name, "m1-bug-repair");
    assert_eq!(
        workflow
            .stage("agent.patch")
            .and_then(|stage| stage.max_attempts),
        Some(2)
    );
}

#[test]
fn a_workflow_without_independent_verification_is_refused() {
    let text = workflow_text().replace("  - { id: verify, uses: verification.independent }\n", "");

    assert!(
        matches!(refused(&text), WorkflowError::Policy(message) if message.contains("verification.independent"))
    );
}

#[test]
fn finalizing_without_a_pass_is_refused() {
    let text = workflow_text().replace(", requires: verification.passed", "");

    assert!(
        matches!(refused(&text), WorkflowError::Policy(message) if message.contains("verification.passed"))
    );
}

#[test]
fn hosted_inference_is_refused() {
    let text = workflow_text().replace("inference: local-only", "inference: hosted");

    assert!(matches!(refused(&text), WorkflowError::Policy(_)));
}

#[test]
fn unprotected_tests_are_refused() {
    let text = workflow_text().replace("protect_tests: true", "protect_tests: false");

    assert!(matches!(refused(&text), WorkflowError::Policy(_)));
}

#[test]
fn unknown_keys_and_stage_types_are_refused() {
    assert!(matches!(
        refused(&format!("{}skip_verification: true\n", workflow_text())),
        WorkflowError::Parse(_)
    ));
    assert!(matches!(
        refused(&workflow_text().replace("uses: graph.retrieve", "uses: shell.exec")),
        WorkflowError::Policy(_)
    ));
}

#[test]
fn the_pack_holds_the_authorized_file_and_its_tests_with_reasons() {
    let (task, _) = load_task(&fixture().join("task.json")).expect("task");
    let repo = molly_verify::scratch_dir("pack");
    materialize(&fixture().join("calc"), &repo).expect("repo");
    let (pack, dropped) = retrieve(&repo, &task, 4096);
    let _ = std::fs::remove_dir_all(&repo);

    let paths: Vec<&str> = pack.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(paths, ["src/lib.rs", "tests/arith.rs"]);
    assert!(pack[1].reason.contains("`add`"));
    assert!(dropped.is_empty());
}

#[test]
fn the_pack_respects_its_token_budget() {
    let (task, _) = load_task(&fixture().join("task.json")).expect("task");
    let repo = molly_verify::scratch_dir("budget");
    materialize(&fixture().join("calc"), &repo).expect("repo");
    let (pack, dropped) = retrieve(&repo, &task, 10);
    let _ = std::fs::remove_dir_all(&repo);

    assert!(pack.is_empty());
    assert_eq!(dropped.len(), 2);
}

#[test]
fn code_is_taken_from_the_first_fence_only() {
    assert_eq!(
        extract_code("Here:\n```rust\nfn a() {}\n```\nmore\n```\nx\n```").as_deref(),
        Some("fn a() {}\n")
    );
    assert_eq!(extract_code("no code here"), None);
    assert_eq!(extract_code("```rust\n\n```"), None);
}
