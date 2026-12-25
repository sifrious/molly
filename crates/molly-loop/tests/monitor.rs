//! What the monitor has to cover, and what happens with everything it flags.

mod support;

use molly_loop::step::Step;
use serde_json::{Value, json};
use support::example;

const MONITOR: Step = Step::Monitor;

fn refused(pointer: &str, value: Value) -> Vec<String> {
    let run = example().until(MONITOR).set(MONITOR, pointer, value);
    let (step, missing) = run.refused();
    assert_eq!(step, MONITOR);
    missing
}

#[test]
fn a_crawl_runs_every_half_hour_and_reaches_every_target() {
    for minutes in [0, 31] {
        assert_eq!(refused("/every_minutes", json!(minutes)), ["every_minutes"]);
    }
    let missing = refused("/crawls/0/visits", json!([]));
    assert_eq!(missing, vec!["crawls.visits[task page]"; 2]);
}

#[test]
fn an_event_without_a_name_and_a_bad_digest_are_refused() {
    let visit = "crawls[0].visits[task page]";
    let missing = refused("/crawls/0/visits/0/tracking/0/event", json!(" "));
    assert_eq!(missing, [format!("{visit}.tracking[0].event")]);
    let missing = refused("/crawls/0/visits/0/previous_sha256", json!("before"));
    assert_eq!(missing, [format!("{visit}.previous_sha256")]);
}

#[test]
fn every_flag_is_picked_up_by_a_follow_up() {
    for (item, field) in [
        (1, "work[parity:task page]"),
        (2, "work[tracking:task page]"),
    ] {
        let mut run = example();
        let work = run.record(Step::FollowUp)["work"].as_array_mut().unwrap();
        work.remove(item);
        assert_eq!(run.refused(), (Step::FollowUp, vec![field.to_owned()]));
    }
}

#[test]
fn a_release_that_did_not_work_opens_a_new_problem() {
    let watch = json!({
        "signals": {"original": "queued: true", "fix_worked": "queued: false", "where_logged": "the log"},
        "run": "run-1", "expectation": "start-reports-whether-a-job-was-added", "release": "1.0.1",
        "starts_at": "2026-01-05T13:00:00Z", "ends_at": "2026-01-12T13:00:00Z",
        "original_seen": 5, "fix_worked_seen": 0, "first_original_at": "2026-01-06T08:00:00Z"
    });
    let watched = || {
        let mut run = example();
        run.record(MONITOR)["watch"] = watch.clone();
        run
    };
    let field = "work[new_problem]".to_owned();
    assert_eq!(watched().refused(), (Step::FollowUp, vec![field]));

    let mut run = watched();
    let work = run.record(Step::FollowUp)["work"].as_array_mut().unwrap();
    work.push(json!({"kind": "new_problem", "subject": "task start", "text": "The reply is still wrong."}));
    assert!(run.load().is_ok());
    let finished = json!({"action": "finished", "ending": "not_fixed"});
    assert_eq!(serde_json::to_value(run.next()).unwrap(), finished);
}
