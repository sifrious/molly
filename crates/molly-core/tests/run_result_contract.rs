//! What `molly-core run` prints, against `contracts/wave0/schemas/run-result.schema.json`: a
//! passing run, a budget stop (exit 5) and a gate refusal from `--handoff` (exit 6). Every model
//! is a fake on a loopback address.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use jsonschema::{Retrieve, Uri};
use serde_json::Value;
use support::{FIXED, Reply, Run, fake_ollama};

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

fn assert_run_result(document: &Value) {
    let validator = jsonschema::options()
        .with_retriever(Schemas)
        .build(&wave0("schemas/run-result.schema.json"))
        .expect("run-result schema compiles");
    let errors: Vec<String> = validator
        .iter_errors(document)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{document}");
}

#[test]
fn a_passing_run_prints_a_valid_run_result() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("contract-pass", &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_run_result(&summary);
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn a_budget_stop_prints_a_valid_run_result() {
    let root = std::env::temp_dir().join(format!("molly-core-contract-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures");
    let earlier = root.join("state/out-of-attempts");
    std::fs::create_dir_all(&earlier).expect("dir");
    std::fs::copy(
        fixtures.join("recorded/out-of-attempts/journal.jsonl"),
        earlier.join("journal.jsonl"),
    )
    .expect("journal");
    std::fs::copy(fixtures.join("m1/task.json"), earlier.join("task.json")).expect("task");
    // It exists, so the task is bound to the state root of this test, in this home only.
    let home = root.join("molly-home");
    std::fs::create_dir_all(&home).expect("Molly home");
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .env("MOLLY_HOME", root.join("molly-home")) // ledger of this test only, not ~/.molly
        .args(["run", "--task"])
        .arg(fixtures.join("m1/task.json"))
        .arg("--workflow")
        .arg(fixtures.join("m1/workflow.yaml"))
        .arg("--evidence")
        .arg(root.join("evidence"))
        .arg("--state")
        .arg(root.join("state"))
        .args(["--ollama", "http://127.0.0.1:1", "--run-id", "again"])
        .env("MOLLY_HOME", &home)
        .output()
        .expect("molly-core");
    assert_eq!(output.status.code(), Some(5));
    let summary: Value = serde_json::from_slice(&output.stdout).expect("one JSON document");
    assert_run_result(&summary);
    let _ = std::fs::remove_dir_all(&root);
}

/// A hand-off whose task is not the task file is refused before the run starts: exit 6, the
/// `gate_refusal` document, no request and no state. The gate reads the hand-off before it
/// reads any decisions log, so this test never reads the account's gate home.
#[test]
fn a_handoff_for_another_task_is_refused_with_exit_six() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let mut run = Run::new("contract-gate", &model.url);
    let handoff = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/wave0/fixtures/handoff/minimal.json");
    run.extra = vec!["--handoff".to_owned(), handoff.display().to_string()];
    let (code, document) = run.once();
    assert_eq!(code, 6, "{document}");
    assert_eq!(document["error"], "gate_refused");
    assert_eq!(document["code"], "TEST_NOT_LOCKED");
    // The refusal names the gate folder the run reads, the same real path capabilities prints.
    let gate_home = molly_gate::gate::this_users_gate_home().expect("the account's home");
    assert_eq!(document["gate_home"], gate_home.to_string_lossy().as_ref());
    assert_run_result(&document);
    assert_eq!(model.hits(), 0);
    assert!(!run.root.join("state").exists());
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn an_unreadable_handoff_stops_the_run_with_exit_one() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let mut run = Run::new("contract-gate-missing", &model.url);
    run.extra = vec![
        "--handoff".to_owned(),
        run.root.join("no-such-handoff.json").display().to_string(),
    ];
    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    assert_eq!(model.hits(), 0);
    let _ = std::fs::remove_dir_all(&run.root);
}
