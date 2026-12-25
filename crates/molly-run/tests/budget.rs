//! Attempt budgets, the named stop, and the wiring of `when` and `retry_to`.
//! Nothing here asks a model: `play` answers from a script, and the one run through
//! `molly_run::run` points at an address where no model listens.

mod recorded;

use molly_run::budget::{
    Budget, Limits, Prior, Reason, TaskKey, fingerprint, of_verdict, report, stop_of,
};
use molly_run::command::Command;
use molly_run::entry;
use molly_run::next::{Action, Conclusion, next, next_with};
use molly_run::plan::Plan;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

const CODE: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

fn code(index: usize) -> Value {
    json!({"response": format!("```rust\nfn {}() {{}}\n```", CODE[index]), "request_ms": 1})
}

fn failing(tests: &str) -> Value {
    json!({"outcome": "FAIL", "blockers": [format!("command_failed: cargo test --offline (exit 101); failing tests: {tests}")]})
}

/// A plan with these stages' `max_attempts`, and the workflow text of its stages changed by `edit`.
fn plan(patches: usize, repairs: usize, edit: impl Fn(&str) -> String) -> Plan {
    let mut plan = recorded::plan("passed", 1);
    plan.inputs = recorded::inputs("warmup: true", "warmup: true");
    let text = edit(&String::from_utf8(plan.inputs.workflow_file.clone()).expect("utf8"))
        .replace("max_attempts: 2,", &format!("max_attempts: {patches},"))
        .replace("max_attempts: 1 }", &format!("max_attempts: {repairs} }}"));
    plan.inputs.workflow = molly_run::load_workflow(text.as_bytes()).expect("workflow");
    plan.inputs.workflow_file = text.into_bytes();
    plan
}

fn unchanged(text: &str) -> String {
    text.to_owned()
}

struct Played {
    names: Vec<String>,
    end: Conclusion,
}

/// Do what `next_with` says. Every verification gets the next verdict of `verdicts`, and a
/// warm-up is recorded as done.
fn play(plan: &Plan, budget: &Budget, verdicts: &[Value]) -> Played {
    let (mut entries, mut names) = (Vec::new(), Vec::new());
    let mut verdicts = verdicts.iter();
    let mut diff: Option<String> = None;
    let seal = |entries: &mut Vec<Value>, body: Value| {
        let sealed = entry::seal(body, entries.len(), plan.epoch, 1000, "");
        entries.push(sealed);
    };
    for _ in 0..40 {
        match next_with(plan, &entries, diff.take().as_deref(), budget) {
            Action::Warm => {
                names.push("warm".to_owned());
                seal(
                    &mut entries,
                    json!({"phase": "warmup", "epoch": plan.epoch, "result": {}}),
                );
            }
            Action::Ask { command, prompt } => {
                let Command::ModelRequest {
                    attempt,
                    stage,
                    prompt_sha256,
                    ..
                } = &command
                else {
                    panic!("{command:?}");
                };
                assert_eq!(*prompt_sha256, sha256_hex(prompt.as_bytes()));
                names.push(format!("ask {attempt} {stage}"));
                seal(&mut entries, entry::intent(&command));
                seal(&mut entries, entry::result(&command, &code(attempt - 1)));
            }
            Action::Apply { code } => {
                names.push("apply".to_owned());
                diff = Some(format!("+{code}"));
            }
            Action::Verify {
                command,
                diff: verified,
            } => {
                let Command::Verify { attempt, .. } = &command else {
                    panic!("{command:?}")
                };
                names.push(format!("verify {attempt}"));
                let verdict = verdicts.next().expect("one more verdict");
                let result = json!({"diff": verified, "verdict": verdict});
                seal(&mut entries, entry::result(&command, &result));
            }
            Action::Conclude(end) => return Played { names, end },
            Action::Settle { .. } => panic!("nothing was lost"),
            other => panic!("a workflow without route or Tarpit stages: {other:?}"),
        }
    }
    panic!("the run does not end: {names:?}");
}

fn budget(task: usize, fingerprint: usize, prior: Prior) -> Budget {
    Budget {
        limits: Limits::checked(task, fingerprint).expect("limits"),
        prior,
    }
}

fn prior_failing(tests: &[&str], attempts: usize) -> Prior {
    Prior {
        attempts,
        failures: tests
            .iter()
            .filter_map(|tests| of_verdict(&failing(tests)))
            .collect(),
        ..Prior::default()
    }
}

#[test]
fn a_task_that_spent_its_attempts_stops_before_the_first_request() {
    // The fixture workflow warms the model up, and a refused run sends nothing, not even that.
    let played = play(
        &plan(2, 1, unchanged),
        &budget(3, 3, prior_failing(&["x", "x"], 3)),
        &[],
    );
    assert_eq!(played.names, Vec::<String>::new());
    let stop = stop_of(&played.end.verdict).expect("stop");
    assert_eq!(stop["reason"], "task_attempts_exhausted");
    assert_eq!(played.end.verdict["outcome"], "NOT_RUN");
    assert_eq!(
        played.end.verdict["blockers"],
        json!(["budget_stop:task_attempts_exhausted"])
    );
    assert!(stop["detail"].as_str().expect("detail").contains("3 of 3"));
    assert!(
        stop["fingerprint"]["digest"].is_string(),
        "the latest failure is named"
    );
}

#[test]
fn the_same_failure_three_times_stops_the_repair_at_the_defaults() {
    // Three attempts in all, the same failure each time: both limits are spent, and the
    // fingerprint is the reason that says what keeps failing.
    let prior = prior_failing(&["x", "x", "x"], 3);
    let played = play(
        &plan(2, 1, unchanged),
        &Budget {
            limits: Limits::default(),
            prior,
        },
        &[],
    );
    let stop = stop_of(&played.end.verdict).expect("stop");
    assert_eq!(stop["reason"], "fingerprint_attempts_exhausted");
    assert!(
        stop["detail"]
            .as_str()
            .expect("detail")
            .contains("also used 3 of 3")
    );
    assert_eq!(played.names, Vec::<String>::new());
    assert_eq!(
        stop["fingerprint"]["inputs"]["pest"]["tests"],
        json!(["::x::"])
    );
    // Three attempts with three different failures are the task reason.
    let prior = prior_failing(&["x", "y", "z"], 3);
    let played = play(
        &plan(2, 1, unchanged),
        &Budget {
            limits: Limits::default(),
            prior,
        },
        &[],
    );
    assert_eq!(
        stop_of(&played.end.verdict).expect("stop")["reason"],
        "task_attempts_exhausted"
    );
}

#[test]
fn only_the_latest_failure_counts_towards_the_fingerprint_budget() {
    // x, x, y: the latest is y, which happened once, so the task may go on.
    let prior = prior_failing(&["x", "x", "y"], 1);
    let played = play(
        &plan(2, 1, unchanged),
        &budget(5, 3, prior),
        &[failing("y"), failing("z"), failing("w")],
    );
    assert!(stop_of(&played.end.verdict).is_none(), "{:?}", played.end);
    assert_eq!(played.names[0], "warm");
}

#[test]
fn attempts_of_this_run_count_with_the_earlier_ones() {
    // Three attempts allowed in all and one used before: two requests, then the stop.
    let verdicts = [failing("a"), failing("b"), failing("c")];
    let played = play(
        &plan(3, 1, unchanged),
        &budget(3, 3, prior_failing(&[], 1)),
        &verdicts,
    );
    assert_eq!(
        played.names,
        [
            "warm",
            "ask 1 implement",
            "apply",
            "verify 1",
            "ask 2 repair",
            "apply",
            "verify 2"
        ]
    );
    let stop = stop_of(&played.end.verdict).expect("stop");
    assert_eq!(stop["reason"], "task_attempts_exhausted");
    assert_eq!(
        stop["fingerprint"]["inputs"]["pest"]["tests"],
        json!(["::b::"])
    );
    assert!(
        !played.end.diff.is_empty(),
        "the last diff stays in the evidence"
    );
}

#[test]
fn a_failure_that_repeats_in_this_run_stops_it() {
    let verdicts = [failing("same"), failing("same"), failing("same")];
    let played = play(
        &plan(3, 1, unchanged),
        &budget(10, 2, Prior::default()),
        &verdicts,
    );
    assert_eq!(
        stop_of(&played.end.verdict).expect("stop")["reason"],
        "fingerprint_attempts_exhausted"
    );
    assert_eq!(
        played
            .names
            .iter()
            .filter(|name| name.starts_with("ask"))
            .count(),
        2
    );
}

#[test]
fn without_a_budget_only_the_workflow_limit_applies() {
    let plan = plan(2, 1, unchanged);
    let played = play(
        &plan,
        &Budget::unbounded(),
        &[failing("x"), failing("x"), failing("x")],
    );
    assert_eq!(played.end.verdict["outcome"], "FAIL");
    assert!(stop_of(&played.end.verdict).is_none());
    // `next` is `next_with` and no budget.
    assert_eq!(
        format!("{:?}", next(&plan, &[], None)),
        format!("{:?}", next_with(&plan, &[], None, &Budget::unbounded()))
    );
}

#[test]
fn a_stage_whose_when_does_not_hold_does_not_run() {
    let waits = |text: &str| text.replace("when: verification.failed", "when: verification.passed");
    let played = play(&plan(1, 1, waits), &Budget::unbounded(), &[failing("x")]);
    assert_eq!(
        played.names,
        ["warm", "ask 1 implement", "apply", "verify 1"]
    );
    assert_eq!(
        played.end.verdict["outcome"], "FAIL",
        "the failure stands, with no repair"
    );
    let unknown = |text: &str| text.replace("when: verification.failed", "when: moon.full");
    let played = play(&plan(1, 1, unknown), &Budget::unbounded(), &[]);
    assert_eq!(played.names, Vec::<String>::new());
    assert_eq!(
        played.end.verdict["blockers"],
        json!(["when_unknown: moon.full"])
    );
}

#[test]
fn retry_to_the_patch_stage_asks_again_as_a_patch() {
    let to_patch = |text: &str| text.replace("retry_to: verify", "retry_to: implement");
    let played = play(
        &plan(1, 1, to_patch),
        &Budget::unbounded(),
        &[failing("x"), failing("y")],
    );
    assert_eq!(played.names[4], "ask 2 implement");
    let played = play(
        &plan(1, 1, unchanged),
        &Budget::unbounded(),
        &[failing("x"), failing("y")],
    );
    assert_eq!(
        played.names[4], "ask 2 repair",
        "retry_to: verify is what runs today"
    );
}

#[test]
fn retry_to_a_stage_this_loop_does_not_run_stops_before_any_request() {
    let to_retrieval = |text: &str| text.replace("retry_to: verify", "retry_to: inspect");
    let played = play(&plan(1, 1, to_retrieval), &Budget::unbounded(), &[]);
    assert_eq!(
        played.names,
        Vec::<String>::new(),
        "no warm-up and no request"
    );
    assert_eq!(played.end.verdict["outcome"], "NOT_RUN");
    assert_eq!(
        played.end.verdict["blockers"],
        json!(["retry_to_unsupported: graph.retrieve"])
    );
}

#[test]
fn the_fingerprint_of_a_verdict_ignores_its_wording() {
    let a = json!({"outcome": "FAIL", "blockers": ["command_failed: cargo test --offline (exit 101); failing tests: Add Returns,  b"]});
    let b = json!({"outcome": "FAIL", "blockers": ["command_failed: cargo test --offline (exit 2); failing tests: b, add returns"]});
    assert_eq!(of_verdict(&a), of_verdict(&b));
    let other = json!({"outcome": "FAIL", "blockers": ["command_failed: cargo test --offline (exit 101); failing tests: c"]});
    assert_ne!(of_verdict(&a), of_verdict(&other));
    let rule = json!({"outcome": "FAIL", "blockers": ["write_scope: src/other.rs (outside authorized files)"]});
    let report = report::of_verdict(&rule);
    assert_eq!(report["review"]["findings"][0]["path"], "src/other.rs");
    let bare = of_verdict(&json!({"outcome": "NOT_RUN"})).expect("fingerprint");
    assert_eq!(bare.inputs_value()["verifiers"], json!(["verify:NOT_RUN"]));
    assert!(fingerprint::of_value(&json!({"verification_outcomes": "x"})).is_err());
}

#[test]
fn a_recorded_run_gives_its_attempts_and_failures() {
    let journal = recorded::journal("out-of-attempts");
    let prior = Prior::from_journals([journal.as_slice()]);
    assert_eq!(prior.attempts, 3);
    assert_eq!(prior.failures.len(), 2);
    assert_eq!(prior.failures[0].digest, prior.failures[1].digest);
    assert_eq!(
        prior.failures[0].inputs_value()["pest"]["tests"],
        json!(["::add_returns_the_sum::"])
    );
    // A passing run uses one attempt and has no failure.
    let passed = recorded::journal("passed");
    let prior = Prior::from_journals([passed.as_slice()]);
    assert_eq!((prior.attempts, prior.failures.len()), (1, 0));
}

#[test]
fn the_stop_has_the_shape_of_the_wave_zero_contract() {
    let budget = budget(3, 3, prior_failing(&["x"], 3));
    let stop = budget.refuse(0, &[]).expect("stop");
    let value = stop.to_value();
    let detail = value["detail"].as_str().expect("detail");
    assert!((1..=1000).contains(&detail.len()));
    let allowed = [
        "task_attempts_exhausted",
        "fingerprint_attempts_exhausted",
        "escalation_exhausted",
        "token_cap_reached",
        "usage_window_exhausted",
        "metered_not_allowed",
        "route_refused",
    ];
    assert!(allowed.contains(&value["reason"].as_str().expect("reason")));
    let exit_codes: Value = serde_json::from_slice(
        &std::fs::read(format!(
            "{}/../../contracts/wave0/exit-codes.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("exit-codes.json"),
    )
    .expect("json");
    let code5 = exit_codes["codes"]
        .as_array()
        .expect("codes")
        .iter()
        .find(|code| code["code"] == 5)
        .expect("code 5");
    let reasons: Vec<&str> = code5["reasons"]
        .as_array()
        .expect("reasons")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for reason in [
        Reason::TaskAttemptsExhausted,
        Reason::FingerprintAttemptsExhausted,
        Reason::EscalationExhausted,
        Reason::TokenCapReached,
        Reason::UsageWindowExhausted,
        Reason::MeteredNotAllowed,
        Reason::RouteRefused,
    ] {
        assert!(reasons.contains(&reason.as_str()), "{}", reason.as_str());
    }
    let fixture: Value = serde_json::from_slice(
        &std::fs::read(format!(
            "{}/../../contracts/wave0/fixtures/run-result/full.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("fixture"),
    )
    .expect("json");
    let keys = |value: &Value| {
        value
            .as_object()
            .expect("object")
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(keys(&value), keys(&fixture["stop"]));
    assert!(Limits::checked(0, 3).is_err() && Limits::checked(3, 11).is_err());
}

#[test]
fn a_run_of_a_spent_task_stops_with_exit_five_and_sends_no_request() {
    let root = std::env::temp_dir().join(format!("molly-budget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    // An earlier run of the same task, with three attempts in its journal.
    let earlier = root.join("state/out-of-attempts");
    std::fs::create_dir_all(&earlier).expect("dir");
    std::fs::copy(
        fixtures.join("recorded/out-of-attempts/journal.jsonl"),
        earlier.join("journal.jsonl"),
    )
    .expect("journal");
    std::fs::copy(fixtures.join("m1/task.json"), earlier.join("task.json")).expect("task");

    let options = molly_run::Options {
        consent: None,
        task: fixtures.join("m1/task.json"),
        workflow: fixtures.join("m1/workflow.yaml"),
        evidence_root: root.join("evidence"),
        verifier: std::path::PathBuf::from("no-verifier"),
        // Nobody listens here. A request would end the run as local_model_unavailable.
        ollama_url: "http://127.0.0.1:1".to_owned(),
        state_root: root.join("state"),
        run_id: Some("again".to_owned()),
        lease_ttl_ms: 60_000,
        tracker: None,
    };
    let summary = molly_run::run(&options).expect("a stopped run is a result");
    assert_eq!(summary.verdict, "NOT_RUN");
    let stop = summary.stop.clone().expect("stop");
    assert_eq!(stop["reason"], "task_attempts_exhausted");
    assert_eq!(summary.model_requests, 0);
    let verdict: Value = serde_json::from_slice(
        &std::fs::read(summary.evidence.join("verdict.json")).expect("verdict.json"),
    )
    .expect("json");
    assert_eq!(verdict["stop"]["reason"], "task_attempts_exhausted");
    // Replayed from the journal, the run is the same stop.
    let again = molly_run::run(&options).expect("replay");
    assert!(again.replayed);
    assert_eq!(again.stop, Some(stop));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_ledger_has_the_shape_of_the_route_attempt_object() {
    let journal = recorded::journal("out-of-attempts");
    let budget = Budget {
        limits: Limits::default(),
        prior: Prior::default(),
    };
    let attempts = budget.attempts("run-a", &journal);
    assert_eq!(attempts.number, 4);
    let value = attempts.to_value();
    let previous = value["previous"].as_array().expect("previous");
    assert_eq!(previous.len(), 3);
    assert_eq!(previous[0]["outcome"], "FAIL");
    assert_eq!(previous[0]["run_id"], "run-a");
    assert_eq!(previous[0]["tier"], "local");
    assert_eq!(previous[0]["fingerprint"], previous[2]["fingerprint"]);
    assert_eq!(previous[1]["outcome"], "NOT_RUN");
    assert!(previous[1]["fingerprint"].is_null());
    assert_eq!(
        previous
            .iter()
            .map(|p| p["attempt"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let fixture: Value = serde_json::from_slice(
        &std::fs::read(format!(
            "{}/../../contracts/wave0/fixtures/route/full.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("fixture"),
    )
    .expect("json");
    let keys = |value: &Value| {
        value
            .as_object()
            .expect("object")
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(keys(&value), keys(&fixture["attempt"]));
    assert_eq!(keys(&previous[0]), keys(&fixture["attempt"]["previous"][0]));
}

#[test]
fn a_refused_candidate_is_a_failure_with_a_stable_fingerprint() {
    // R3's run loop journals this verdict, without the verifier, for a candidate it refused.
    let refused = |reason: &str| json!({"outcome": "FAIL", "blockers": ["candidate_refused", reason], "refused_by": "molly-run"});
    let a = of_verdict(&refused(
        "write_scope: src/other.rs (outside authorized files)",
    ))
    .expect("fingerprint");
    let b =
        of_verdict(&refused("write_scope: src/other.rs (a longer wording)")).expect("fingerprint");
    assert_eq!(a, b, "the wording after the path is not part of it");
    assert_ne!(
        Some(a.clone()),
        of_verdict(&refused("write_scope: src/third.rs (x)"))
    );
    // Three refusals in a row use up the fingerprint budget like any other failure.
    let budget = budget(
        10,
        3,
        Prior {
            attempts: 3,
            failures: vec![a.clone(), a.clone(), a],
            ..Prior::default()
        },
    );
    let stop = budget.refuse(0, &[]).expect("stop");
    assert_eq!(stop.reason, Reason::FingerprintAttemptsExhausted);
}

fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn the_key() -> TaskKey {
    let (task, _) = molly_run::load_task(&fixtures().join("m1/task.json")).expect("task");
    TaskKey::of_task(&task, None)
}

/// A state root with the recorded run `out-of-attempts` in it (its journal is bound to that
/// run id), `task` as its task.json when given, and `journal` in place of its journal when given.
fn state(label: &str, task: Option<&[u8]>, journal: Option<&[u8]>) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("molly-ledger-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("out-of-attempts");
    std::fs::create_dir_all(&dir).expect("dir");
    if let Some(task) = task {
        std::fs::write(dir.join("task.json"), task).expect("task.json");
    }
    let good =
        std::fs::read(fixtures().join("recorded/out-of-attempts/journal.jsonl")).expect("journal");
    std::fs::write(dir.join("journal.jsonl"), journal.unwrap_or(&good)).expect("journal");
    root
}

fn m1_task() -> Vec<u8> {
    std::fs::read(fixtures().join("m1/task.json")).expect("task")
}

#[test]
fn a_run_of_this_task_is_counted_and_other_tasks_and_repos_are_not() {
    let task = m1_task();
    let root = state("count", Some(&task), None);
    let prior = Prior::from_state(&root, &the_key(), "now");
    assert_eq!((prior.attempts, prior.unreadable.len()), (3, 0));
    assert!(budget(10, 10, prior).refuse(0, &[]).is_none());
    // A task.json changed after the run started no longer matches the digest in `started`,
    // and this run's journal is older than `task_key`: the folder cannot be excluded, so it
    // stops this task by its own reason, naming the folder.
    let mut edited: Value = serde_json::from_slice(&task).expect("json");
    edited["repo"] = json!("../somewhere-else");
    let root = state("edited", Some(edited.to_string().as_bytes()), None);
    let prior = Prior::from_state(&root, &the_key(), "now");
    assert_eq!((prior.unreadable.len(), prior.unidentified.len()), (0, 1));
    // The same id on another repository, or another id, is another task, even with a journal
    // nobody can read.
    let mut other: Value = serde_json::from_slice(&task).expect("json");
    other["repo"] = json!("../somewhere-else");
    let root = state("repo", Some(other.to_string().as_bytes()), Some(b"garbage"));
    assert_eq!(
        Prior::from_state(&root, &the_key(), "now"),
        Prior::default()
    );
    other["id"] = json!("another-task");
    let root = state("id", Some(other.to_string().as_bytes()), Some(b"garbage"));
    assert_eq!(
        Prior::from_state(&root, &the_key(), "now"),
        Prior::default()
    );
}

#[test]
fn a_damaged_journal_of_this_task_counts_and_stops_the_task() {
    let root = state("damaged", Some(&m1_task()), Some(b"{not json\n{}\n"));
    let prior = Prior::from_state(&root, &the_key(), "now");
    assert_eq!(prior.unreadable, [root.join("out-of-attempts")]);
    assert_eq!(prior.attempts, 1, "an unreadable run is one attempt");
    assert_eq!(prior.history[0].outcome, "NOT_RUN");
    let stop = budget(10, 10, prior.clone()).refuse(0, &[]).expect("stop");
    assert_eq!(stop.reason, Reason::TaskAttemptsExhausted);
    assert!(stop.detail.contains("out-of-attempts"), "{}", stop.detail);
    assert!(
        stop.detail
            .contains("Move it out of the state root to clear"),
        "{}",
        stop.detail
    );
    // The router sees it too: never an empty history.
    let attempts = budget(10, 10, prior).attempts("now", &[]);
    assert_eq!((attempts.number, attempts.previous.len()), (2, 1));
}

#[test]
fn a_folder_that_cannot_say_which_task_counts_only_when_it_holds_a_request() {
    // A readable journal with requests and no task.json: unknown, so it stops the task.
    let root = state("no-task", None, None);
    assert_eq!(
        Prior::from_state(&root, &the_key(), "now")
            .unidentified
            .len(),
        1
    );
    // A run that died after the lease and before task.json holds no request: it stops nothing.
    let good = std::fs::read_to_string(fixtures().join("recorded/out-of-attempts/journal.jsonl"))
        .expect("journal");
    let lease_only = good.lines().next().expect("first line").to_owned() + "\n";
    let root = state("lease-only", None, Some(lease_only.as_bytes()));
    assert_eq!(
        Prior::from_state(&root, &the_key(), "now"),
        Prior::default()
    );
    // A damaged journal with no task.json counts only when its text holds a request.
    let torn = good.lines().take(7).collect::<Vec<_>>().join("\n");
    let root = state(
        "torn-request",
        None,
        Some(format!("{torn}\nnot json").as_bytes()),
    );
    assert_eq!(
        Prior::from_state(&root, &the_key(), "now")
            .unidentified
            .len(),
        1
    );
    let root = state("torn-lease", None, Some(b"not json"));
    assert_eq!(
        Prior::from_state(&root, &the_key(), "now"),
        Prior::default()
    );
}

#[test]
fn a_state_root_or_entry_that_cannot_be_read_stops_the_task() {
    use std::os::unix::fs::PermissionsExt as _;
    // A state root that does not exist holds no attempts.
    let root = state("missing-root", Some(&m1_task()), None);
    assert_eq!(
        Prior::from_state(&root.join("not-there"), &the_key(), "now"),
        Prior::default()
    );
    // A dangling link may be a run folder whose target is gone: it counts and stops the task.
    let root = state("dangling", Some(&m1_task()), None);
    std::os::unix::fs::symlink(root.join("gone"), root.join("moved-run")).expect("link");
    let prior = Prior::from_state(&root, &the_key(), "now");
    assert!(
        prior.unreadable.contains(&root.join("moved-run")),
        "{prior:?}"
    );
    let stop = budget(10, 10, prior).refuse(0, &[]).expect("stop");
    assert_eq!(stop.reason, Reason::TaskAttemptsExhausted);
    // A state root that cannot be listed hides every run: it stops the task, named.
    let root = state("unlisted", Some(&m1_task()), None);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o300)).expect("chmod");
    let prior = Prior::from_state(&root, &the_key(), "now");
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    assert_eq!(prior.unreadable, std::slice::from_ref(&root));
    let stop = budget(10, 10, prior).refuse(0, &[]).expect("stop");
    assert!(
        stop.detail.contains(&root.display().to_string()),
        "{}",
        stop.detail
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_request_that_got_no_response_is_not_an_attempt() {
    let ask = |attempt: usize| Command::ModelRequest {
        attempt,
        stage: "implement".to_owned(),
        prompt_sha256: "0".repeat(64),
        tier: None,
    };
    let mut entries: Vec<Value> = Vec::new();
    let mut add = |body: Value| {
        let sealed = entry::seal(body, entries.len(), 1, 1000, "");
        entries.push(sealed);
    };
    // Attempt 1: transport error, nothing came back. Attempt 2: lost, no result at all.
    add(entry::intent(&ask(1)));
    add(entry::result(
        &ask(1),
        &json!({"error": "connection refused"}),
    ));
    add(entry::intent(&ask(2)));
    let prior = Prior::from_journals([entries.as_slice()]);
    assert_eq!(
        prior.attempts, 1,
        "the lost request counts, the unreachable model does not"
    );
    assert_eq!(prior.history[0].attempt, 1);
}

#[test]
fn an_interrupted_request_is_an_attempt_and_one_that_timed_out_is_not() {
    for (result, attempts) in [
        (
            json!({"error": "request interrupted", "error_kind": "interrupted", "request_ms": 0}),
            1,
        ),
        (
            json!({"error": "provider timed out after 600 s", "request_ms": 0}),
            0,
        ),
        (
            json!({"error": "over the cap", "error_kind": "token_cap", "request_ms": 0}),
            0,
        ),
    ] {
        let ask = Command::ModelRequest {
            attempt: 1,
            stage: "implement".to_owned(),
            prompt_sha256: "0".repeat(64),
            tier: None,
        };
        let entries = [
            entry::seal(entry::intent(&ask), 0, 1, 1000, ""),
            entry::seal(entry::result(&ask, &result), 1, 1, 1000, ""),
        ];
        let prior = Prior::from_journals([entries.as_slice()]);
        assert_eq!(prior.attempts, attempts, "{result}");
    }
}

#[test]
fn a_failed_command_with_no_tests_has_its_own_fingerprint_that_follows_the_error() {
    let compile = |error: &str| {
        json!({"outcome": "FAIL",
            "blockers": ["command_failed: cargo test --offline (exit 101)"],
            "commands": [{"cmd": ["cargo", "test", "--offline"],
                "stderr_tail": format!("   Compiling m1calc v0.1.0\n{error}\n --> src/lib.rs:3:5\n")}]})
    };
    let a = of_verdict(&compile(
        "error[E0425]: cannot find value `x` in this scope",
    ))
    .expect("fingerprint");
    let again = of_verdict(&compile(
        "error[E0425]:   cannot  find value `x` in this scope",
    ))
    .expect("fingerprint");
    let other = of_verdict(&compile("error[E0308]: mismatched types")).expect("fingerprint");
    assert_eq!(a, again);
    assert_ne!(a, other);
    let inputs = a.inputs_value();
    assert_eq!(inputs["pest"]["reason"], "command_failed");
    assert_eq!(
        inputs["pest"]["tests"],
        json!(["::error[e0425]: cannot find value `x` in this scope::error"])
    );
    // With failing tests it is the tests that name it.
    let tests = of_verdict(&failing("a")).expect("fingerprint");
    assert_eq!(tests.inputs_value()["pest"]["reason"], "tests_failed");
    // `mode_refused` and `gate_refused` have no path.
    for code in ["mode_refused", "gate_refused"] {
        let verdict = json!({"outcome": "NOT_RUN", "blockers": [format!("{code}: tarpit baseline is missing for src/a.rs")]});
        let finding = &report::of_verdict(&verdict)["review"]["findings"][0];
        assert_eq!(
            (finding["code"].as_str(), finding["path"].as_str()),
            (Some(code), Some(""))
        );
    }
}

#[test]
fn every_authorized_file_must_be_shown_to_the_model() {
    let mut plan = plan(2, 1, unchanged);
    plan.inputs.task.authorized_files = vec!["src/lib.rs".to_owned(), "src/other.rs".to_owned()];
    plan.dropped =
        vec![json!({"path": "src/other.rs", "reason": "over_budget", "tokens": 9000, "used": 100})];
    let played = play(&plan, &Budget::unbounded(), &[]);
    assert_eq!(
        played.names,
        Vec::<String>::new(),
        "nothing is asked, not even a warm-up"
    );
    let blockers = played.end.verdict["blockers"].as_array().expect("blockers");
    assert_eq!(blockers.len(), 1);
    assert!(
        blockers[0]
            .as_str()
            .expect("text")
            .starts_with("authorized_file_not_shown: src/other.rs (")
    );
    // With the first file left out as well, both are named, one blocker each.
    plan.dropped
        .push(json!({"path": "src/lib.rs", "reason": "over_budget"}));
    let played = play(&plan, &Budget::unbounded(), &[]);
    assert_eq!(
        played.end.verdict["blockers"]
            .as_array()
            .expect("blockers")
            .len(),
        2
    );
}

/// The recorded journal with `task_key` in its `started` entry, chained again.
fn journal_naming(key: &Value) -> Vec<u8> {
    let good = std::fs::read_to_string(fixtures().join("recorded/out-of-attempts/journal.jsonl"))
        .expect("journal");
    let mut prev = String::new();
    let mut text = String::new();
    for line in good.lines() {
        let mut entry: Value = serde_json::from_str(line).expect("entry");
        if entry["phase"] == "started" {
            entry["task_key"] = key.clone();
        }
        entry["prev_sha256"] = json!(prev);
        let line = entry.to_string();
        prev = molly_verify::sha256_hex(line.as_bytes());
        text.push_str(&line);
        text.push('\n');
    }
    text.into_bytes()
}

/// The reviewer's probe: one stray folder in the state root stopped every task. A folder the
/// journal names as another task's never stops this one, whatever its task.json says; one it
/// names as this task's is counted, even with its task.json changed; and a folder that holds
/// no request stops nothing.
#[test]
fn a_stray_folder_stops_only_a_task_it_could_belong_to() {
    let mut other = the_key().to_value();
    other["id"] = json!("another-task");
    let changed = br#"{"id": "edited"}"#;
    let root = state("stray-other", Some(changed), Some(&journal_naming(&other)));
    let prior = Prior::from_state(&root, &the_key(), "now");
    assert_eq!(prior, Prior::default());
    assert!(budget(10, 10, prior).refuse(0, &[]).is_none());

    let root = state(
        "stray-own",
        Some(changed),
        Some(&journal_naming(&the_key().to_value())),
    );
    let prior = Prior::from_state(&root, &the_key(), "now");
    assert_eq!(
        (
            prior.attempts,
            prior.unreadable.len(),
            prior.unidentified.len()
        ),
        (3, 0, 0)
    );

    let good = std::fs::read_to_string(fixtures().join("recorded/out-of-attempts/journal.jsonl"))
        .expect("journal");
    let no_request = good.lines().take(3).collect::<Vec<_>>().join("\n") + "\n";
    let root = state("stray-empty", Some(changed), Some(no_request.as_bytes()));
    assert_eq!(
        Prior::from_state(&root, &the_key(), "now"),
        Prior::default()
    );

    // A folder whose task cannot be told apart counts against no task and stops nothing; the
    // run names it in a warning.
    let root = state("stray-unknown", Some(changed), None);
    let prior = Prior::from_state(&root, &the_key(), "now");
    assert_eq!((prior.attempts, prior.unidentified.len()), (0, 1));
    let budget = budget(10, 10, prior);
    assert!(budget.refuse(0, &[]).is_none());
    let warnings = budget.warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["code"], "state_folder_unidentified");
    assert_eq!(
        warnings[0]["folder"],
        root.join("out-of-attempts").display().to_string()
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// The reviewer's probe: `repo`, `./repo`, `../tasks/../repo` and a link to the repository were
/// four tasks, each with its own budget. The key of a task file is the repository's real path.
#[test]
fn one_repository_named_four_ways_is_one_task() {
    let root = std::env::temp_dir().join(format!("molly-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("repo")).expect("repo");
    std::fs::create_dir_all(root.join("tasks")).expect("tasks");
    std::os::unix::fs::symlink(root.join("repo"), root.join("tasks/link")).expect("link");
    let (task, _) = molly_run::load_task(&fixtures().join("m1/task.json")).expect("task");
    let keys: Vec<TaskKey> = [
        ("t.json", "repo"),
        ("t.json", "./repo"),
        ("tasks/t.json", "../tasks/../repo"),
        ("tasks/t.json", "link"),
    ]
    .iter()
    .map(|(file, repo)| {
        let mut task = task.clone();
        task.repo = (*repo).to_owned();
        TaskKey::of_task_at(&task, &root.join(file), None)
    })
    .collect();
    let _ = std::fs::remove_dir_all(&root);
    for key in &keys[1..] {
        assert!(key.same_task(&keys[0]), "{key:?} {:?}", keys[0]);
        assert_eq!(key.digest(), keys[0].digest());
    }
    assert!(!keys[0].repo.contains(".."), "{}", keys[0].repo);
}
