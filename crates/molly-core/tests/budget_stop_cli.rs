//! `molly-core run` on a task whose attempts are spent: exit code 5, a `stop` in the run
//! summary (contracts/wave0/exit-codes.json), and no request to a model.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

#[test]
fn a_spent_task_exits_five_with_its_stop_on_stdout() {
    let root = std::env::temp_dir().join(format!("molly-core-budget-{}", std::process::id()));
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
        // Nobody listens here: a request would end the run as local_model_unavailable.
        .args(["--ollama", "http://127.0.0.1:1", "--run-id", "again"])
        .env("MOLLY_HOME", root.join("molly-home"))
        .output()
        .expect("molly-core");
    assert_eq!(
        output.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let summary: Value = serde_json::from_slice(&output.stdout).expect("one JSON document");
    assert_eq!(summary["schema_version"], "run-result.v1");
    assert_eq!(summary["verdict"], "NOT_RUN");
    assert_eq!(summary["stop"]["reason"], "task_attempts_exhausted");
    assert!(summary["stop"]["fingerprint"]["digest"].is_string());
    assert_eq!(summary["model_requests"], 0);
    let _ = std::fs::remove_dir_all(&root);
}
