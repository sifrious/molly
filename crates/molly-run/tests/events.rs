//! The event timeline is worked out from journal entries. These tests write the entries
//! of whole runs and read the events back.

use molly_run::command::Command;
use molly_run::{Workflow, entry, events, load_workflow};
use serde_json::{Value, json};

const RUN: &str = "run-a";
fn workflow() -> Workflow {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/m1/workflow.yaml");
    load_workflow(&std::fs::read(path).expect("workflow")).expect("valid")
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

fn timeline(bodies: &[(u64, Value)]) -> Vec<Value> {
    events::timeline(RUN, &journal(bodies), Some(&workflow()))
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
fn each_entry_gives_a_numbered_event_with_its_epoch_and_time() {
    let mut bodies = opening();
    bodies.push((1, json!({"phase": "warmup", "request_ms": 3})));
    let lines = timeline(&bodies);
    assert_eq!(
        names(&lines),
        [
            "lease.acquired",
            "run.started",
            "base.frozen",
            "model.warmup"
        ]
    );
    assert_eq!(
        lines[2],
        json!({"seq": 2, "epoch": 1, "at_ms": 1002, "event": "base.frozen", "data": {"base": "c1"}})
    );
    assert_eq!(
        data(&lines, "lease.acquired"),
        &json!({"lease_id": "lease:run-a:1", "epoch": 1, "holder": {"pid": 7, "node": "local"}, "ttl_ms": 30000})
    );
    assert_eq!(
        data(&lines, "run.started"),
        &json!({"run_id": RUN, "task_sha256": "t", "workflow": "m1-bug-repair", "workflow_sha256": "w"})
    );
    assert_eq!(
        data(&lines, "model.warmup"),
        &json!({"model": "nemotron-3.5-super:120b-a12b-nvfp4", "ok": true, "request_ms": 3, "keep_alive": -1})
    );
}

#[test]
fn a_takeover_names_the_process_before_it() {
    let mut bodies = opening();
    bodies.push(takeover());
    let lines = timeline(&bodies);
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
fn a_tracker_post_says_what_it_was_about() {
    let verify = Command::Verify {
        attempt: 1,
        diff_sha256: "d1".to_owned(),
    };
    let post = |subject: String| {
        (
            1,
            json!({"phase": "tracker", "subject": subject, "comment_id": "c"}),
        )
    };
    let lines = timeline(&[
        post("started".to_owned()),
        post(verify.key(RUN)),
        post(Command::Conclude.key(RUN)),
    ]);
    let kinds: Vec<&Value> = lines.iter().map(|line| &line["data"]["kind"]).collect();
    assert_eq!(kinds, ["started", "verdict", "concluded"]);
    assert_eq!(lines[0]["event"], "tracker.posted");
    assert_eq!(
        lines[0]["data"],
        json!({"kind": "started", "comment_id": "c"})
    );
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
        ]
    );
}

/// The dashboard may not be able to read the workflow. That leaves gaps in the data and
/// not in the timeline.
#[test]
fn what_the_caller_cannot_read_is_null() {
    let mut bodies = opening();
    bodies.push((1, json!({"phase": "warmup", "request_ms": 3})));
    let lines = events::timeline(RUN, &journal(&bodies), None);
    assert_eq!(data(&lines, "run.started")["workflow"], Value::Null);
    assert_eq!(data(&lines, "model.warmup")["model"], Value::Null);
    assert!(events::timeline(RUN, &[], None).is_empty());
}
