//! What a model's reply may write in an atomic task: the size limit, the scope of the task and the
//! stage profile hold there as they do in the loop, and a refused reply leaves the candidate as it
//! was and never reaches the verifier.

mod support;

use serde_json::{Value, json};
use support::standalone::{answer, document, edit, own_copy, reference};
use support::{Reply, Run, fake_ollama};

const FIXTURE: &str = "cli-option";
const RUNTIME: &str = "runtime: { execution: native-rust, inference: local-only, durable: true }";

/// The fixture as a `workflow.v1` run with these keys added to `runtime` and to the patch stage.
fn v1(run: &Run, runtime: &str, implement: &str) {
    edit(
        run,
        "workflow.yaml",
        "version: 1\n",
        "schema_version: workflow.v1\nversion: 1\n",
    );
    edit(
        run,
        "workflow.yaml",
        RUNTIME,
        &RUNTIME.replace("durable: true", &format!("durable: true{runtime}")),
    );
    edit(
        run,
        "workflow.yaml",
        "warmup: true }",
        &format!("warmup: true{implement} }}"),
    );
}

/// Give the task a second authorized file, so a reply names its files.
fn two_files(run: &Run) {
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&run.task).expect("task")).expect("json");
    task["authorized_files"] = json!(["src/lib.rs", "src/extra.rs"]);
    std::fs::write(&run.task, task.to_string()).expect("task");
}

fn envelope(path: &str) -> Reply {
    let files = json!({"summary": "Change it.", "files": [{"path": path, "content": "// x\n"}]});
    answer(format!("```json\n{files}\n```\n"))
}

/// The run fails because its one reply was refused for `reason`: nothing was written and the
/// verifier was not asked about it.
fn assert_refused(run: &Run, reason: &str) {
    let (exit, summary) = run.once();
    assert_eq!(summary["verdict"], "FAIL", "{summary}");
    assert_eq!(exit, 1, "{summary}");
    let verdict = document(run, "verdict.json");
    let blockers = verdict["blockers"].to_string();
    assert!(
        blockers.contains("apply_refused: ") && blockers.contains(reason),
        "{blockers}"
    );
    let journal = run.journal();
    let apply = journal
        .iter()
        .find(|entry| entry["phase"] == "result" && !entry["result"]["refused"].is_null())
        .unwrap_or_else(|| panic!("no refused apply: {journal:?}"));
    assert_eq!(apply["result"]["diff"], "", "nothing was written");
    assert!(
        !journal
            .iter()
            .any(|entry| entry["phase"] == "intent" && entry["command"] == "verify"),
        "the verifier was asked"
    );
}

#[test]
fn a_file_over_the_size_limit_is_not_written() {
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let run = own_copy(FIXTURE, "apply-size", &model.url);
    v1(&run, ", max_file_bytes: 64", "");
    assert_refused(&run, "file_too_large: src/lib.rs");
}

#[test]
fn a_file_the_stage_profile_leaves_out_is_not_written() {
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let run = own_copy(FIXTURE, "apply-profile", &model.url);
    v1(
        &run,
        "",
        ", profile: { model_source: stage, tools: [], write_paths: [\"docs/**\"], token_cap: null, output_schema: molly.patch.v1 }",
    );
    assert_refused(&run, "not_writable: src/lib.rs");
}

#[test]
fn a_reply_that_names_a_file_out_of_scope_writes_nothing() {
    for (run_id, path, reason) in [
        (
            "apply-protected",
            "tests/cli.rs",
            "protected_path: tests/cli.rs",
        ),
        (
            "apply-outside",
            "../outside.rs",
            "path_escape: ../outside.rs",
        ),
        ("apply-unlisted", "src/main.rs", "src/main.rs"),
    ] {
        let model = fake_ollama(vec![envelope(path)]);
        let run = own_copy(FIXTURE, run_id, &model.url);
        two_files(&run);
        assert_refused(&run, reason);
        assert!(!run.root.join("outside.rs").exists());
    }
}
