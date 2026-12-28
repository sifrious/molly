//! Every workflow in `crates/molly-run/workflows/` goes through `molly-core run` with the M1
//! fixture task. Each file must get past workflow loading. A MOLLY-FLOW file is never reported as
//! "does not parse" or as a policy breach. The expected outcome of each file is listed below, so a
//! change in the runner shows up here.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const UNREACHABLE_OLLAMA: &str = "http://127.0.0.1:9";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run")
}

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "molly-core-workflow-files-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn run_on(workflow: &Path, scratch: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .env("MOLLY_HOME", scratch.join("molly-home")) // ledger of this test only, not ~/.molly
        .arg("run")
        .arg("--task")
        .arg(root().join("fixtures/m1/task.json"))
        .arg("--workflow")
        .arg(workflow)
        .arg("--evidence")
        .arg(scratch.join("evidence"))
        .arg("--state")
        .arg(scratch.join("state"))
        .args(["--ollama", UNREACHABLE_OLLAMA])
        // It does not exist, so nothing is bound and a refused run writes nothing at all.
        .env("MOLLY_HOME", scratch.join("molly-home"))
        .output()
        .expect("molly-core runs")
}

fn assert_loads(output: &Output, shown: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("does not parse") && !stderr.contains("MOLLY-FLOW"),
        "{shown}: {stderr}"
    );
}

#[test]
fn molly_core_run_loads_every_shipped_workflow() {
    let dir = root().join("workflows");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("workflows directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "yaml")
        })
        .collect();
    files.sort();
    assert_eq!(files.len(), 9, "the nine shipped workflows: {files:?}");

    let scratch = scratch("shipped");
    for file in &files {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .expect("name");
        let run = scratch.join(name);
        let output = run_on(file, &run);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_loads(&output, name);
        match name {
            // The lexical patch workflows get past loading and retrieval, and run until the model
            // is unreachable.
            "bug-repair.yaml" | "test-generation.yaml" => {
                assert_eq!(output.status.code(), Some(3), "{name}: {stdout}{stderr}");
                assert!(
                    stdout.contains("\"verdict\":\"NOT_RUN\""),
                    "{name}: {stdout}"
                );
                assert!(!stderr.contains("knowledge store"), "{name}: {stderr}");
            }
            // The documentation and feature workflows ask for graph retrieval (hybrid and
            // three_graph). No knowledge store exists for this run, so the runner refuses them
            // before anything is made instead of running them on lexical retrieval.
            "documentation.yaml" | "feature.yaml" => {
                assert_eq!(output.status.code(), Some(1), "{name}: {stdout}{stderr}");
                assert!(
                    stderr.contains("knowledge_store_missing"),
                    "{name}: {stderr}"
                );
                assert!(
                    !run.join("state").exists(),
                    "{name}: a refused run writes nothing"
                );
            }
            // The refactor workflow waits for a person's approval. The fixture task approves itself,
            // so the runner refuses before anything is made.
            "refactor.yaml" => {
                assert_eq!(output.status.code(), Some(1), "{name}: {stderr}");
                assert!(
                    stderr.contains("waits for a person's approval before implement"),
                    "{name}: {stderr}"
                );
                assert!(
                    !run.join("state").exists(),
                    "{name}: a refused run writes nothing"
                );
            }
            // The read-only workflows have no patch stage, so the runner refuses them.
            _ => {
                assert_eq!(output.status.code(), Some(1), "{name}: {stderr}");
                assert!(stderr.contains("no agent.patch stage"), "{name}: {stderr}");
                assert!(
                    !run.join("state").exists(),
                    "{name}: a refused run writes nothing"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn molly_core_run_refuses_a_malformed_flow_file_with_the_flow_error() {
    let text = std::fs::read_to_string(root().join("workflows/feature.yaml")).expect("feature");
    let typo = text.replace(
        "max_total_attempts: 14",
        "max_total_attempts: 14, max_tokne: 1",
    );
    assert_ne!(typo, text);

    let scratch = scratch("malformed");
    let file = scratch.join("feature-typo.yaml");
    std::fs::write(&file, typo).expect("write the malformed workflow");
    let output = run_on(&file, &scratch.join("run"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("does not parse"), "{stderr}");
    assert!(stderr.contains("max_tokne"), "{stderr}");
    assert!(
        !scratch.join("run/state").exists(),
        "a refused run writes nothing"
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn molly_core_run_still_refuses_an_unknown_key_in_a_milestone_one_file() {
    let text = std::fs::read_to_string(root().join("fixtures/m1/workflow.yaml")).expect("fixture");
    let unknown = text.replacen("version: 1", "version: 1\nbogus: 1", 1);

    let scratch = scratch("m1-unknown");
    let file = scratch.join("workflow.yaml");
    std::fs::write(&file, unknown).expect("write the workflow");
    let output = run_on(&file, &scratch.join("run"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("does not parse"), "{stderr}");
    assert!(stderr.contains("bogus"), "{stderr}");
    let _ = std::fs::remove_dir_all(&scratch);
}
