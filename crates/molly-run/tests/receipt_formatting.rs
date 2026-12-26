use std::path::{Path, PathBuf};

use molly_run::atomic::Effect;
use molly_run::atomic::effect;
use molly_run::atomic::receipt::receipt;
use molly_run::next::Conclusion;
use molly_run::plan::{Inputs, Plan};
use molly_run::{PackItem, entry, load_task, load_workflow};
use serde_json::{Value, json};

const BASE: &str = "0123456789abcdef0123456789abcdef01234567";
const SECRET: &str = "sk-live-secret9876543210abcdef123456";

fn standalone() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/standalone/cli-option")
}

fn fixture_plan() -> Plan {
    let (task, task_file) = load_task(&standalone().join("task.json")).expect("task");
    let workflow_file = std::fs::read(standalone().join("workflow.yaml")).expect("workflow");
    let item = |path: &str| PackItem {
        path: path.to_owned(),
        lines: None,
        reason: "fixture".to_owned(),
        content: std::fs::read_to_string(standalone().join("repo").join(path)).expect("file"),
    };
    Plan {
        run_id: "receipt-format-test".to_owned(),
        epoch: 1,
        inputs: Inputs {
            task,
            task_file,
            workflow: load_workflow(&workflow_file).expect("workflow"),
            workflow_file,
            consent: None,
        },
        base: BASE.to_owned(),
        pack: vec![item("src/lib.rs"), item("tests/cli.rs")],
        dropped: Vec::new(),
        missing_tests: Vec::new(),
        vendor_from_folder: false,
        evidence_pack: None,
        custom_steps: Vec::new(),
        preflight: Default::default(),
    }
}

fn sealed(seq: usize, body: Value) -> Value {
    entry::seal(body, seq, 1, 1000 + seq as u64, "")
}

#[test]
fn receipt_sorts_applies_deterministically_redacts_secrets_and_preserves_schema() {
    let plan = fixture_plan();
    let red_effect = Effect::Red {
        base: BASE.to_owned(),
    };
    let apply_2 = Effect::Apply {
        attempt: 2,
        code_sha256: "code-2".to_owned(),
    };
    let apply_1 = Effect::Apply {
        attempt: 1,
        code_sha256: "code-1".to_owned(),
    };

    let entries = vec![
        sealed(
            0,
            json!({"phase": "started", "task_sha256": "t0", "workflow_sha256": "w0"}),
        ),
        sealed(1, json!({"phase": "base_frozen", "base": BASE})),
        sealed(
            2,
            effect::result(
                &red_effect,
                &json!({
                    "verdict": {
                        "outcome": "FAIL",
                        "red": {
                            "meaningful": true,
                            "reason": format!("test failed with leaked key {SECRET}"),
                            "failing_tests": [format!("cli_test failed ({SECRET})")]
                        }
                    }
                }),
            ),
        ),
        sealed(
            12,
            effect::result(&apply_2, &json!({"diff_sha256": "sha-attempt-2"})),
        ),
        sealed(
            9,
            effect::result(&apply_1, &json!({"diff_sha256": "sha-attempt-1"})),
        ),
    ];

    let conclusion = Conclusion {
        verdict: json!({
            "outcome": "FAIL",
            "blockers": [format!("upstream error carrying {SECRET}")]
        }),
        diff: String::new(),
    };

    let doc = receipt(&plan, &entries, &conclusion);

    // Schema compatibility: top-level keys and 7 stage names intact.
    assert_eq!(doc["run"], "run:receipt-format-test");
    assert_eq!(doc["run_id"], "receipt-format-test");
    assert_eq!(doc["workflow"], plan.inputs.workflow.name);
    assert!(doc["reconciled"].is_object());
    let stages = doc["stages"].as_array().expect("stages array");
    let stage_names: Vec<&str> = stages
        .iter()
        .filter_map(|stage| stage["stage"].as_str())
        .collect();
    assert_eq!(
        stage_names,
        vec![
            "intake",
            "context",
            "red",
            "test_lock",
            "implement",
            "green",
            "receipt"
        ]
    );

    // Stable attempt/event order in implement.applies: (attempt 1, seq 9) before (attempt 2, seq 12).
    let applies = stages[4]["applies"].as_array().expect("applies array");
    assert_eq!(applies.len(), 2);
    assert_eq!(applies[0]["attempt"], 1);
    assert_eq!(applies[0]["seq"], 9);
    assert_eq!(applies[1]["attempt"], 2);
    assert_eq!(applies[1]["seq"], 12);

    // Redaction: secret token must never appear anywhere in the receipt output.
    let serialized = doc.to_string();
    assert!(
        !serialized.contains(SECRET),
        "secret leaked into receipt JSON: {serialized}"
    );
    let red_reason = stages[2]["reason"].as_str().expect("red reason");
    assert!(
        red_reason.contains("test failed with leaked key"),
        "non-secret text should be preserved, got: {red_reason}"
    );
    let blocker = stages[6]["blockers"][0].as_str().expect("blocker string");
    assert!(
        blocker.contains("upstream error carrying"),
        "non-secret blocker text should be preserved, got: {blocker}"
    );
}
