//! What a single dispatch of `molly.atomic-workflow.v1` (MME-9861) decides from its task, its
//! consent and its journal: the `workflow` section that is accepted, the consent that approves,
//! the order of its stages, what proves RED, the receipt, and the model request bracket. Nothing
//! here starts a process or asks a model.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use molly_run::atomic::gate::{context_entry, lock_entry};
use molly_run::atomic::{Effect, Gate, effect, gate, workflow};
use molly_run::command::Command;
use molly_run::dispatch::{Consent, read_consent};
use molly_run::next::Conclusion;
use molly_run::plan::{Inputs, Plan};
use molly_run::{RunError, entry, load_task, load_workflow, runid};
use molly_verify::{scratch_dir, sha256_hex};
use serde_json::{Value, json};

const BASE: &str = "0123456789abcdef0123456789abcdef01234567";
const SOURCE: &str = "89abcdef0123456789abcdef0123456789abcdef";
const VERIFICATION: &str = "fedcba9876543210fedcba9876543210fedcba98";
const CONTRACT: &str = "5d1c0ad5a2b8f6e4c3d9e7f1a0b2c4d6e8f0a1b3c5d7e9f1a2b4c6d8e0f2a4b6";
const PINNED: &str = "4691c7bb33bfc47018a7b437a6a4132f6598e121086db70ffd4346f3e0cc887f";
const WORKFLOW_ID: &str = "wf-unit-dispatch";

fn standalone() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/standalone/cli-option")
}

/// A directory of its own, removed at the end of a test.
struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        // Parallel tests can read the same clock, so a counter keeps their directories apart.
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let dir = scratch_dir(&format!("{label}-{}", MADE.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).expect("scratch");
        Self(dir)
    }

    fn write(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, value.to_string()).expect("write");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The task of the fixture as a dispatch at `boundary`, as Burdgen writes it.
fn task_json(boundary: &str) -> Value {
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(standalone().join("task.json")).expect("task"))
            .expect("json");
    let object = task.as_object_mut().expect("an object");
    object.shift_remove("test_contract");
    object.insert("repo".to_owned(), json!(standalone().join("repo")));
    object.insert("revision".to_owned(), json!(VERIFICATION));
    object.insert("required_tests".to_owned(), json!(["tests/cli.rs"]));
    object.insert(
        "workflow".to_owned(),
        json!({
            "id": WORKFLOW_ID,
            "mode": "red-to-green",
            "contract_sha256": CONTRACT,
            "source_revision": SOURCE,
            "stages": ["red", "freeze", "approve", "implement", "green", "receipt"],
            "approval_boundary": boundary,
            "protected_tests": [{"path": "tests/cli.rs", "sha256": PINNED}],
            "red": {"expect": "fail", "required_tests": ["tests/cli.rs"]},
        }),
    );
    task
}

fn load(task: &Value) -> Result<(molly_run::Task, Vec<u8>), RunError> {
    let scratch = Scratch::new("dispatch-task");
    load_task(&scratch.write("task.json", task))
}

/// The plan of one process of the dispatch, with the consent it was given.
fn plan(boundary: &str, consent: Option<Consent>) -> Plan {
    let (task, task_file) = load(&task_json(boundary)).expect("the task loads");
    let workflow_file = std::fs::read(standalone().join("workflow.yaml")).expect("workflow");
    Plan {
        run_id: "dispatch-unit".to_owned(),
        epoch: 1,
        inputs: Inputs {
            task,
            task_file,
            workflow: load_workflow(&workflow_file).expect("workflow"),
            workflow_file,
            consent,
        },
        base: BASE.to_owned(),
        pack: Vec::new(),
        dropped: Vec::new(),
        missing_tests: Vec::new(),
        vendor_from_folder: false,
        evidence_pack: None,
        custom_steps: Vec::new(),
        preflight: Default::default(),
    }
}

fn granted(contract: &str) -> Value {
    json!({
        "approval_ref": "burdgen:workflow-consent:7",
        "boundary": "human",
        "contract_sha256": contract,
        "granted_at": "2026-12-24T09:00:00Z",
        "granted_by": "reviewer:42",
        "workflow_id": WORKFLOW_ID,
    })
}

fn consent_of(document: &Value) -> Result<Consent, RunError> {
    let scratch = Scratch::new("dispatch-consent");
    let (task, _) = load(&task_json("human")).expect("task");
    read_consent(&scratch.write("consent.json", document), &task)
}

/// The digests of the protected files at the base, as this process and the verifier read them.
fn at_base() -> BTreeMap<String, Option<String>> {
    BTreeMap::from([
        ("Cargo.lock".to_owned(), Some("a".repeat(64))),
        ("Cargo.toml".to_owned(), Some("b".repeat(64))),
        ("tests/cli.rs".to_owned(), Some(PINNED.to_owned())),
    ])
}

fn failed(name: &str) -> Value {
    json!({"name": name, "status": "failed", "failure_class": "panic", "message": "boom", "duration_ms": null})
}

/// The verdict of a RED in which every case of the pinned test failed.
fn red_verdict(cases: Value, exit_code: i64) -> Value {
    json!({
        "mode": "red",
        "red": {
            "meaningful": true,
            "reason": "meaningful_red",
            "failing_tests": ["count_works"],
            "files": [{"path": "tests/cli.rs", "cases": cases}],
        },
        "protected_sha256": at_base(),
        "commands": [
            {"cmd": ["cargo", "fmt", "--check"], "kind": "gate", "exit_code": 0, "started_at": "2026-12-24T10:00:00.000Z", "finished_at": "2026-12-24T10:00:00.001Z"},
            {"cmd": ["cargo", "test", "--offline"], "exit_code": exit_code, "started_at": "2026-12-24T10:00:00.002Z", "finished_at": "2026-12-24T10:00:01.502Z"},
        ],
    })
}

fn append(entries: &mut Vec<Value>, body: Value) {
    let epoch = 1;
    entries.push(entry::seal(body, entries.len(), epoch, 1000, ""));
}

/// A journal up to the RED result of the dispatch.
fn up_to_red(plan: &Plan, verdict: &Value) -> Vec<Value> {
    let mut entries = Vec::new();
    append(&mut entries, json!({"phase": "base_frozen", "base": BASE}));
    append(&mut entries, context_entry(plan));
    let red = Effect::Red {
        base: BASE.to_owned(),
    };
    append(&mut entries, effect::intent(&red));
    append(
        &mut entries,
        effect::result(&red, &json!({ "verdict": verdict })),
    );
    entries
}

fn dispatch(plan: &Plan) -> &molly_run::dispatch::Dispatch {
    plan.inputs.task.workflow.as_ref().expect("a workflow")
}

/// The RED record of a verdict, as the run journals it.
fn red_entry(plan: &Plan, verdict: &Value) -> (Value, Vec<String>) {
    let record = workflow::red_record(plan, dispatch(plan), verdict, &at_base());
    let problems = workflow::red_problems(plan, dispatch(plan), &record);
    let phase = if problems.is_empty() {
        "red_proven"
    } else {
        "red_not_proven"
    };
    let mut entry = workflow::sealed(phase, record);
    entry["problems"] = json!(problems);
    (entry, problems)
}

#[test]
fn the_task_section_that_burdgen_writes_is_accepted() {
    let (task, _) = load(&task_json("human")).expect("the task loads");
    let dispatch = task.workflow.expect("a workflow");

    assert_eq!(dispatch.id, WORKFLOW_ID);
    assert_eq!(dispatch.contract_sha256, CONTRACT);
    assert_eq!(dispatch.approval_boundary.as_str(), "human");
    assert_eq!(
        dispatch.pinned(),
        BTreeMap::from([("tests/cli.rs".to_owned(), PINNED.to_owned())])
    );
}

/// A change to the task, as Burdgen must never send it.
type Change = fn(&mut Value);

#[test]
fn a_task_section_that_breaks_a_rule_is_refused() {
    let cases: [(&str, Change); 15] = [
        ("workflow.id", |task| task["workflow"]["id"] = json!("Wf")),
        ("workflow.mode", |task| {
            task["workflow"]["mode"] = json!("green-only")
        }),
        ("workflow.stages", |task| {
            task["workflow"]["stages"] =
                json!(["red", "approve", "freeze", "implement", "green", "receipt"]);
        }),
        ("workflow.contract_sha256", |task| {
            task["workflow"]["contract_sha256"] = json!("ABC");
        }),
        ("workflow.source_revision", |task| {
            task["workflow"]["source_revision"] = json!("main");
        }),
        ("verification revision", |task| {
            task.as_object_mut()
                .expect("object")
                .shift_remove("revision");
        }),
        ("Leave out test_contract", |task| {
            task["test_contract"] =
                json!({"approved_by": "x", "protected_sha256": {"tests/cli.rs": PINNED}});
        }),
        ("workflow.red.expect", |task| {
            task["workflow"]["red"]["expect"] = json!("pass")
        }),
        ("workflow.red.required_tests", |task| {
            task["workflow"]["red"]["required_tests"] = json!(["tests/other.rs"]);
        }),
        ("workflow.protected_tests is empty", |task| {
            task["workflow"]["protected_tests"] = json!([]);
        }),
        ("no entry of protected covers it", |task| {
            task["workflow"]["protected_tests"] = json!([{"path": "src/lib.rs", "sha256": PINNED}]);
        }),
        ("twice", |task| {
            let pinned = json!({"path": "tests/cli.rs", "sha256": PINNED});
            task["workflow"]["protected_tests"] = json!([pinned, pinned]);
        }),
        ("A digest is 64", |task| {
            task["workflow"]["protected_tests"][0]["sha256"] = json!("00");
        }),
        ("unknown field `consent`", |task| {
            task["workflow"]["consent"] = granted(CONTRACT);
        }),
        ("unknown variant `robot`", |task| {
            task["workflow"]["approval_boundary"] = json!("robot");
        }),
    ];
    for (expected, change) in cases {
        let mut task = task_json("human");
        change(&mut task);
        let error = load(&task).expect_err(expected).to_string();
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

#[test]
fn consent_for_exactly_this_contract_is_read_with_the_digest_of_its_file() {
    let document = granted(CONTRACT);
    let consent = consent_of(&document).expect("granted");

    assert_eq!(consent.approval_ref, "burdgen:workflow-consent:7");
    assert_eq!(
        consent.file_sha256,
        sha256_hex(document.to_string().as_bytes())
    );
    let mut stated = granted(CONTRACT);
    stated["state"] = json!("granted");
    assert!(consent_of(&stated).is_ok(), "a granted state is accepted");
}

#[test]
fn consent_for_another_contract_or_without_its_fields_is_refused() {
    let code = |document: Value| match consent_of(&document) {
        Err(RunError::Consent { code, .. }) => code,
        other => panic!("{other:?}"),
    };
    let with = |field: &str, value: Value| {
        let mut document = granted(CONTRACT);
        document[field] = value;
        document
    };

    assert_eq!(code(granted(&"0".repeat(64))), "consent_mismatch");
    assert_eq!(
        code(with("workflow_id", json!("wf-another-one"))),
        "consent_mismatch"
    );
    assert_eq!(code(with("approval_ref", json!(""))), "consent_invalid");
    assert_eq!(
        code(with("granted_at", json!("x".repeat(201)))),
        "consent_invalid"
    );
    assert_eq!(code(with("state", json!("revoked"))), "consent_invalid");
    assert_eq!(code(with("boundary", json!("fixture"))), "consent_invalid");
    assert_eq!(code(with("scope", json!("everything"))), "consent_invalid");

    let scratch = Scratch::new("dispatch-fixture-consent");
    let (task, _) = load(&task_json("fixture")).expect("task");
    let path = scratch.write("consent.json", &granted(CONTRACT));
    assert!(matches!(
        read_consent(&path, &task),
        Err(RunError::Consent {
            code: "consent_invalid",
            ..
        })
    ));
}

#[test]
fn the_stages_come_in_order_and_a_human_boundary_waits_for_consent() {
    let waiting = plan("human", None);
    let consented = plan(
        "human",
        Some(consent_of(&granted(CONTRACT)).expect("consent")),
    );
    let fixture = plan("fixture", None);
    let verdict = red_verdict(json!([failed("count_works"), failed("prints_count")]), 101);
    let mut entries = up_to_red(&waiting, &verdict);

    assert_eq!(gate(&waiting, &entries), Gate::RedRecord);
    let (red, problems) = red_entry(&waiting, &verdict);
    assert!(problems.is_empty(), "{problems:?}");
    append(&mut entries, red);
    assert_eq!(gate(&waiting, &entries), Gate::Lock);
    let receipt = entries[3].clone();
    append(&mut entries, lock_entry(&waiting, &receipt, &at_base()));
    assert_eq!(gate(&waiting, &entries), Gate::Freeze);
    let red_sha256 = workflow::red(&entries).expect("red")["record_sha256"]
        .as_str()
        .expect("digest")
        .to_owned();
    append(
        &mut entries,
        workflow::sealed(
            "contract_frozen",
            workflow::frozen_record(&waiting, dispatch(&waiting), &red_sha256),
        ),
    );

    assert_eq!(gate(&waiting, &entries), Gate::Await);
    assert_eq!(gate(&consented, &entries), Gate::Approve);
    assert_eq!(gate(&fixture, &entries), Gate::Approve);

    let frozen_sha256 = workflow::frozen(&entries).expect("frozen")["record_sha256"]
        .as_str()
        .expect("digest")
        .to_owned();
    append(
        &mut entries,
        workflow::awaiting_entry(dispatch(&waiting), &frozen_sha256),
    );
    assert!(workflow::awaiting(&entries));
    let consent = consented.inputs.consent.as_ref();
    let mut approved = workflow::sealed(
        "approved",
        workflow::approval_record(dispatch(&consented), &frozen_sha256, consent),
    );
    approved["consent"] = workflow::consent_entry(consent);
    append(&mut entries, approved);
    assert!(!workflow::awaiting(&entries));
    assert_eq!(
        gate(&waiting, &entries),
        Gate::Implement,
        "an approval is durable"
    );
    append(
        &mut entries,
        json!({"phase": "implementation_started", "approval_sha256": "x"}),
    );
    assert_eq!(gate(&waiting, &entries), Gate::Open);

    let approval = &workflow::approved(&entries).expect("approved")["record"];
    assert_eq!(approval["approved_by"], "consent");
    assert_eq!(approval["approval_ref"], "burdgen:workflow-consent:7");
    assert_eq!(approval["contract_frozen_sha256"], frozen_sha256.as_str());
    let fixture_approval = workflow::approval_record(dispatch(&fixture), &frozen_sha256, None);
    assert_eq!(fixture_approval["approved_by"], "fixture");
    assert_eq!(fixture_approval["approval_ref"], Value::Null);
}

#[test]
fn a_red_that_proves_nothing_ends_the_dispatch_as_red_not_proven() {
    let plan = plan("fixture", None);
    let verdict = red_verdict(
        json!([failed("count_works"), {"name": "greets_once", "status": "passed", "failure_class": null, "message": null, "duration_ms": 2}]),
        101,
    );
    let mut entries = up_to_red(&plan, &verdict);
    let (red, problems) = red_entry(&plan, &verdict);
    append(&mut entries, red);

    let Gate::Refuse(Conclusion { verdict, diff }) = gate(&plan, &entries) else {
        panic!("refused");
    };
    assert_eq!(verdict["outcome"], "RED_NOT_PROVEN");
    assert_eq!(verdict["task"], "standalone-cli-option-v1");
    assert_eq!(verdict["blockers"], json!(problems));
    assert!(diff.is_empty());
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("(\"partial\")")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("the case \"greets_once\"")),
        "{problems:?}"
    );
}

#[test]
fn a_red_in_which_nothing_ran_is_not_run() {
    let plan = plan("fixture", None);
    let verdict = json!({"red": {"meaningful": false, "reason": "red_not_run", "failing_tests": []}, "blockers": ["isolation_unavailable: x"]});
    let entries = up_to_red(&plan, &verdict);

    let Gate::Refuse(conclusion) = gate(&plan, &entries) else {
        panic!("refused");
    };
    assert_eq!(conclusion.verdict["outcome"], "NOT_RUN");
}

#[test]
fn the_red_rule_is_the_one_burdgen_applies() {
    let plan = plan("fixture", None);
    let problems = |change: &dyn Fn(&mut Value)| {
        let verdict = red_verdict(json!([failed("count_works")]), 101);
        let mut record = workflow::red_record(&plan, dispatch(&plan), &verdict, &at_base());
        change(&mut record);
        workflow::red_problems(&plan, dispatch(&plan), &record)
    };
    let first = |change: &dyn Fn(&mut Value)| problems(change).first().cloned().unwrap_or_default();

    assert_eq!(problems(&|_| {}), Vec::<String>::new());
    assert!(
        first(&|record| record["workflow_id"] = json!("wf-other-one"))
            .starts_with("red_record_invalid")
    );
    assert!(
        first(&|record| record["source_revision"] = json!(BASE)).starts_with("red_record_invalid")
    );
    assert!(
        first(&|record| record["tests"][0]["sha256"] = json!("0".repeat(64)))
            .starts_with("test_bytes_mismatch")
    );
    assert!(
        first(&|record| record["tests"] = json!([]))
            .starts_with("red_not_proven: RED was not proven for tests/cli.rs")
    );
    assert!(
        first(&|record| record["tests"][0]["cases"] = json!([])).starts_with("red_record_invalid")
    );
    assert!(
        first(&|record| record["tests"][0]["cases"][0]["failure_class"] = json!(" "))
            .starts_with("red_record_invalid")
    );
    assert!(
        first(&|record| record["tests"][0]["cases"][0]["duration_ms"] = json!(-1))
            .starts_with("red_record_invalid")
    );
    assert!(
        first(&|record| record["tests"][0]["cases"][0]["status"] = json!("errored"))
            .starts_with("red_not_proven")
    );
    for exit_code in [json!(0), json!(256), Value::Null] {
        let exit = exit_code.clone();
        assert!(
            first(&move |record| record["command"]["exit_code"] = exit.clone())
                .starts_with("red_not_proven"),
            "{exit_code}"
        );
    }
    assert!(first(&|record| record["outcome"] = json!("NOT_RED")).starts_with("red_not_proven"));
    assert!(
        first(&|record| record["command"]["cmd"] = json!([])).starts_with("red_record_invalid")
    );
    assert!(
        first(&|record| record["command"]["cmd"] = json!(["cargo", ""]))
            .starts_with("red_record_invalid")
    );
    assert!(
        first(&|record| record["command"]["started_at"] = json!("2026-12-24 10:00:00Z"))
            .starts_with("red_record_invalid")
    );
    assert!(
        first(&|record| record["command"]["finished_at"] = json!("2026-12-24T09:59:59Z"))
            .contains("finished before it started")
    );
}

#[test]
fn a_time_is_read_as_rfc_3339_in_utc_only() {
    let at = |text: &str| workflow::instant(&json!(text));

    assert_eq!(at("1970-01-01T00:00:00Z"), Some((0, 0)));
    assert_eq!(at("2026-12-24T10:00:00Z"), Some((1_798_106_400, 0)));
    assert_eq!(
        at("2026-12-24T10:00:00.003+00:00"),
        Some((1_798_106_400, 3_000_000))
    );
    assert_eq!(
        at("2000-02-29T23:59:59.123456789Z"),
        Some((951_868_799, 123_456_789))
    );
    for refused in [
        "2026-12-24t10:00:00Z",
        "2026-12-24T10:00:00z",
        "2026-12-24T10:00:00-00:00",
        "2026-12-24T10:00:00+01:00",
        "2026-12-24T10:00:60Z",
        "2026-02-30T10:00:00Z",
        "2100-02-29T10:00:00Z",
        "2026-12-24T10:00:00.Z",
        "2026-12-24T10:00:00.1234567890Z",
        "2026-12-24T10:00Z",
        "26-12-24T10:00:00Z",
    ] {
        assert_eq!(at(refused), None, "{refused}");
    }
    assert_eq!(workflow::instant(&json!(1)), None);
}

#[test]
fn the_receipt_binds_every_stage_by_the_bytes_of_its_file() {
    let plan = plan("fixture", None);
    let diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-a\n+b\n";
    let conclusion = Conclusion {
        verdict: json!({"outcome": "PASS", "blockers": []}),
        diff: diff.to_owned(),
    };
    let files: Vec<(String, Vec<u8>)> = [
        "workflow/red.json",
        "workflow/contract.json",
        "workflow/approval.json",
        "verdict.json",
    ]
    .iter()
    .map(|name| ((*name).to_owned(), name.as_bytes().to_vec()))
    .chain([("candidate.diff".to_owned(), diff.as_bytes().to_vec())])
    .collect();
    let mut entries = Vec::new();

    assert_eq!(
        workflow::receipt(&plan, &entries, &conclusion, &files),
        None
    );
    assert!(workflow::closing(&entries, &conclusion, &files).is_empty());

    append(&mut entries, json!({"phase": "implementation_started"}));
    let receipt = workflow::receipt(&plan, &entries, &conclusion, &files).expect("a receipt");
    let digest = |name: &str| sha256_hex(name.as_bytes());
    assert_eq!(
        receipt,
        json!({
            "schema": "molly.workflow-receipt.v1",
            "workflow_id": WORKFLOW_ID,
            "molly_run_id": "dispatch-unit",
            "task": "standalone-cli-option-v1",
            "contract_sha256": CONTRACT,
            "source_revision": SOURCE,
            "verification_revision": VERIFICATION,
            "diff_sha256": sha256_hex(diff.as_bytes()),
            "changed_paths": ["src/lib.rs"],
            "stages": {
                "red": digest("workflow/red.json"),
                "contract": digest("workflow/contract.json"),
                "approval": digest("workflow/approval.json"),
                "green": digest("verdict.json"),
            },
            "outcome": "PASS",
        })
    );

    let mut with_receipt = files.clone();
    with_receipt.push(("workflow/receipt.json".to_owned(), b"receipt".to_vec()));
    let closing = workflow::closing(&entries, &conclusion, &with_receipt);
    assert_eq!(
        closing,
        [
            json!({"phase": "green_verified", "outcome": "PASS", "verdict_sha256": digest("verdict.json")}),
            json!({"phase": "receipt_written", "receipt_sha256": sha256_hex(b"receipt")}),
        ]
    );
    for entry in closing {
        append(&mut entries, entry);
    }
    assert!(
        workflow::closing(&entries, &conclusion, &with_receipt).is_empty(),
        "a process that concludes again writes them once"
    );
    let failed = Conclusion {
        verdict: json!({"outcome": "FAIL"}),
        diff: String::new(),
    };
    let mut started = Vec::new();
    append(&mut started, json!({"phase": "implementation_started"}));
    assert_eq!(
        workflow::closing(&started, &failed, &files)[0]["phase"],
        "green_failed"
    );
    let receipt = workflow::receipt(&plan, &started, &failed, &files).expect("a receipt");
    assert_eq!(receipt["changed_paths"], json!([]));
    assert_eq!(receipt["outcome"], "FAIL");
}

#[test]
fn a_model_request_with_a_durable_answer_is_owed_only_its_response() {
    let command = Command::ModelRequest {
        tier: None,
        attempt: 1,
        stage: "patch".to_owned(),
        prompt_sha256: "p".repeat(64),
    };
    let id = workflow::request_id(&command, 1);
    assert_eq!(id, "model-001-e1");
    assert_eq!(workflow::request_id(&command, 2), "model-001-e2");

    let mut entries = Vec::new();
    append(&mut entries, entry::intent(&command));
    append(&mut entries, workflow::model_request(&id, &command));
    assert_eq!(
        workflow::owed_response(&entries),
        None,
        "no answer, no response"
    );

    append(
        &mut entries,
        entry::result(&command, &json!({"response": "x"})),
    );
    assert_eq!(
        workflow::owed_response(&entries),
        Some(workflow::model_response(&id))
    );

    append(&mut entries, workflow::model_response(&id));
    assert_eq!(workflow::owed_response(&entries), None);
}

#[test]
fn the_journal_takes_the_stage_entries_and_refuses_an_edited_record() {
    let line = |entries: &[Value]| -> String {
        let mut text = String::new();
        let mut previous = String::new();
        for (seq, body) in entries.iter().enumerate() {
            let sealed = entry::seal(body.clone(), seq, 1, 1000, &previous);
            let line = sealed.to_string();
            previous = sha256_hex(line.as_bytes());
            text.push_str(&line);
            text.push('\n');
        }
        text
    };
    let record = json!({"stage": "red", "workflow_id": WORKFLOW_ID});
    let bodies = [
        workflow::sealed("red_proven", record.clone()),
        json!({"phase": "model_request", "request_id": "model-001-e1"}),
        json!({"phase": "model_response", "request_id": "model-001-e1"}),
        json!({"phase": "receipt_written", "receipt_sha256": "r"}),
    ];

    assert_eq!(
        entry::read(&line(&bodies), "r")
            .expect("read")
            .entries
            .len(),
        4
    );

    let mut edited = workflow::sealed("red_proven", record);
    edited["record"]["workflow_id"] = json!("wf-someone-else");
    let error = entry::read(&line(&[edited]), "r").expect_err("refused");
    assert!(error.contains("record digest does not match"), "{error}");
}

#[test]
fn a_dispatch_without_a_run_id_always_finds_the_same_run() {
    let id = runid::of_workflow(WORKFLOW_ID, CONTRACT);

    assert_eq!(id, runid::of_workflow(WORKFLOW_ID, CONTRACT));
    assert_ne!(id, runid::of_workflow(WORKFLOW_ID, &"0".repeat(64)));
    assert_eq!(runid::valid(&id).expect("valid"), id);
    assert_eq!(id.len(), 35);
}
