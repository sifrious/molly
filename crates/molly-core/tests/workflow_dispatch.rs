//! A single dispatch of `molly.atomic-workflow.v1` (MME-9861) through the real `molly-core run`.
//!
//! The fixture `cli-option` becomes a Git repository with two commits: the original source, and
//! the verification revision that adds the protected test. The task carries the `workflow`
//! section that Burdgen's `MollyWorkflowContract::taskSection()` writes, and consent arrives as
//! `--consent` in the shape of `consentDocument()`.
//!
//! The evidence is checked here by the rules that Burdgen applies to the same bytes, written out
//! again in this file: `MollyRedRecord` for `workflow/red.json`, and `MollyWorkflowEvidence` for the
//! frozen contract, the approval, the journal's stage order, the model request bracket and
//! `workflow/receipt.json`.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use molly_verify::sha256_hex;
use serde_json::{Value, json};
use support::standalone::{bundle, crashed_after, document, fixture, own_copy, reference};
use support::{FakeOllama, Run, fake_ollama};

const FIXTURE: &str = "cli-option";
const WORKFLOW_ID: &str = "wf-standalone-cli-option-1";
const CONTRACT: &str = "5d1c0ad5a2b8f6e4c3d9e7f1a0b2c4d6e8f0a1b3c5d7e9f1a2b4c6d8e0f2a4b6";
const OTHER_CONTRACT: &str = "0000000000000000000000000000000000000000000000000000000000000001";
/// The tests of the fixture that fail on its original source.
const FAILING: [&str; 2] = [
    "count_is_parsed_before_or_after_the_name",
    "the_binary_prints_the_greeting_count_times_and_exits_0",
];
/// The journal phases of a finished dispatch, in the order `MollyWorkflowEvidence` checks them.
const PHASES: [&str; 6] = [
    "red_proven",
    "contract_frozen",
    "approved",
    "implementation_started",
    "green_verified",
    "receipt_written",
];

/// What the protected test of the verification revision holds.
#[derive(Clone, Copy)]
enum Tests {
    /// Only the tests that fail on the original source.
    Failing,
    /// Every test of the fixture: three of them pass on the original source.
    Whole,
}

/// A run of one dispatch, with the revisions and the pinned digest of its protected test.
struct Dispatch {
    run: Run,
    source: String,
    verification: String,
    pinned: String,
}

/// Git in `dir`, with a fixed author and date.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_DATE", "2026-12-12T12:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-12-12T12:00:00Z")
        .output()
        .expect("git runs");
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

/// The protected test with only the tests named in `keep`, and everything before the first test.
fn only(text: &str, keep: &[&str]) -> String {
    let mut parts = text.split("\n#[test]\n");
    let mut kept = vec![parts.next().expect("a preamble").to_owned()];
    kept.extend(
        parts
            .filter(|part| {
                keep.iter()
                    .any(|name| part.starts_with(&format!("fn {name}(")))
            })
            .map(str::to_owned),
    );
    kept.join("\n#[test]\n")
}

/// A dispatch of the fixture at the `boundary`. `implemented` puts the reference implementation
/// into the original source, so its tests already pass there.
fn dispatch(
    run_id: &'static str,
    ollama: &str,
    boundary: &str,
    tests: Tests,
    implemented: bool,
) -> Dispatch {
    let run = own_copy(FIXTURE, run_id, ollama);
    let repo = run.task.with_file_name("repo");
    let test_path = repo.join("tests/cli.rs");
    let whole = std::fs::read_to_string(&test_path).expect("cli.rs");
    std::fs::remove_file(&test_path).expect("remove cli.rs");
    if implemented {
        let reply = fixture(FIXTURE).dir.join("reply.rs");
        std::fs::copy(reply, repo.join("src/lib.rs")).expect("lib.rs");
    }
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "original source"]);
    let source = git(&repo, &["rev-parse", "HEAD"]);
    let protected = match tests {
        Tests::Failing => only(&whole, &FAILING),
        Tests::Whole => whole,
    };
    std::fs::write(&test_path, &protected).expect("cli.rs");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "protected tests"]);
    let verification = git(&repo, &["rev-parse", "HEAD"]);
    let pinned = sha256_hex(protected.as_bytes());

    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&run.task).expect("task")).expect("json");
    let object = task.as_object_mut().expect("an object");
    object.shift_remove("test_contract");
    object.insert("revision".to_owned(), json!(verification));
    object.insert("required_tests".to_owned(), json!(["tests/cli.rs"]));
    object.insert(
        "workflow".to_owned(),
        json!({
            "id": WORKFLOW_ID,
            "mode": "red-to-green",
            "contract_sha256": CONTRACT,
            "source_revision": source,
            "stages": ["red", "freeze", "approve", "implement", "green", "receipt"],
            "approval_boundary": boundary,
            "protected_tests": [{"path": "tests/cli.rs", "sha256": pinned}],
            "red": {"expect": "fail", "required_tests": ["tests/cli.rs"]},
        }),
    );
    std::fs::write(&run.task, serde_json::to_vec_pretty(&task).expect("bytes")).expect("task");
    // The workflow section alone makes the task atomic: the workflow file has no RED stage.
    let workflow = std::fs::read_to_string(&run.workflow).expect("workflow");
    let workflow: String = workflow
        .lines()
        .filter(|line| !line.contains("verification.red"))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&run.workflow, workflow).expect("workflow");
    Dispatch {
        run,
        source,
        verification,
        pinned,
    }
}

/// The consent that Burdgen writes with `consentDocument()`, canonical, beside the run.
fn consent(run: &Run, name: &str, document: &Value) -> PathBuf {
    let path = run.root.join(name);
    std::fs::create_dir_all(&run.root).expect("root");
    std::fs::write(&path, document.to_string()).expect("consent");
    path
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

/// One invocation with `--consent` when a path is given, and its stdout as JSON.
fn invoke(run: &Run, consent: Option<&Path>) -> (i32, Value) {
    let mut command = run.command();
    if let Some(path) = consent {
        command.arg("--consent").arg(path);
    }
    let output = command.output().expect("molly-core runs");
    let document = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        json!({"stdout": String::from_utf8_lossy(&output.stdout), "stderr": String::from_utf8_lossy(&output.stderr)})
    });
    (output.status.code().unwrap_or(-1), document)
}

fn journal_text(run: &Run) -> String {
    std::fs::read_to_string(run.state().join("journal.jsonl")).unwrap_or_default()
}

fn phases(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| {
            let entry: Value = serde_json::from_str(line).expect("a journal line");
            entry["phase"].as_str().unwrap_or_default().to_owned()
        })
        .collect()
}

/// Every file of a bundle by its path inside it, and the digests that `bundle.sha256` lists.
/// The manifest lists every file and each digest is that of the file.
fn manifest(dir: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(dir.join("bundle.sha256")).expect("bundle.sha256");
    let mut listed = BTreeMap::new();
    for line in text.lines() {
        let (digest, name) = line.split_once("  ").expect("digest  name");
        let bytes = std::fs::read(dir.join(name)).unwrap_or_else(|_| panic!("{name}"));
        assert_eq!(sha256_hex(&bytes), digest, "{name}");
        listed.insert(name.to_owned(), digest.to_owned());
    }
    let mut on_disk = Vec::new();
    files_below(dir, Path::new(""), &mut on_disk);
    on_disk.retain(|name| name != "bundle.sha256");
    on_disk.sort();
    assert_eq!(
        on_disk,
        listed.keys().cloned().collect::<Vec<_>>(),
        "every file is listed"
    );
    listed
}

fn files_below(dir: &Path, inside: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir.join(inside)).expect("a directory") {
        let entry = entry.expect("an entry");
        let path = inside.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            files_below(dir, &path, found);
        } else {
            found.push(path.to_string_lossy().into_owned());
        }
    }
}

/// `MollyRedRecord::TIMESTAMP_PATTERN`, read as seconds and nanoseconds.
fn instant(value: &Value) -> Option<(u64, u32)> {
    let text = value.as_str()?;
    let rest = text
        .strip_suffix('Z')
        .or_else(|| text.strip_suffix("+00:00"))?;
    let (date, time) = rest.split_once('T')?;
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let digits = |part: &str, length: usize| {
        part.len() == length && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    let date: Vec<&str> = date.split('-').collect();
    let clock: Vec<&str> = clock.split(':').collect();
    let well_formed = date.len() == 3
        && digits(date[0], 4)
        && digits(date[1], 2)
        && digits(date[2], 2)
        && clock.len() == 3
        && clock.iter().all(|part| digits(part, 2))
        && fraction.len() <= 9
        && fraction.bytes().all(|byte| byte.is_ascii_digit())
        && (fraction.is_empty() == !time.contains('.'));
    if !well_formed {
        return None;
    }
    let number = |part: &str| part.parse::<u64>().ok();
    let (hour, minute, second) = (number(clock[0])?, number(clock[1])?, number(clock[2])?);
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let day = number(date[2])?;
    let seconds = (number(date[0])? * 372 + number(date[1])? * 31 + day) * 86_400
        + hour * 3_600
        + minute * 60
        + second;
    Some((seconds, format!("{fraction:0<9}").parse().ok()?))
}

/// `MollyRedRecord::verify`, for a record that has to prove RED.
fn assert_red_proven(red: &Value, dispatch: &Dispatch) {
    assert_eq!(red["stage"], "red");
    assert_eq!(red["workflow_id"], WORKFLOW_ID);
    assert_eq!(red["source_revision"], dispatch.source.as_str());
    assert_eq!(red["verification_revision"], dispatch.verification.as_str());
    let tests = red["tests"].as_array().expect("a list of tests");
    assert_eq!(tests.len(), 1, "{red}");
    let test = &tests[0];
    assert_eq!(test["path"], "tests/cli.rs");
    assert_eq!(test["sha256"], dispatch.pinned.as_str());
    assert_eq!(test["result"], "failed");
    let cases = test["cases"].as_array().expect("cases");
    let names: Vec<&str> = cases
        .iter()
        .filter_map(|case| case["name"].as_str())
        .collect();
    assert_eq!(names, FAILING);
    for case in cases {
        assert_eq!(case["status"], "failed", "{case}");
        let class = case["failure_class"].as_str().expect("a failure class");
        assert!(!class.trim().is_empty());
        assert!(case["message"].is_null() || case["message"].is_string());
        assert!(case["duration_ms"].is_null() || case["duration_ms"].is_u64());
    }
    assert_eq!(red["outcome"], "RED");
    let command = &red["command"];
    let exit = command["exit_code"].as_i64().expect("an exit code");
    assert!((1..=255).contains(&exit), "{command}");
    let argv = command["cmd"].as_array().expect("cmd");
    assert!(!argv.is_empty());
    assert!(
        argv.iter()
            .all(|word| word.as_str().is_some_and(|word| !word.is_empty()))
    );
    let started = instant(&command["started_at"]).expect("started_at in RFC 3339 UTC");
    let finished = instant(&command["finished_at"]).expect("finished_at in RFC 3339 UTC");
    assert!(finished >= started, "{command}");
}

/// The open model requests of a journal, as `MollyWorkflowEvidence::openModelRequests` finds
/// them, after it checked the chain of every line.
fn open_model_requests(text: &str) -> Vec<String> {
    let mut previous = String::new();
    let mut open: Vec<String> = Vec::new();
    for (seq, line) in text.lines().enumerate() {
        let entry: Value = serde_json::from_str(line).expect("json");
        assert_eq!(entry["seq"], seq, "the chain at line {seq}");
        assert_eq!(
            entry["prev_sha256"],
            previous.as_str(),
            "the chain at line {seq}"
        );
        previous = sha256_hex(line.as_bytes());
        let request = entry["request_id"]
            .as_str()
            .unwrap_or("(unnamed)")
            .to_owned();
        match entry["phase"].as_str() {
            Some("model_request") => open.push(request),
            Some("model_response") => open.retain(|known| *known != request),
            _ => {}
        }
    }
    open
}

/// The whole flow of a human boundary, once for every test that looks at it: the run waits, a
/// consent for another contract is refused, consent resumes it to PASS, and it is replayed.
struct Flow {
    dispatch: Dispatch,
    model: FakeOllama,
    waiting: (i32, Value),
    waiting_journal: String,
    waiting_files: BTreeMap<String, String>,
    waiting_hits: (usize, usize),
    refused: (i32, Value),
    refused_journal: String,
    waiting_again: (i32, Value),
    waiting_again_journal: String,
    waiting_again_hits: (usize, usize),
    resumed: (i32, Value),
    resumed_hits: usize,
    resumed_journal: String,
    replayed: (i32, Value),
    replayed_journal: String,
    replayed_hits: usize,
}

fn flow() -> &'static Flow {
    static FLOW: OnceLock<Flow> = OnceLock::new();
    FLOW.get_or_init(|| {
        let model = fake_ollama(vec![reference(FIXTURE)]);
        let dispatch = dispatch("dispatch-human", &model.url, "human", Tests::Failing, false);
        let run = &dispatch.run;

        let waiting = invoke(run, None);
        let waiting_journal = journal_text(run);
        let waiting_files = manifest(&bundle(run));
        let waiting_hits = (model.hits(), model.warmups());

        let other = consent(run, "other.json", &granted(OTHER_CONTRACT));
        let refused = invoke(run, Some(&other));
        let refused_journal = journal_text(run);

        let waiting_again = invoke(run, None);
        let waiting_again_journal = journal_text(run);
        let waiting_again_hits = (model.hits(), model.warmups());

        let granted_path = consent(run, "consent.json", &granted(CONTRACT));
        let resumed = invoke(run, Some(&granted_path));
        let resumed_hits = model.hits();
        let resumed_journal = journal_text(run);

        let replayed = invoke(run, Some(&granted_path));
        let replayed_journal = journal_text(run);
        let replayed_hits = model.hits();
        Flow {
            dispatch,
            model,
            waiting,
            waiting_journal,
            waiting_files,
            waiting_hits,
            refused,
            refused_journal,
            waiting_again,
            waiting_again_journal,
            waiting_again_hits,
            resumed,
            resumed_hits,
            resumed_journal,
            replayed,
            replayed_journal,
            replayed_hits,
        }
    })
}

#[test]
fn a_human_boundary_stops_after_red_and_the_frozen_contract_without_asking_the_model() {
    let flow = flow();
    let (code, summary) = &flow.waiting;

    assert_eq!(*code, 3, "{summary}");
    assert_eq!(summary["verdict"], "AWAITING_APPROVAL");
    assert_eq!(summary["workflow_id"], WORKFLOW_ID);
    assert_eq!(summary["model_requests"], 0);
    assert_eq!(flow.waiting_hits, (0, 0), "no model request and no warm-up");
    let phases = phases(&flow.waiting_journal);
    for phase in [
        "red_proven",
        "test_locked",
        "contract_frozen",
        "awaiting_approval",
    ] {
        assert!(
            phases.iter().any(|known| known == phase),
            "{phase}: {phases:?}"
        );
    }
    for phase in [
        "approved",
        "implementation_started",
        "model_request",
        "warmup",
    ] {
        assert!(
            !phases.iter().any(|known| known == phase),
            "{phase}: {phases:?}"
        );
    }
    assert_eq!(
        flow.waiting_files.keys().collect::<Vec<_>>(),
        [
            "task.json",
            "verdict.json",
            "workflow.yaml",
            "workflow/contract.json",
            "workflow/red.json"
        ]
    );
}

#[test]
fn consent_for_another_contract_digest_is_refused_and_changes_nothing() {
    let flow = flow();
    let (code, document) = &flow.refused;

    assert_eq!(*code, 2, "{document}");
    assert_eq!(document["error"], "consent_mismatch");
    let message = document["message"].as_str().expect("a message");
    assert!(
        message.contains(OTHER_CONTRACT) && message.contains(CONTRACT),
        "{message}"
    );
    assert_eq!(
        flow.refused_journal, flow.waiting_journal,
        "the journal is as it was"
    );
}

#[test]
fn a_waiting_run_started_again_without_consent_waits_again_without_red() {
    let flow = flow();
    let (code, summary) = &flow.waiting_again;

    assert_eq!(*code, 3, "{summary}");
    assert_eq!(summary["verdict"], "AWAITING_APPROVAL");
    assert_eq!(summary["resumed"], true);
    assert_eq!(flow.waiting_again_hits, (0, 0));
    assert!(
        flow.waiting_again_journal
            .starts_with(&flow.refused_journal)
    );
    let added = phases(&flow.waiting_again_journal[flow.refused_journal.len()..]);
    assert_eq!(
        added,
        ["lease_acquired", "awaiting_approval"],
        "nothing ran again"
    );
}

#[test]
fn consent_resumes_the_waiting_run_to_an_independent_green_and_a_bound_receipt() {
    let flow = flow();
    let dispatch = &flow.dispatch;
    let run = &dispatch.run;
    let (code, summary) = &flow.resumed;

    assert_eq!(*code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(summary["run_id"], run.run_id);
    assert_eq!(summary["workflow_id"], WORKFLOW_ID);
    assert_eq!(summary["resumed"], true);
    assert_eq!(summary["replayed"], false);
    assert_eq!(flow.resumed_hits, 1, "one model request");
    assert!(
        flow.resumed_journal
            .starts_with(&flow.waiting_again_journal),
        "the resumed run went on from the journal of the waiting one"
    );
    let journal = phases(&flow.resumed_journal);
    assert_eq!(
        journal
            .iter()
            .filter(|phase| *phase == "red_proven")
            .count(),
        1,
        "RED ran once"
    );

    let dir = bundle(run);
    let files = manifest(&dir);
    let red = document(run, "workflow/red.json");
    assert_red_proven(&red, dispatch);

    // MollyWorkflowEvidence::assertFrozen
    let frozen = document(run, "workflow/contract.json");
    assert_eq!(frozen["stage"], "freeze");
    assert_eq!(frozen["workflow_id"], WORKFLOW_ID);
    assert_eq!(frozen["frozen"], true);
    assert_eq!(frozen["contract_sha256"], CONTRACT);
    assert_eq!(
        frozen["protected_tests"],
        json!({"tests/cli.rs": dispatch.pinned})
    );
    assert_eq!(frozen["required_tests"], json!(["tests/cli.rs"]));
    assert_eq!(frozen["authorized_files"], json!(["src/lib.rs"]));
    assert_eq!(frozen["source_revision"], dispatch.source.as_str());
    assert_eq!(
        frozen["verification_revision"],
        dispatch.verification.as_str()
    );
    assert_eq!(frozen["red_sha256"], files["workflow/red.json"].as_str());

    // MollyWorkflowEvidence::assertApproval, at a human boundary with the lease's consent
    let approval = document(run, "workflow/approval.json");
    assert_eq!(approval["stage"], "approve");
    assert_eq!(approval["workflow_id"], WORKFLOW_ID);
    assert_eq!(approval["contract_sha256"], CONTRACT);
    assert_eq!(
        approval["contract_frozen_sha256"],
        files["workflow/contract.json"].as_str()
    );
    assert_eq!(approval["boundary"], "human");
    assert_eq!(approval["approved_by"], "consent");
    assert_eq!(approval["approval_ref"], "burdgen:workflow-consent:7");

    // MollyWorkflowEvidence::assertPhases
    let mut previous = None;
    for phase in PHASES {
        let at = journal.iter().position(|known| known == phase);
        assert!(
            at.is_some(),
            "the journal never reached {phase}: {journal:?}"
        );
        assert!(at > previous, "the journal reached {phase} out of order");
        previous = at;
    }
    let started = journal
        .iter()
        .position(|phase| phase == "implementation_started");
    let asked = journal.iter().position(|phase| phase == "model_request");
    let warmed = journal.iter().position(|phase| phase == "warmup");
    assert!(asked > started && warmed > started, "{journal:?}");
    assert!(
        open_model_requests(&flow.resumed_journal).is_empty(),
        "every model request has its response"
    );

    // The receipt binds the dispatch, the run, both revisions and every stage record.
    let verdict = document(run, "verdict.json");
    assert_eq!(verdict["outcome"], "PASS");
    assert_eq!(verdict["source_revision"], dispatch.verification.as_str());
    let diff = std::fs::read(dir.join("candidate.diff")).expect("candidate.diff");
    let receipt = document(run, "workflow/receipt.json");
    assert_eq!(
        receipt,
        json!({
            "schema": "molly.workflow-receipt.v1",
            "workflow_id": WORKFLOW_ID,
            "molly_run_id": run.run_id,
            "task": "standalone-cli-option-v1",
            "contract_sha256": CONTRACT,
            "source_revision": dispatch.source,
            "verification_revision": dispatch.verification,
            "diff_sha256": sha256_hex(&diff),
            "changed_paths": ["src/lib.rs"],
            "stages": {
                "red": files["workflow/red.json"],
                "contract": files["workflow/contract.json"],
                "approval": files["workflow/approval.json"],
                "green": files["verdict.json"],
            },
            "outcome": "PASS",
        })
    );
    let written: Vec<Value> = flow
        .resumed_journal
        .lines()
        .map(|line| serde_json::from_str(line).expect("json"))
        .collect();
    let at = |phase: &str| {
        written
            .iter()
            .find(|entry| entry["phase"] == phase)
            .unwrap_or_else(|| panic!("{phase}"))
    };
    assert_eq!(
        at("green_verified")["verdict_sha256"],
        files["verdict.json"].as_str()
    );
    assert_eq!(
        at("receipt_written")["receipt_sha256"],
        files["workflow/receipt.json"].as_str()
    );
    assert_eq!(
        at("approved")["consent"]["granted_by"],
        "reviewer:42",
        "who consented is in the journal"
    );
}

#[test]
fn a_finished_dispatch_is_replayed_without_red_or_a_model_request() {
    let flow = flow();
    let (code, summary) = &flow.replayed;

    assert_eq!(*code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(summary["replayed"], true);
    assert_eq!(summary["workflow_id"], WORKFLOW_ID);
    assert_eq!(
        flow.replayed_hits, flow.resumed_hits,
        "no second model request"
    );
    assert_eq!(
        flow.replayed_journal, flow.resumed_journal,
        "nothing was written"
    );
    assert_eq!(flow.model.warmups(), 1, "one warm-up, after the approval");
}

#[test]
fn a_process_that_died_after_the_model_answered_owes_only_the_response() {
    let flow = flow();
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let run = crashed_after(
        FIXTURE,
        &flow.dispatch.run,
        |entry| entry["phase"] == "result" && entry["command"] == "model_request",
        &model.url,
    );

    let (code, summary) = invoke(&run, None);

    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(model.hits(), 0, "the durable answer is reused");
    let text = journal_text(&run);
    assert!(open_model_requests(&text).is_empty());
    let entries: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("json"))
        .collect();
    let of = |phase: &str| -> Vec<&Value> {
        entries
            .iter()
            .filter(|entry| entry["phase"] == phase)
            .collect()
    };
    let (requests, responses) = (of("model_request"), of("model_response"));
    assert_eq!((requests.len(), responses.len()), (1, 1));
    let sent_by = requests[0]["epoch"].as_u64().expect("an epoch");
    assert_eq!(
        requests[0]["request_id"],
        format!("model-001-e{sent_by}").as_str(),
        "sent by the consented process"
    );
    assert_eq!(responses[0]["request_id"], requests[0]["request_id"]);
    assert_eq!(
        responses[0]["epoch"],
        sent_by + 1,
        "the next process settled it"
    );
}

#[test]
fn a_fixture_boundary_approves_itself_and_runs_to_the_receipt_in_one_invocation() {
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let dispatch = dispatch(
        "dispatch-fixture",
        &model.url,
        "fixture",
        Tests::Failing,
        false,
    );
    let run = &dispatch.run;

    let (code, summary) = invoke(run, None);

    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(summary["resumed"], false);
    assert_eq!(model.hits(), 1);
    let files = manifest(&bundle(run));
    assert_red_proven(&document(run, "workflow/red.json"), &dispatch);
    let approval = document(run, "workflow/approval.json");
    assert_eq!(approval["boundary"], "fixture");
    assert_eq!(approval["approved_by"], "fixture");
    assert_eq!(approval["approval_ref"], Value::Null);
    assert_eq!(
        approval["contract_frozen_sha256"],
        files["workflow/contract.json"].as_str()
    );
    let receipt = document(run, "workflow/receipt.json");
    assert_eq!(receipt["outcome"], "PASS");
    assert_eq!(receipt["stages"]["green"], files["verdict.json"].as_str());
    let journal = phases(&journal_text(run));
    assert!(!journal.iter().any(|phase| phase == "awaiting_approval"));
    let mut previous = None;
    for phase in PHASES {
        let at = journal.iter().position(|known| known == phase);
        assert!(at > previous, "{phase}: {journal:?}");
        previous = at;
    }
}

#[test]
fn consent_is_refused_before_anything_starts() {
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let human = dispatch(
        "dispatch-refused",
        &model.url,
        "human",
        Tests::Failing,
        false,
    );
    let run = &human.run;
    let mut missing = granted(CONTRACT);
    missing
        .as_object_mut()
        .expect("an object")
        .insert("granted_by".to_owned(), json!("  "));
    let mut other_workflow = granted(CONTRACT);
    other_workflow["workflow_id"] = json!("wf-another-workflow");
    let mut denied = granted(CONTRACT);
    denied["state"] = json!("denied");
    let cases = [
        ("digest.json", granted(OTHER_CONTRACT), "consent_mismatch"),
        ("workflow.json", other_workflow, "consent_mismatch"),
        ("missing.json", missing, "consent_invalid"),
        ("denied.json", denied, "consent_invalid"),
        (
            "extra.json",
            json!({"approve": "everything"}),
            "consent_invalid",
        ),
    ];
    for (name, document, expected) in cases {
        let path = consent(run, name, &document);
        let (code, answer) = invoke(run, Some(&path));
        assert_eq!(code, 2, "{name}: {answer}");
        assert_eq!(answer["error"], expected, "{name}: {answer}");
    }
    let (code, answer) = invoke(run, Some(&run.root.join("absent.json")));
    assert_eq!((code, &answer["error"]), (2, &json!("consent_invalid")));

    let fixture = dispatch(
        "dispatch-fixture-refused",
        &model.url,
        "fixture",
        Tests::Failing,
        false,
    );
    let path = consent(&fixture.run, "consent.json", &granted(CONTRACT));
    let (code, answer) = invoke(&fixture.run, Some(&path));
    assert_eq!(
        (code, &answer["error"]),
        (2, &json!("consent_invalid")),
        "{answer}"
    );

    for run in [run, &fixture.run] {
        assert!(!run.root.join("state").exists(), "no run was made");
        assert!(!run.root.join("evidence").exists(), "no evidence was made");
    }
    assert_eq!((model.hits(), model.warmups()), (0, 0));
}

/// A RED that does not prove meaningful RED ends the run before the contract is frozen, with the
/// RED record as evidence, and a replay gives the same answer.
fn assert_not_proven(dispatch: &Dispatch, model: &FakeOllama, expected: &str) {
    let run = &dispatch.run;
    let (code, summary) = invoke(run, None);

    assert_eq!(code, 3, "{summary}");
    assert_eq!(summary["verdict"], "RED_NOT_PROVEN");
    assert_eq!((model.hits(), model.warmups()), (0, 0));
    let verdict = document(run, "verdict.json");
    assert_eq!(verdict["outcome"], "RED_NOT_PROVEN");
    let blockers: Vec<&str> = verdict["blockers"]
        .as_array()
        .expect("blockers")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        blockers.iter().any(|blocker| blocker.contains(expected)),
        "{blockers:?}"
    );
    let files = manifest(&bundle(run));
    assert!(files.contains_key("workflow/red.json"));
    assert!(!files.contains_key("workflow/contract.json"));
    assert!(!files.contains_key("workflow/receipt.json"));
    let red = document(run, "workflow/red.json");
    assert_eq!(red["outcome"], "NOT_RED");
    assert_eq!(red["tests"][0]["sha256"], dispatch.pinned.as_str());
    let journal = phases(&journal_text(run));
    assert!(journal.iter().any(|phase| phase == "red_not_proven"));
    assert!(!journal.iter().any(|phase| phase == "contract_frozen"));

    let before = journal_text(run);
    let (code, summary) = invoke(run, None);
    assert_eq!(code, 3, "{summary}");
    assert_eq!(summary["verdict"], "RED_NOT_PROVEN");
    assert_eq!(summary["replayed"], true);
    assert_eq!(journal_text(run), before);
}

#[test]
fn red_is_not_proven_when_a_protected_case_passes_on_the_original_source() {
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let dispatch = dispatch(
        "dispatch-partial",
        &model.url,
        "fixture",
        Tests::Whole,
        false,
    );

    assert_not_proven(
        &dispatch,
        &model,
        "red_not_proven: the case \"a_name_alone_greets_once\"",
    );

    let red = document(&dispatch.run, "workflow/red.json");
    assert_eq!(red["tests"][0]["result"], "partial");
}

#[test]
fn red_is_not_proven_when_the_original_source_already_passes() {
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let dispatch = dispatch(
        "dispatch-passes",
        &model.url,
        "fixture",
        Tests::Failing,
        true,
    );

    assert_not_proven(
        &dispatch,
        &model,
        "did not fail before implementation (\"passed\")",
    );

    let red = document(&dispatch.run, "workflow/red.json");
    assert_eq!(red["tests"][0]["result"], "passed");
    assert_eq!(red["command"]["exit_code"], 0);
}

#[test]
fn a_verification_revision_that_changes_the_original_source_is_refused() {
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let dispatch = dispatch(
        "dispatch-changed-source",
        &model.url,
        "fixture",
        Tests::Failing,
        false,
    );
    let run = &dispatch.run;
    let repo = run.task.with_file_name("repo");
    let lib = repo.join("src/lib.rs");
    let source = std::fs::read_to_string(&lib).expect("lib.rs");
    std::fs::write(&lib, format!("{source}\n// Changed with the tests.\n")).expect("lib.rs");
    git(&repo, &["commit", "-q", "-a", "-m", "tests and source"]);
    let changed = git(&repo, &["rev-parse", "HEAD"]);
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&run.task).expect("task")).expect("json");
    task["revision"] = json!(changed);
    std::fs::write(&run.task, task.to_string()).expect("task");

    let (code, output) = invoke(run, None);

    assert_eq!(code, 1, "{output}");
    let stderr = output["stderr"].as_str().expect("stderr");
    assert!(
        stderr.contains("changes src/lib.rs, which is not protected"),
        "{stderr}"
    );
    assert!(
        !phases(&journal_text(run))
            .iter()
            .any(|phase| phase == "base_frozen")
    );
    assert_eq!((model.hits(), model.warmups()), (0, 0));
}
