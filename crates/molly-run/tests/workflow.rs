//! The Milestone 1 workflow loader and lexical retrieval.

use std::path::{Path, PathBuf};

use molly_run::{WorkflowError, load_task, load_workflow, materialize, retrieve};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1")
}

fn workflow_text() -> String {
    std::fs::read_to_string(fixture().join("workflow.yaml")).expect("workflow")
}

/// The fixture without the request-limit keys it ships with.
fn workflow_without_request_limits() -> String {
    let text = workflow_text().replace(
        ", request_timeout_s: 1800, keep_alive: -1, warmup: true",
        "",
    );
    assert!(!text.contains("warmup"));
    text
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

/// The files in the base of a repository that `materialize` made.
fn files(repo: &Path) -> Vec<String> {
    molly_verify::base_files(repo, "HEAD").expect("the files of the base")
}

#[test]
fn the_pack_holds_the_authorized_file_and_its_tests_with_reasons() {
    let (task, _) = load_task(&fixture().join("task.json")).expect("task");
    let repo = molly_verify::scratch_dir("pack");
    materialize(&fixture().join("calc"), &repo).expect("repo");
    let (pack, dropped) = retrieve(&repo, &repo, &files(&repo), &task, 4096);
    let _ = std::fs::remove_dir_all(&repo);

    let paths: Vec<&str> = pack.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(paths, ["src/lib.rs", "tests/arith.rs"]);
    assert_eq!(pack[1].reason, "protected test file");
    assert!(dropped.is_empty());
}

/// The tests of a crate in a workspace are not in the `tests/` of the repository, and unit tests
/// are in no `tests/` at all.
#[test]
fn the_pack_shows_the_protected_tests_of_a_workspace_first() {
    let (mut task, _) = load_task(&fixture().join("task.json")).expect("task");
    let root = molly_verify::scratch_dir("workspace-pack");
    let (plain, repo) = (root.join("plain"), root.join("repo"));
    for (path, content) in [
        ("crates/calc/src/lib.rs", "pub fn add() {}"),
        ("crates/calc/src/sum/tests.rs", "no symbol"),
        ("crates/calc/tests/arith.rs", "no symbol"),
        ("crates/calc/tests/other.rs", "add()"),
        ("crates/calc/tests/unrelated.rs", "no symbol"),
        ("tests/a.rs", "add()"),
    ] {
        let path = plain.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, content).expect("write");
    }
    materialize(&plain, &repo).expect("repo");
    task.authorized_files = vec!["crates/calc/src/lib.rs".to_owned()];
    task.protected = ["crates/calc/src/sum/tests.rs", "crates/calc/tests/arith.rs"]
        .map(str::to_owned)
        .to_vec();
    let (pack, dropped) = retrieve(&repo, &repo, &files(&repo), &task, 4096);
    let _ = std::fs::remove_dir_all(&root);

    let paths: Vec<&str> = pack.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "crates/calc/src/lib.rs",
            "crates/calc/src/sum/tests.rs",
            "crates/calc/tests/arith.rs",
            "crates/calc/tests/other.rs",
            "tests/a.rs",
        ]
    );
    assert!(dropped.is_empty());
}

#[test]
fn the_pack_respects_its_token_budget() {
    let (task, _) = load_task(&fixture().join("task.json")).expect("task");
    let repo = molly_verify::scratch_dir("budget");
    materialize(&fixture().join("calc"), &repo).expect("repo");
    let (pack, dropped) = retrieve(&repo, &repo, &files(&repo), &task, 10);
    let _ = std::fs::remove_dir_all(&repo);

    assert!(pack.is_empty());
    assert_eq!(dropped.len(), 2);
}

#[test]
fn a_stage_with_zero_attempts_is_refused() {
    let text = workflow_text().replace("max_attempts: 2", "max_attempts: 0");

    assert!(
        matches!(refused(&text), WorkflowError::Policy(message) if message.contains("max_attempts"))
    );

    let text = workflow_text().replace(
        "retry_to: verify, max_attempts: 1",
        "retry_to: verify, max_attempts: 0",
    );

    assert!(
        matches!(refused(&text), WorkflowError::Policy(message) if message.contains("max_attempts"))
    );
}

#[test]
fn a_zero_context_budget_is_refused() {
    let text = workflow_text().replace("max_context_tokens: 4096", "max_context_tokens: 0");

    assert!(
        matches!(refused(&text), WorkflowError::Policy(message) if message.contains("max_context_tokens"))
    );
}

#[test]
fn duplicate_stages_are_refused() {
    let second_patch = workflow_text().replace(
        "  - { id: verify, uses: verification.independent }\n",
        "  - { id: verify, uses: verification.independent }\n  - { id: implement-again, uses: agent.patch, model: \"qwen2.5-coder:7b\" }\n",
    );

    assert!(
        matches!(refused(&second_patch), WorkflowError::Policy(message) if message.contains("duplicate"))
    );

    let same_id = workflow_text().replace("{ id: inspect,", "{ id: verify,");

    assert!(
        matches!(refused(&same_id), WorkflowError::Policy(message) if message.contains("duplicate"))
    );
}

#[test]
fn duplicate_stage_ids_are_compared_without_case_or_surrounding_space() {
    let folded = workflow_text().replace("{ id: conclude,", "{ id: Inspect,");

    assert!(
        matches!(refused(&folded), WorkflowError::Policy(message) if message.contains("duplicate"))
    );

    let padded = workflow_text().replace("{ id: conclude,", "{ id: \"inspect \",");

    assert!(
        matches!(refused(&padded), WorkflowError::Policy(message) if message.contains("duplicate"))
    );
}

#[test]
fn a_duplicate_stage_id_error_names_both_ids_in_quotes() {
    let padded = workflow_text().replace("{ id: conclude,", "{ id: \"inspect \",");
    let WorkflowError::Policy(message) = refused(&padded) else {
        panic!("expected a policy error");
    };

    assert!(
        message.contains("\"inspect \"") && message.contains("\"inspect\""),
        "both colliding ids should be quoted so trailing space is visible: {message}"
    );
}

#[test]
fn stored_stage_ids_and_retry_to_are_trimmed() {
    let text = workflow_text()
        .replace("{ id: inspect,", "{ id: \" inspect\",")
        .replace("retry_to: verify,", "retry_to: \" Verify\",");
    let workflow = load_workflow(text.as_bytes()).expect("padded unique ids still load");

    let inspect = workflow
        .stages
        .iter()
        .find(|stage| stage.uses == "graph.retrieve")
        .expect("inspect");
    assert_eq!(inspect.id, "inspect");

    let repair = workflow.stage("agent.repair").expect("repair");
    assert_eq!(repair.retry_to.as_deref(), Some("Verify"));
    assert_eq!(
        workflow
            .stage_by_id(repair.retry_to.as_deref().unwrap())
            .map(|stage| stage.id.as_str()),
        Some("verify")
    );
}

#[test]
fn a_non_ascii_stage_id_is_refused() {
    let text = workflow_text().replace("{ id: conclude,", "{ id: \"Straße\",");
    let WorkflowError::Policy(message) = refused(&text) else {
        panic!("expected a policy error");
    };

    assert!(
        message.contains("Straße")
            && (message.contains("ASCII")
                || message.contains("[A-Za-z0-9_-]")
                || message.contains("[a-z0-9_-]")),
        "the error should name the id and the ASCII rule: {message}"
    );
}

#[test]
fn retry_to_must_name_a_stage() {
    let text = workflow_text().replace("retry_to: verify,", "retry_to: missing,");
    let WorkflowError::Policy(message) = refused(&text) else {
        panic!("expected a policy error");
    };

    assert!(
        message.contains("retry_to"),
        "a dangling retry_to should be refused: {message}"
    );
}

#[test]
fn a_whitespace_only_stage_id_is_refused_with_the_id_as_written() {
    let text = workflow_text().replace("{ id: conclude,", "{ id: \"   \",");
    let WorkflowError::Policy(message) = refused(&text) else {
        panic!("expected a policy error");
    };

    assert!(
        message.contains("stage id \"   \" is empty after trimming"),
        "the original whitespace should stay visible in the error: {message}"
    );
}

#[test]
fn a_newline_in_a_stage_id_is_escaped_in_the_error() {
    let text = workflow_text().replace("{ id: conclude,", "{ id: \"inspect\\n\",");
    let WorkflowError::Policy(message) = refused(&text) else {
        panic!("expected a policy error");
    };

    assert!(
        !message.contains('\n'),
        "a raw newline must not split the error: {message:?}"
    );
    assert!(
        message.contains("\"inspect\\n\""),
        "the newline should be escaped the way Rust Debug quotes it: {message}"
    );
}

#[test]
fn a_tab_in_a_stage_id_is_escaped_in_the_error() {
    let text = workflow_text().replace("{ id: conclude,", "{ id: \"inspect\\t\",");
    let WorkflowError::Policy(message) = refused(&text) else {
        panic!("expected a policy error");
    };

    assert!(
        message.contains("\"inspect\\t\""),
        "the tab should be escaped the way Rust Debug quotes it: {message}"
    );
}

#[test]
fn a_whitespace_only_retry_to_is_refused_with_the_value_as_written() {
    let text = workflow_text().replace("retry_to: verify,", "retry_to: \"   \",");
    let WorkflowError::Policy(message) = refused(&text) else {
        panic!("expected a policy error");
    };

    assert!(
        message.contains("retry_to \"   \" is empty after trimming"),
        "the original whitespace should stay visible in the error: {message}"
    );
}

fn with_implement_keys(keys: &str) -> String {
    workflow_without_request_limits()
        .replace("max_attempts: 2 }", &format!("max_attempts: 2, {keys} }}"))
}

#[test]
fn request_limits_on_the_implement_stage_load() {
    let workflow = load_workflow(
        with_implement_keys("request_timeout_s: 1800, keep_alive: -1, warmup: true").as_bytes(),
    )
    .expect("loads");
    let stage = workflow.stage("agent.patch").expect("agent.patch");

    assert_eq!(stage.request_timeout_s, Some(1800));
    assert_eq!(stage.keep_alive, Some(-1));
    assert_eq!(stage.warmup, Some(true));
}

#[test]
/// Only the workflow file is checked here. That the shipped workflow really sends one
/// warm-up before the first attempt is checked end to end, against a fake Ollama, by
/// `the_shipped_workflow_warms_up_once_before_the_first_attempt_and_records_it` in
/// `molly-core/tests/run_e2e.rs`.
fn the_shipped_workflow_sets_warmup_keep_alive_and_a_1800_s_timeout() {
    let workflow = load_workflow(workflow_text().as_bytes()).expect("loads");
    let stage = workflow.stage("agent.patch").expect("agent.patch");

    assert_eq!(stage.request_timeout_s, Some(1800));
    assert_eq!(stage.keep_alive, Some(-1));
    assert_eq!(stage.warmup, Some(true));
}

#[test]
fn a_workflow_without_request_limits_leaves_them_unset() {
    let workflow = load_workflow(workflow_without_request_limits().as_bytes()).expect("loads");
    let stage = workflow.stage("agent.patch").expect("agent.patch");

    assert_eq!(stage.request_timeout_s, None);
    assert_eq!(stage.keep_alive, None);
    assert_eq!(stage.warmup, None);
}

#[test]
fn a_zero_request_timeout_is_refused() {
    let error = refused(&with_implement_keys("request_timeout_s: 0"));

    assert!(
        error
            .to_string()
            .contains("request_timeout_s must be at least 1"),
        "{error}"
    );
}

#[test]
fn a_keep_alive_below_minus_one_is_refused() {
    let error = refused(&with_implement_keys("keep_alive: -2"));

    assert!(
        error.to_string().contains("keep_alive must be -1"),
        "{error}"
    );
}

#[test]
fn a_request_timeout_above_24_hours_is_refused() {
    let error = refused(&with_implement_keys("request_timeout_s: 86401"));
    assert!(error.to_string().contains("at most 86400"), "{error}");

    assert!(load_workflow(with_implement_keys("request_timeout_s: 86400").as_bytes()).is_ok());
}

#[test]
fn request_keys_on_a_repair_stage_are_refused_instead_of_ignored() {
    let text = workflow_text().replace(
        "retry_to: verify, max_attempts: 1 }",
        "retry_to: verify, max_attempts: 1, keep_alive: -1 }",
    );
    let error = refused(&text);

    assert!(
        error.to_string().contains("agent.patch stage only"),
        "{error}"
    );
    assert!(error.to_string().contains("repair"), "{error}");
}

#[test]
fn a_workflow_says_what_the_loop_needs_to_know() {
    let workflow = load_workflow(workflow_text().as_bytes()).expect("loads");
    assert_eq!(workflow.model(), "nemotron-3.5-super:120b-a12b-nvfp4");
    assert_eq!(workflow.max_attempts(), 3, "two patches and one repair");
    assert!(workflow.warms_up());
    assert_eq!(workflow.request_timeout_s(), 1800);
    assert_eq!(workflow.keep_alive(), Some(-1));
}

#[test]
fn a_workflow_without_request_limits_gets_the_defaults() {
    let text = workflow_without_request_limits();
    let workflow = load_workflow(text.as_bytes()).expect("loads");
    assert!(!workflow.warms_up());
    assert_eq!(
        workflow.request_timeout_s(),
        molly_run::DEFAULT_REQUEST_TIMEOUT_S
    );
    assert_eq!(workflow.keep_alive(), None);
}

#[test]
fn a_stage_without_max_attempts_gives_one_patch_and_no_repair() {
    let attempts = |text: &str| {
        load_workflow(text.as_bytes())
            .expect("loads")
            .max_attempts()
    };
    let text = workflow_text();
    let one_patch = text.replace("max_attempts: 2, ", "");
    assert_ne!(one_patch, text);
    assert_eq!(attempts(&one_patch), 2, "one patch and one repair");
    let no_repair = one_patch.replace(", max_attempts: 1", "");
    assert_ne!(no_repair, one_patch);
    assert_eq!(attempts(&no_repair), 1);
    let start = text.find("  - { id: repair").expect("repair stage");
    let end = start + text[start..].find('\n').expect("line") + 1;
    let no_repair_stage = format!("{}{}", &text[..start], &text[end..]);
    assert_eq!(attempts(&no_repair_stage), 2);
}

#[test]
fn a_warm_up_that_is_switched_off_is_not_asked_for() {
    let text = workflow_text().replace("warmup: true", "warmup: false");
    assert!(!load_workflow(text.as_bytes()).expect("loads").warms_up());
}
