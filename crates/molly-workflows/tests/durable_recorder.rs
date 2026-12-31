//! MME-10180: MOLLY_DURABLE_WORKFLOWS on and off through the lanes' recorder.

use std::path::Path;
use std::process::Command;

fn run(case: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("python3")
        .arg("-B")
        .arg(root.join("scripts/workflows/test_durable_recorder.py"))
        .arg(case)
        .env("MOLLY_WORKFLOWS_BIN", env!("CARGO_BIN_EXE_molly-workflows"))
        .output()
        .expect("run recorder tests");
    assert!(
        out.status.success(),
        "{case} failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn durable_workflows_off_records_nothing() {
    run("DisabledRecorderTest");
}

#[test]
fn durable_workflows_on_records_runs_and_attempts() {
    run("EnabledRecorderTest");
}
