//! The event timeline is worked out from journal entries. These tests write the entries
//! of whole runs and read the events back.

use molly_run::command::Command;
use molly_run::{Workflow, entry, events, load_workflow};
use serde_json::{Value, json};

const RUN: &str = "run-a";
const CODE: &str = "```rust\npub fn add() {}\n```\n";
const PREPARED: [&str; 2] = ["workspace.acquired", "context.packed"];

fn workflow() -> Workflow {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/m1/workflow.yaml");
    load_workflow(&std::fs::read(path).expect("workflow")).expect("valid")
}

fn pack() -> Value {
    json!({"strategy": "lexical", "items": [{"path": "src/lib.rs"}, {"path": "tests/a.rs"}], "dropped": ["big.rs"]})
}

fn ask(attempt: usize) -> Command {
    Command::ModelRequest {
        attempt,
        stage: if attempt == 1 { "implement" } else { "repair" }.to_owned(),
        prompt_sha256: format!("p{attempt}"),
        tier: None,
    }
}

fn check(attempt: usize) -> Command {
    Command::Verify {
        attempt,
        diff_sha256: format!("d{attempt}"),
    }
}

/// Entries with the epoch they were written in, numbered and timed as the journal does.
fn journal(bodies: &[(u64, Value)]) -> Vec<Value> {
    bodies
        .iter()
        .enumerate()
        .map(|(seq, (epoch, body))| entry::seal(body.clone(), seq, *epoch, 1000 + seq as u64, ""))
        .collect()
}

fn opening() -> Vec<(u64, Value)> {
    vec![
        (
            1,
            json!({"phase": "lease_acquired", "holder": {"pid": 7, "node": "local"}, "ttl_ms": 30000}),
        ),
        (
            1,
            json!({"phase": "started", "task_sha256": "t", "workflow_sha256": "w"}),
        ),
        (1, json!({"phase": "base_frozen", "base": "c1"})),
    ]
}

fn takeover() -> (u64, Value) {
    (
        2,
        json!({"phase": "lease_recovered", "holder": {"pid": 8, "node": "local"}, "ttl_ms": 30000, "previous_holder": {"pid": 7, "node": "local"}, "expired_at_ms": 900}),
    )
}

fn replied(epoch: u64, attempt: usize, response: &str) -> (u64, Value) {
    (
        epoch,
        entry::result(&ask(attempt), &json!({"response": response})),
    )
}

fn judged(epoch: u64, attempt: usize, outcome: &str) -> (u64, Value) {
    (
        epoch,
        entry::result(
            &check(attempt),
            &json!({"diff": "+ a", "verdict": {"outcome": outcome, "blockers": ["b"]}}),
        ),
    )
}

fn concluded(epoch: u64, verdict: &str) -> (u64, Value) {
    let result = json!({"verdict": verdict, "attempts": 1, "failed_attempts": 0, "model_requests": 1, "prompt_tokens": 100, "completion_tokens": 10, "wall_ms": 12});
    (epoch, entry::result(&Command::Conclude, &result))
}

fn timeline(bodies: &[(u64, Value)]) -> Vec<Value> {
    events::timeline(RUN, &journal(bodies), Some(&workflow()), Some(&pack()))
}

fn names(lines: &[Value]) -> Vec<&str> {
    lines
        .iter()
        .map(|line| line["event"].as_str().expect("event"))
        .collect()
}

fn data<'a>(lines: &'a [Value], event: &str) -> &'a Value {
    &lines
        .iter()
        .find(|line| line["event"] == event)
        .unwrap_or_else(|| panic!("no {event} in {:?}", names(lines)))["data"]
}

#[test]
fn a_run_in_one_process_reads_from_the_lease_to_the_conclusion() {
    let mut bodies = opening();
    bodies.extend([
        (1, json!({"phase": "warmup", "request_ms": 3})),
        (1, entry::intent(&ask(1))),
        (
            1,
            json!({"phase": "tracker", "subject": "started", "comment_id": "c0"}),
        ),
        replied(1, 1, CODE),
        (1, entry::intent(&check(1))),
        judged(1, 1, "PASS"),
        (
            1,
            json!({"phase": "tracker", "subject": check(1).key(RUN), "comment_id": "c1"}),
        ),
        (1, entry::intent(&Command::Conclude)),
        concluded(1, "PASS"),
        (
            1,
            json!({"phase": "tracker", "subject": Command::Conclude.key(RUN), "comment_id": "c2"}),
        ),
    ]);
    let lines = timeline(&bodies);
    assert_eq!(
        names(&lines),
        [
            "lease.acquired",
            "run.started",
            "base.frozen",
            "workspace.acquired",
            "context.packed",
            "deterministic.skipped",
            "model.warmup",
            "model.requested",
            "tracker.posted",
            "model.receipt",
            "patch.applied",
            "verification.started",
            "verification.verdict",
            "tracker.posted",
            "run.concluded",
            "tracker.posted",
        ]
    );
    // Each line is numbered, and has the epoch and the time of the entry it comes from.
    assert_eq!(
        lines[2],
        json!({"seq": 2, "epoch": 1, "at_ms": 1002, "event": "base.frozen", "data": {"base": "c1"}})
    );
    assert_eq!(lines[3]["at_ms"], 1003, "prepared when the warm-up ran");
    assert_eq!(lines[15]["seq"], 15);

    let model = "nemotron-3.5-super:120b-a12b-nvfp4";
    for (event, expected) in [
        (
            "lease.acquired",
            json!({"lease_id": "lease:run-a:1", "epoch": 1, "holder": {"pid": 7, "node": "local"}, "ttl_ms": 30000}),
        ),
        (
            "run.started",
            json!({"run_id": RUN, "task_sha256": "t", "workflow": "m1-bug-repair", "workflow_sha256": "w"}),
        ),
        (
            "workspace.acquired",
            json!({"candidate": "candidate-e1", "isolation": "separate git worktree; command containment is recorded in verdict.json (MME-9798, MME-9801)"}),
        ),
        ("context.packed", json!({"items": 2, "dropped": 1})),
        (
            "deterministic.skipped",
            json!({"reason": "no deterministic fixer applies to this task"}),
        ),
        (
            "model.warmup",
            json!({"model": model, "ok": true, "request_ms": 3, "keep_alive": -1}),
        ),
        (
            "model.requested",
            json!({"attempt": 1, "key": ask(1).key(RUN)}),
        ),
        (
            "model.receipt",
            json!({"attempt": 1, "key": ask(1).key(RUN)}),
        ),
        ("patch.applied", json!({"attempt": 1, "diff_sha256": "d1"})),
        ("verification.started", json!({"attempt": 1})),
        (
            "verification.verdict",
            json!({"attempt": 1, "outcome": "PASS", "blockers": ["b"]}),
        ),
        (
            "run.concluded",
            json!({"outcome": "PASS", "attempts": 1, "failed_attempts": 0, "prompt_tokens": 100, "completion_tokens": 10, "wall_ms": 12, "epoch": 1, "finalized": true}),
        ),
    ] {
        assert_eq!(data(&lines, event), &expected, "{event}");
    }
    let posted: Vec<&Value> = lines
        .iter()
        .filter(|line| line["event"] == "tracker.posted")
        .map(|line| &line["data"])
        .collect();
    assert_eq!(
        posted,
        [
            &json!({"kind": "started", "comment_id": "c0"}),
            &json!({"kind": "verdict", "comment_id": "c1"}),
            &json!({"kind": "concluded", "comment_id": "c2"}),
        ]
    );
}

#[test]
fn a_takeover_shows_the_request_that_was_lost() {
    let mut bodies = opening();
    bodies.extend([
        (1, entry::intent(&ask(1))),
        takeover(),
        (2, entry::interrupted(&ask(1), 1)),
        (2, entry::intent(&ask(1))),
        replied(2, 1, CODE),
    ]);
    let lines = timeline(&bodies);
    assert_eq!(
        names(&lines[7..]),
        [
            "lease.recovered",
            "base.reused",
            PREPARED[0],
            PREPARED[1],
            "model.request_interrupted",
            "model.requested",
            "model.receipt",
        ]
    );
    assert_eq!(
        data(&lines, "lease.recovered"),
        &json!({
            "lease": {"lease_id": "lease:run-a:2", "epoch": 2, "holder": {"pid": 8, "node": "local"}, "ttl_ms": 30000},
            "previous_epoch": 1,
            "previous_holder": {"pid": 7, "node": "local"},
            "expired_at_ms": 900,
            "attempt": "attempt:run-a:1",
        })
    );
    assert_eq!(data(&lines, "base.reused"), &json!({"base": "c1"}));
    assert_eq!(
        data(&lines, "model.request_interrupted"),
        &json!({"attempt": 1, "key": ask(1).key(RUN), "epoch": 1})
    );
    assert_eq!(lines[9]["data"]["candidate"], "candidate-e2");
}

#[test]
fn a_restart_reuses_every_result_before_its_first_command() {
    let mut bodies = opening();
    bodies.extend([
        (1, entry::intent(&ask(1))),
        replied(1, 1, CODE),
        (1, entry::intent(&check(1))),
        judged(1, 1, "FAIL"),
        (1, entry::intent(&ask(2))),
        replied(1, 2, CODE),
        (1, entry::intent(&check(2))),
        (
            2,
            json!({"phase": "lease_acquired", "holder": {"pid": 8, "node": "local"}, "ttl_ms": 30000}),
        ),
        (2, entry::intent(&check(2))),
        judged(2, 2, "PASS"),
        (2, entry::intent(&Command::Conclude)),
        concluded(2, "PASS"),
    ]);
    let lines = timeline(&bodies);
    let second: Vec<&str> = lines
        .iter()
        .filter(|line| line["epoch"] == 2)
        .map(|line| line["event"].as_str().expect("event"))
        .collect();
    assert_eq!(
        second,
        [
            "lease.acquired",
            "base.reused",
            PREPARED[0],
            PREPARED[1],
            "model.receipt_reused",
            "patch.applied",
            "verification.reused",
            "model.receipt_reused",
            "patch.applied",
            "verification.started",
            "verification.verdict",
            "run.concluded",
        ]
    );
    let acquired = lines
        .iter()
        .find(|line| line["epoch"] == 2)
        .expect("epoch 2");
    assert_eq!(acquired["data"]["lease"]["lease_id"], "lease:run-a:2");
    assert_eq!(acquired["data"]["previous_epoch"], 1);
}

/// A newer version can have another prompt for the same attempt. It asks again, so it says
/// nothing about the old reply and its verdict.
#[test]
fn a_restart_that_asks_again_reuses_no_result() {
    let mut bodies = opening();
    bodies.extend([
        (1, entry::intent(&ask(1))),
        replied(1, 1, CODE),
        (1, entry::intent(&check(1))),
        judged(1, 1, "FAIL"),
        takeover(),
        (2, json!({"phase": "warmup", "request_ms": 3})),
        (2, entry::intent(&ask(1))),
        replied(2, 1, CODE),
    ]);
    let lines = timeline(&bodies);
    let second = names(&lines[11..]);
    assert_eq!(
        second,
        [
            "lease.recovered",
            "base.reused",
            PREPARED[0],
            PREPARED[1],
            "model.warmup",
            "model.requested",
            "model.receipt",
        ]
    );
}

/// The base was frozen again, so the code is verified again and the old verdict counts no more.
#[test]
fn a_verdict_about_another_base_is_not_reused() {
    let mut bodies = opening();
    bodies.extend([
        (1, entry::intent(&ask(1))),
        replied(1, 1, CODE),
        (1, entry::intent(&check(1))),
        judged(1, 1, "FAIL"),
        takeover(),
        (2, json!({"phase": "base_frozen", "base": "c2"})),
        (2, entry::intent(&check(1))),
        judged(2, 1, "PASS"),
    ]);
    let lines = timeline(&bodies);
    assert_eq!(
        names(&lines[11..]),
        [
            "lease.recovered",
            "base.frozen",
            PREPARED[0],
            PREPARED[1],
            "model.receipt_reused",
            "patch.applied",
            "verification.started",
            "verification.verdict",
        ]
    );
}

#[test]
fn a_base_that_is_frozen_again_is_not_reused() {
    let mut bodies = opening();
    bodies.extend([
        takeover(),
        (2, json!({"phase": "base_frozen", "base": "c2"})),
        (2, entry::intent(&ask(1))),
    ]);
    assert_eq!(
        names(&timeline(&bodies)[3..]),
        [
            "lease.recovered",
            "base.frozen",
            PREPARED[0],
            PREPARED[1],
            "model.requested",
        ]
    );
}

#[test]
fn a_reply_that_cannot_be_used_says_why() {
    let mut bodies = opening();
    bodies.push((1, entry::intent(&ask(1))));
    bodies.push(replied(1, 1, "Sorry, I cannot."));
    let lines = timeline(&bodies);
    assert_eq!(lines.last().expect("line")["event"], "model.invalid_output");
    assert_eq!(data(&lines, "model.invalid_output"), &json!({"attempt": 1}));

    bodies.pop();
    bodies.push((1, entry::result(&ask(1), &json!({"prompt_tokens": 3}))));
    let lines = timeline(&bodies);
    assert_eq!(lines.last().expect("line")["event"], "model.invalid_output");

    bodies.pop();
    bodies.push((1, entry::result(&ask(1), &json!({"error": "refused"}))));
    let lines = timeline(&bodies);
    assert_eq!(
        names(&lines[lines.len() - 2..]),
        ["model.receipt", "model.unavailable"]
    );
}

#[test]
fn a_repair_that_changed_nothing_is_not_verified() {
    let mut bodies = opening();
    bodies.extend([
        (1, entry::intent(&ask(1))),
        replied(1, 1, CODE),
        (1, entry::intent(&check(1))),
        judged(1, 1, "FAIL"),
        (1, entry::intent(&ask(2))),
        replied(1, 2, CODE),
        (1, entry::intent(&Command::Conclude)),
        concluded(1, "FAIL"),
    ]);
    let lines = timeline(&bodies);
    assert_eq!(
        data(&lines, "repair.no_progress"),
        &json!({"attempt": 2, "reason": "unchanged_candidate", "diff_sha256": "d1"})
    );
    assert_eq!(data(&lines, "run.concluded")["finalized"], false);
}

/// The model cannot see the file any more, so the run ended before the repair was looked at.
#[test]
fn a_repair_that_no_process_looked_at_is_not_called_unchanged() {
    for (outcome, said) in [("NOT_RUN", false), ("PASS", false), ("FAIL", true)] {
        let mut bodies = opening();
        bodies.extend([
            (1, entry::intent(&ask(1))),
            replied(1, 1, CODE),
            (1, entry::intent(&check(1))),
            judged(1, 1, "FAIL"),
            (1, entry::intent(&ask(2))),
            replied(1, 2, CODE),
            takeover(),
            (2, entry::intent(&Command::Conclude)),
            concluded(2, outcome),
        ]);
        let lines = timeline(&bodies);
        let events = names(&lines);
        assert_eq!(events.contains(&"repair.no_progress"), said, "{outcome}");
    }
}

#[test]
fn failures_around_the_run_are_shown_with_their_reason() {
    let mut bodies = opening();
    bodies.extend([
        (1, json!({"phase": "torn_tail_discarded", "bytes": 12})),
        (
            1,
            json!({"phase": "warmup", "request_ms": 3, "error": "refused"}),
        ),
        (
            1,
            json!({"phase": "tracker_failed", "step": "resolve_issue", "error": "404"}),
        ),
        (
            1,
            json!({"phase": "tracker_failed", "kind": "verdict", "error": "500"}),
        ),
        (
            1,
            json!({"phase": "tracker_failed", "step": "issue_update", "target": "In Review", "error": "refused"}),
        ),
    ]);
    let lines = timeline(&bodies);
    assert_eq!(
        data(&lines, "checkpoint.torn_tail_discarded"),
        &json!({"bytes": 12})
    );
    let warmup = data(&lines, "model.warmup");
    assert_eq!(warmup["ok"], false);
    assert_eq!(warmup["error"], "refused");
    let failed: Vec<&Value> = lines
        .iter()
        .filter(|line| line["event"] == "tracker.failed")
        .map(|line| &line["data"])
        .collect();
    assert_eq!(
        failed,
        [
            &json!({"step": "resolve_issue", "error": "404"}),
            &json!({"kind": "verdict", "error": "500"}),
            &json!({"step": "issue_update", "target": "In Review", "error": "refused"}),
        ]
    );
}

#[test]
fn status_changes_are_shown_applied_or_skipped() {
    let mut bodies = opening();
    let concluded_key = Command::Conclude.key(RUN);
    bodies.extend([
        (1, entry::intent(&ask(1))),
        (
            1,
            json!({"phase": "tracker_status", "subject": "started", "target": "In Progress", "outcome": "applied", "state_id": "s-progress", "updated": true}),
        ),
        concluded(1, "PASS"),
        (
            1,
            json!({"phase": "tracker_status", "subject": concluded_key, "target": "In Review", "outcome": "skipped", "reason": "no_state"}),
        ),
    ]);
    let lines = timeline(&bodies);
    let changed: Vec<&Value> = lines
        .iter()
        .filter(|line| line["event"] == "tracker.status")
        .map(|line| &line["data"])
        .collect();
    assert_eq!(
        changed,
        [
            &json!({"target": "In Progress", "outcome": "applied", "updated": true}),
            &json!({"target": "In Review", "outcome": "skipped", "reason": "no_state"}),
        ]
    );
}

/// The dashboard asks before a run has an evidence bundle, and may not be able to read
/// the workflow. Both leave gaps in the data and not in the timeline.
#[test]
fn what_the_caller_cannot_read_is_null() {
    let mut bodies = opening();
    bodies.push((1, json!({"phase": "warmup", "request_ms": 3})));
    let lines = events::timeline(RUN, &journal(&bodies), None, None);
    assert_eq!(
        data(&lines, "context.packed"),
        &json!({"items": null, "dropped": null})
    );
    assert_eq!(data(&lines, "run.started")["workflow"], Value::Null);
    assert_eq!(data(&lines, "model.warmup")["model"], Value::Null);
    assert!(events::timeline(RUN, &[], None, None).is_empty());
}

#[test]
fn a_restart_after_a_released_lease_names_the_epoch_before() {
    let mut bodies = opening();
    bodies.push((
        2,
        json!({"phase": "lease_acquired", "holder": {"pid": 8, "node": "local"}, "ttl_ms": 30000}),
    ));
    let lines = timeline(&bodies);
    assert_eq!(lines[3]["event"], "lease.acquired");
    assert_eq!(lines[3]["data"]["lease"]["lease_id"], "lease:run-a:2");
    assert_eq!(lines[3]["data"]["previous_epoch"], 1);
}

#[test]
fn a_run_that_did_not_pass_is_concluded_and_not_finalized() {
    let mut bodies = opening();
    bodies.extend([(1, entry::intent(&Command::Conclude)), concluded(1, "FAIL")]);
    let lines = timeline(&bodies);
    assert_eq!(
        names(&lines[5..]),
        ["deterministic.skipped", "run.concluded"],
        "the intent to conclude is no event"
    );
    assert_eq!(data(&lines, "run.concluded")["finalized"], false);
}
