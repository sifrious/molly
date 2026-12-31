//! MME-10180: one ticket attempt recorded as a durable workflow, start through the 12 steps to complete.

use std::process::Command;

use serde_json::Value;

const STEPS: [&str; 12] = [
    "hypothesis",
    "evidence",
    "statement",
    "inventory",
    "fix",
    "system_check",
    "plan_comparison",
    "drafts",
    "publish",
    "monitor",
    "compare",
    "follow_up",
];

fn run(db: &str, args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_molly-workflows"))
        .args(args)
        .env("MOLLY_WORKFLOW_DB", db)
        .output()
        .expect("run molly-workflows");
    assert!(
        out.status.success(),
        "{args:?} failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
}

#[test]
fn a_ticket_attempt_is_one_durable_workflow_with_its_12_steps() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("workflows.sqlite");
    let db = db.to_str().expect("utf-8 path");

    let migrate = Command::new(env!("CARGO_BIN_EXE_molly-workflows"))
        .args(["migrate", "--no-interaction"])
        .env("MOLLY_WORKFLOW_DB", db)
        .output()
        .expect("migrate");
    assert!(
        migrate.status.success(),
        "{}",
        String::from_utf8_lossy(&migrate.stderr)
    );

    let started = run(
        db,
        &["workflow:start", "--ticket", "MME-10180", "--attempt", "1"],
    );
    assert_eq!(started["existing"], false);
    let again = run(
        db,
        &["workflow:start", "--ticket", "MME-10180", "--attempt", "1"],
    );
    assert_eq!(again["existing"], true);
    assert_eq!(again["run_id"], started["run_id"]);

    for step in STEPS {
        let reported = run(
            db,
            &[
                "workflow:step",
                "--ticket",
                "MME-10180",
                "--attempt",
                "1",
                "--step",
                step,
            ],
        );
        assert_eq!(reported["status"], "waiting", "{step}");
    }

    let done = run(
        db,
        &[
            "workflow:complete",
            "--ticket",
            "MME-10180",
            "--attempt",
            "1",
        ],
    );
    assert_eq!(done["status"], "completed");

    let shown = run(
        db,
        &[
            "workflow:attempt",
            "--ticket",
            "MME-10180",
            "--attempt",
            "1",
        ],
    );
    assert_eq!(shown["workflow"], "molly.ticket");
    assert_eq!(shown["status"], "completed");
    assert_eq!(shown["id"], started["run_id"]);
    let recorded: Vec<&str> = shown["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .filter(|s| s["kind"] == "step")
        .map(|s| s["name"].as_str().expect("name"))
        .collect();
    assert_eq!(recorded, STEPS);
}
