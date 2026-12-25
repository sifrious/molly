//! What an atomic task decides from its journal alone (MME-9517): the gate before the model,
//! what settles the effects of a dead process, the test lock, the budget, and the conclusion.
//! Nothing here starts a process, opens a run or asks a model.

use std::path::{Path, PathBuf};

use molly_run::atomic::{
    Effect, Gate, MAX_LOST, conclude, diff_paths, exhausted, gate, guard, lock_problems,
};
use molly_run::atomic::{effect, gate::context_entry, gate::lock_entry, receipt};
use molly_run::command::Command;
use molly_run::next::{Action, Conclusion};
use molly_run::plan::{Inputs, Plan};
use molly_run::{PackItem, entry, load_task, load_workflow};
use serde_json::{Value, json};

const BASE: &str = "0123456789abcdef0123456789abcdef01234567";

fn standalone() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/standalone/cli-option")
}

/// The plan of the fixture `cli-option` in the process with this epoch.
fn plan(epoch: u64) -> Plan {
    let (task, task_file) = load_task(&standalone().join("task.json")).expect("task");
    let workflow_file = std::fs::read(standalone().join("workflow.yaml")).expect("workflow");
    let item = |path: &str| PackItem {
        path: path.to_owned(),
        lines: None,
        reason: "fixture".to_owned(),
        content: std::fs::read_to_string(standalone().join("repo").join(path)).expect("file"),
    };
    Plan {
        run_id: "atomic-unit".to_owned(),
        epoch,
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

/// The same plan with the m1 workflow, which has no RED stage.
fn legacy_plan() -> Plan {
    let mut plan = plan(1);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1/workflow.yaml");
    let workflow_file = std::fs::read(path).expect("workflow");
    plan.inputs.workflow = load_workflow(&workflow_file).expect("workflow");
    plan.inputs.workflow_file = workflow_file;
    plan
}

fn approved(plan: &Plan) -> Value {
    let contract = plan.inputs.task.test_contract.as_ref().expect("contract");
    json!(contract.protected_sha256)
}

fn append(entries: &mut Vec<Value>, epoch: u64, body: Value) {
    let sealed = entry::seal(body, entries.len(), epoch, 1000, "");
    entries.push(sealed);
}

/// A journal up to the frozen base.
fn frozen() -> Vec<Value> {
    let mut entries = Vec::new();
    append(
        &mut entries,
        1,
        json!({"phase": "base_frozen", "base": BASE}),
    );
    entries
}

fn red_verdict(plan: &Plan, meaningful: bool, reason: &str) -> Value {
    json!({
        "mode": "red",
        "frozen_base": BASE,
        "red": {"meaningful": meaningful, "reason": reason, "failing_tests": ["count_is_parsed_before_or_after_the_name"]},
        "protected_sha256": approved(plan),
        "blockers": [],
    })
}

/// A journal with the context, a RED of this kind and, when it counts, the lock.
fn locked(plan: &Plan) -> Vec<Value> {
    let mut entries = frozen();
    append(&mut entries, 1, context_entry(plan));
    let red = Effect::Red {
        base: BASE.to_owned(),
    };
    append(&mut entries, 1, effect::intent(&red));
    let result = effect::result(
        &red,
        &json!({"verdict": red_verdict(plan, true, "meaningful_red")}),
    );
    append(&mut entries, 1, result.clone());
    let at_base: std::collections::BTreeMap<String, Option<String>> =
        serde_json::from_value(approved(plan)).expect("digests");
    append(&mut entries, 1, lock_entry(plan, &result, &at_base));
    entries
}

fn model_request(attempt: usize) -> Value {
    let command = Command::ModelRequest {
        tier: None,
        attempt,
        stage: "implement".to_owned(),
        prompt_sha256: format!("{attempt:064}"),
    };
    json!({"phase": "intent", "command": command.kind(), "inputs": command.inputs()})
}

#[test]
fn a_workflow_without_red_is_never_gated_or_changed() {
    let plan = legacy_plan();
    assert!(!plan.inputs.workflow.requires_red());
    let entries = frozen();
    assert_eq!(gate(&plan, &entries), Gate::Open);
    let action = Action::Ask {
        command: Command::Conclude,
        prompt: String::new(),
    };
    assert_eq!(guard(&plan, &entries, action.clone()), action);
    let conclusion = Conclusion {
        verdict: json!({"outcome": "PASS", "blockers": []}),
        diff: "diff --git a/tests/arith.rs b/tests/arith.rs\n".to_owned(),
    };
    assert_eq!(conclude(&plan, &entries, conclusion.clone()), conclusion);
    assert!(receipt::files(&plan, &entries, &conclusion).is_empty());
}

#[test]
fn the_gate_asks_for_the_context_then_red_then_the_lock() {
    let plan = plan(1);
    let mut entries = frozen();
    assert_eq!(gate(&plan, &entries), Gate::Context);

    append(&mut entries, 1, context_entry(&plan));
    let red = Effect::Red {
        base: BASE.to_owned(),
    };
    assert_eq!(gate(&plan, &entries), Gate::Red(red.clone()));

    append(&mut entries, 1, effect::intent(&red));
    let result = effect::result(
        &red,
        &json!({"verdict": red_verdict(&plan, true, "meaningful_red")}),
    );
    append(&mut entries, 1, result);
    assert_eq!(gate(&plan, &entries), Gate::Lock);

    assert_eq!(gate(&plan, &locked(&plan)), Gate::Open);
}

#[test]
fn a_red_that_does_not_count_ends_the_run_before_the_model() {
    for reason in [
        "red_base_passes",
        "red_build_failed",
        "red_unreliable",
        "red_not_run",
    ] {
        let plan = plan(1);
        let mut entries = frozen();
        append(&mut entries, 1, context_entry(&plan));
        let red = Effect::Red {
            base: BASE.to_owned(),
        };
        append(&mut entries, 1, effect::intent(&red));
        let verdict = red_verdict(&plan, false, reason);
        append(
            &mut entries,
            1,
            effect::result(&red, &json!({"verdict": verdict})),
        );

        let Gate::Refuse(conclusion) = gate(&plan, &entries) else {
            panic!("{reason} was not refused");
        };
        assert_eq!(conclusion.verdict["outcome"], "NOT_RUN");
        let first = conclusion.verdict["blockers"][0].as_str().expect("blocker");
        assert!(first.starts_with(&format!("{reason}: ")), "{first}");
        assert!(conclusion.diff.is_empty());
    }
}

#[test]
fn a_lock_fails_when_it_is_empty_disputed_unapproved_or_not_the_approved_one() {
    let digest = "a".repeat(64);
    let other = "b".repeat(64);
    let lock = |at_base: Value, verifier: Value, approved: Value| json!({"protected_sha256": at_base, "verifier_protected_sha256": verifier, "approved_sha256": approved});
    let files = json!({"tests/cli.rs": digest});

    assert!(lock_problems(&lock(files.clone(), files.clone(), files.clone())).is_empty());
    let empty = lock_problems(&lock(json!({}), json!({}), json!({})));
    assert!(empty[0].starts_with("test_lock_empty"), "{empty:?}");
    let disputed = lock_problems(&lock(
        files.clone(),
        json!({"tests/cli.rs": other}),
        files.clone(),
    ));
    assert_eq!(
        disputed,
        [
            "test_lock_disagreement: the verifier and the run read different protected files at the base: tests/cli.rs"
        ]
    );
    let unapproved = lock_problems(&lock(files.clone(), files.clone(), Value::Null));
    assert_eq!(unapproved.len(), 1);
    assert!(
        unapproved[0].contains(&format!("tests/cli.rs={digest}")),
        "{unapproved:?}"
    );
    let changed = lock_problems(&lock(
        files.clone(),
        files.clone(),
        json!({"tests/cli.rs": other}),
    ));
    assert!(
        changed[0].starts_with("test_contract_mismatch: tests/cli.rs has SHA-256"),
        "{changed:?}"
    );
    let more = lock_problems(&lock(
        files.clone(),
        files,
        json!({"tests/cli.rs": digest, "Cargo.toml": digest}),
    ));
    assert!(
        more[0].contains("Cargo.toml is in the approved contract and not protected"),
        "{more:?}"
    );
}

#[test]
fn an_effect_of_a_dead_process_is_settled_once_and_stops_the_run_the_second_time() {
    let plan = plan(2);
    let mut entries = locked(&plan);
    let apply = Effect::Apply {
        attempt: 1,
        code_sha256: "c".repeat(64),
    };
    append(&mut entries, 1, effect::intent(&apply));

    let Gate::Settle(settled) = gate(&plan, &entries) else {
        panic!("the lost apply was not settled");
    };
    assert_eq!(settled, effect::interrupted(&apply, 1));
    append(&mut entries, 2, settled);
    assert_eq!(gate(&plan, &entries), Gate::Open, "settled once is enough");

    // The next process loses it again.
    let plan = Plan { epoch: 3, ..plan };
    append(&mut entries, 2, effect::intent(&apply));
    let Gate::Settle(settled) = gate(&plan, &entries) else {
        panic!("the second loss was not settled");
    };
    assert_eq!(settled["lost_epoch"], 2);
    append(&mut entries, 3, settled);
    let Gate::Refuse(conclusion) = gate(&plan, &entries) else {
        panic!("an effect lost {MAX_LOST} times did not stop the run");
    };
    assert_eq!(conclusion.verdict["outcome"], "NOT_RUN");
    assert!(
        conclusion.verdict["blockers"][0]
            .as_str()
            .is_some_and(|blocker| blocker.starts_with("effect_lost_repeatedly: the apply effect")),
        "{}",
        conclusion.verdict
    );
}

#[test]
fn a_lost_verification_is_reconciled_and_never_read_as_a_verdict() {
    let plan = plan(2);
    let mut entries = locked(&plan);
    let verify = Command::Verify {
        attempt: 1,
        diff_sha256: "d".repeat(64),
    };
    append(
        &mut entries,
        1,
        json!({"phase": "intent", "command": verify.kind(), "inputs": verify.inputs()}),
    );

    let Gate::Settle(settled) = gate(&plan, &entries) else {
        panic!("the lost verification was not settled");
    };
    assert_eq!(settled["phase"], "reconciled");
    assert_eq!(settled["effect"], "verify");
    assert_eq!(settled["lost_epoch"], 1);
    assert!(settled.get("verdict").is_none());
    append(&mut entries, 2, settled);
    assert_eq!(gate(&plan, &entries), Gate::Open);
}

#[test]
fn an_apply_that_changed_a_protected_file_ends_the_run() {
    let plan = plan(1);
    let mut entries = locked(&plan);
    let apply = Effect::Apply {
        attempt: 1,
        code_sha256: "c".repeat(64),
    };
    append(&mut entries, 1, effect::intent(&apply));
    let mut after = approved(&plan);
    after["tests/cli.rs"] = json!("e".repeat(64));
    let result = json!({"diff": "x", "diff_sha256": "x", "protected_sha256": after});
    append(&mut entries, 1, effect::result(&apply, &result));

    let Gate::Refuse(conclusion) = gate(&plan, &entries) else {
        panic!("a changed protected file was not refused");
    };
    assert_eq!(conclusion.verdict["outcome"], "FAIL");
    assert!(
        conclusion.verdict["blockers"][0]
            .as_str()
            .is_some_and(|blocker| blocker.ends_with("differ from the lock: tests/cli.rs")),
        "{}",
        conclusion.verdict
    );
}

#[test]
fn lost_model_requests_count_against_the_budget() {
    let plan = plan(3);
    assert_eq!(plan.inputs.workflow.max_attempts(), 3);
    let mut entries = locked(&plan);
    for attempt in 1..=2 {
        append(&mut entries, attempt, model_request(attempt as usize));
    }
    assert_eq!(exhausted(&plan, &entries), None);
    append(&mut entries, 3, model_request(1));
    assert_eq!(
        exhausted(&plan, &entries).as_deref(),
        Some("budget_exhausted: 3 of 3 model requests sent, lost requests included")
    );
    let ask = Action::Ask {
        command: Command::ModelRequest {
            tier: None,
            attempt: 1,
            stage: "implement".to_owned(),
            prompt_sha256: "f".repeat(64),
        },
        prompt: "prompt".to_owned(),
    };
    let Action::Conclude(conclusion) = guard(&plan, &entries, ask) else {
        panic!("a request over the budget was sent");
    };
    assert_eq!(conclusion.verdict["outcome"], "NOT_RUN");
    assert_eq!(
        conclusion.verdict["blockers"],
        json!([
            "no_valid_patch",
            "budget_exhausted: 3 of 3 model requests sent, lost requests included"
        ])
    );
}

#[test]
fn a_conclusion_can_lose_a_pass_and_never_gain_one() {
    let plan = plan(1);
    let entries = locked(&plan);

    let protected = Conclusion {
        verdict: json!({"outcome": "PASS", "blockers": []}),
        diff: "diff --git a/tests/cli.rs b/tests/cli.rs\n".to_owned(),
    };
    let concluded = conclude(&plan, &entries, protected);
    assert_eq!(concluded.verdict["outcome"], "FAIL");
    assert_eq!(concluded.verdict["verifier_outcome"], "PASS");
    let blockers = concluded.verdict["blockers"].to_string();
    assert!(
        blockers.contains("the diff changes the protected file tests/cli.rs"),
        "{blockers}"
    );
    assert!(blockers.contains("no verification receipt"), "{blockers}");

    let unauthorized = Conclusion {
        verdict: json!({"outcome": "PASS", "blockers": []}),
        diff: "diff --git a/src/main.rs b/src/main.rs\n".to_owned(),
    };
    let concluded = conclude(&plan, &entries, unauthorized);
    assert_eq!(concluded.verdict["outcome"], "FAIL");
    assert!(
        concluded.verdict["blockers"]
            .to_string()
            .contains("unauthorized_file")
    );

    for outcome in ["FAIL", "NOT_RUN", "REVIEW_REQUIRED"] {
        let conclusion = Conclusion {
            verdict: json!({"outcome": outcome, "blockers": ["something"]}),
            diff: String::new(),
        };
        assert_eq!(
            conclude(&plan, &entries, conclusion).verdict["outcome"],
            outcome
        );
    }
}

#[test]
fn effects_have_stable_ids_and_read_back_from_the_journal() {
    let apply = Effect::Apply {
        attempt: 2,
        code_sha256: "c".repeat(64),
    };
    let red = Effect::Red {
        base: BASE.to_owned(),
    };
    assert_eq!(apply.id("run-a"), apply.id("run-a"));
    assert_ne!(apply.id("run-a"), apply.id("run-b"));
    assert_ne!(apply.id("run-a"), red.id("run-a"));
    for effect in [apply, red] {
        assert_eq!(
            Effect::parse(&effect::intent(&effect)),
            Some(effect.clone())
        );
        let result = effect::result(&effect, &json!({"ok": true}));
        assert_eq!(Effect::parse(&result), Some(effect.clone()));
        assert!(
            Command::parse(&result).is_none(),
            "a run without RED never reads it"
        );
    }
}

#[test]
fn the_paths_of_a_diff_include_both_sides_of_a_rename() {
    let diff = "diff --git a/src/lib.rs b/src/lib.rs\n+x\ndiff --git a/src/old.rs b/src/new.rs\nrename from src/old.rs\n";
    assert_eq!(diff_paths(diff), ["src/lib.rs", "src/old.rs", "src/new.rs"]);
    assert!(diff_paths("").is_empty());
}
