//! An atomic task survives the death of its process at each of the four points where work is
//! durable and the next step has not finished (MME-9517):
//!
//! 1. RED and the test lock are in the journal, and no model request was sent.
//! 2. A model request was sent, and its reply never arrived.
//! 3. The GREEN verdict is in the journal, and the run is not concluded.
//! 4. The code was applied, and GREEN has no verdict.
//!
//! A process that takes over never runs RED again, never applies the same code twice, never asks
//! the model or the verifier for what the journal already holds, and never decides `PASS`
//! itself. The protected files keep the locked digests from RED to GREEN. A lost request counts
//! against the budget, and an effect that is lost twice stops the run.
//!
//! The first two points use a process killed with SIGKILL. The others cut the journal of a whole
//! run after the entry where the process died, which is what SIGKILL leaves between two fsynced
//! appends.

mod support;

use std::sync::OnceLock;

use serde_json::Value;
use support::standalone::{
    count, crashed_after, document, edit, fixture, is, own_copy, reference, run_of, silent_model,
    stage,
};
use support::{Reply, Run, fake_ollama, kill_9, wait_until};

const FIXTURE: &str = "cli-option";

/// One whole run of the fixture, for the tests that cut its journal.
fn whole() -> &'static Run {
    static WHOLE: OnceLock<Run> = OnceLock::new();
    WHOLE.get_or_init(|| {
        let model = fake_ollama(vec![reference(FIXTURE)]);
        let run = run_of(FIXTURE, "atomic-whole", &model.url);
        let (code, document) = run.once();
        assert_eq!(code, 0, "{document}");
        assert_eq!(document["verdict"], "PASS", "{document}");
        run
    })
}

/// The digests of the protected files that the fixture's task approves.
fn approved() -> Value {
    let task: Value =
        serde_json::from_slice(&std::fs::read(fixture(FIXTURE).task()).expect("task"))
            .expect("json");
    task["test_contract"]["protected_sha256"].clone()
}

/// A run that ended in `PASS` kept the lock: the approved digests at RED, at the lock, after the
/// apply and at GREEN, and one run id on every stage of its receipt.
fn assert_locked_pass(run: &Run, (code, summary): &(i32, Value)) {
    assert_eq!(*code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS", "{summary}");
    let approved = approved();
    let lock = document(run, "test-lock.json");
    assert_eq!(lock["protected_sha256"], approved);
    assert_eq!(lock["verifier_protected_sha256"], approved);
    let receipt = document(run, "receipt.json");
    assert_eq!(receipt["run_id"], run.run_id);
    assert_eq!(stage(&receipt, "green")["protected_sha256"], approved);
    assert_eq!(stage(&receipt, "green")["outcome"], "PASS");
    for apply in stage(&receipt, "implement")["applies"]
        .as_array()
        .expect("applies")
    {
        let attempt = apply["attempt"].as_u64().expect("attempt");
        let recorded = document(run, &format!("apply/attempt-{attempt}.json"));
        assert_eq!(recorded["protected_sha256"], approved);
    }
    let verdict = document(run, "verdict.json");
    assert_eq!(verdict["outcome"], "PASS", "the verifier decided it");
    assert!(
        verdict["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .any(|check| check["check"] == "protected_integrity" && check["result"] == "pass"),
        "{verdict}"
    );
}

#[test]
fn red_and_the_lock_are_kept_when_the_process_dies_before_the_model_request() {
    let mut run = run_of(FIXTURE, "atomic-cp1", &silent_model());
    let mut child = run.spawn();
    wait_until("the test lock", || {
        run.journal()
            .iter()
            .any(|entry| entry["phase"] == "test_locked")
    });
    // The warm-up never returns, so nothing after the lock can happen.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(count(&run.journal(), "intent", Some("model_request")), 0);
    kill_9(&mut child);
    run.expire_lease();

    let model = fake_ollama(vec![reference(FIXTURE)]);
    run.ollama.clone_from(&model.url);
    let ended = run.once();

    assert_locked_pass(&run, &ended);
    let journal = run.journal();
    assert_eq!(count(&journal, "intent", Some("red")), 1, "RED ran once");
    assert_eq!(count(&journal, "result", Some("red")), 1);
    assert_eq!(
        count(&journal, "test_locked", None),
        1,
        "the lock was written once"
    );
    assert_eq!(model.hits(), 1);
    let events = run.events();
    assert!(events.contains(&"red.reused".to_owned()), "{events:?}");
    assert!(
        events.contains(&"test_lock.reused".to_owned()),
        "{events:?}"
    );

    // The same point, from a cut journal.
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let cut = crashed_after(
        FIXTURE,
        whole(),
        |entry| entry["phase"] == "test_locked",
        &model.url,
    );
    let ended = cut.once();
    assert_locked_pass(&cut, &ended);
    assert_eq!(count(&cut.journal(), "intent", Some("red")), 1);
    assert_eq!(model.hits(), 1);
}

#[test]
fn a_model_request_lost_with_its_process_is_settled_and_counted() {
    let hung = fake_ollama(vec![Reply::Hang]);
    let mut run = run_of(FIXTURE, "atomic-cp2", &hung.url);
    let mut child = run.spawn();
    wait_until("the model request", || {
        count(&run.journal(), "intent", Some("model_request")) == 1
    });
    wait_until("the request to arrive", || hung.hits() == 1);
    kill_9(&mut child);
    run.expire_lease();

    let model = fake_ollama(vec![reference(FIXTURE)]);
    run.ollama.clone_from(&model.url);
    let ended = run.once();

    assert_locked_pass(&run, &ended);
    let journal = run.journal();
    assert_eq!(count(&journal, "interrupted", Some("model_request")), 1);
    assert_eq!(
        count(&journal, "intent", Some("model_request")),
        2,
        "the lost one counts"
    );
    assert_eq!(count(&journal, "intent", Some("red")), 1, "RED ran once");
    assert_eq!(model.hits(), 1);
    let receipt = document(&run, "receipt.json");
    assert_eq!(receipt["reconciled"]["interrupted_model_requests"], 1);
}

#[test]
fn lost_model_requests_use_up_the_budget() {
    let hung = fake_ollama(vec![Reply::Hang]);
    let mut run = own_copy(FIXTURE, "atomic-cp2-budget", &hung.url);
    // One patch and one repair: two requests in all.
    edit(
        &run,
        "workflow.yaml",
        "max_attempts: 2,",
        "max_attempts: 1,",
    );
    for lost in 1..=2 {
        let mut child = run.spawn();
        wait_until("the model request", || {
            count(&run.journal(), "intent", Some("model_request")) == lost
        });
        wait_until("the request to arrive", || hung.hits() == lost);
        kill_9(&mut child);
        run.expire_lease();
    }

    let model = fake_ollama(vec![reference(FIXTURE)]);
    run.ollama.clone_from(&model.url);
    let (code, summary) = run.once();

    assert_eq!(code, 3, "{summary}");
    assert_eq!(summary["verdict"], "NOT_RUN");
    assert_eq!(model.hits(), 0, "no request over the budget");
    let verdict = document(&run, "verdict.json");
    let blockers = verdict["blockers"].to_string();
    assert!(blockers.contains("budget_exhausted: 2 of 2"), "{blockers}");
    assert!(blockers.contains("no_valid_patch"), "{blockers}");
    let journal = run.journal();
    assert_eq!(count(&journal, "interrupted", Some("model_request")), 2);
    assert_eq!(count(&journal, "intent", Some("model_request")), 2);
    assert_eq!(count(&journal, "intent", Some("red")), 1);
    assert_eq!(count(&journal, "intent", Some("apply")), 0);
}

#[test]
fn a_recorded_green_verdict_is_concluded_without_asking_again() {
    // The process died after the verdict, or after it began to conclude.
    for (label, phase, command) in [
        ("the verdict", "result", "verify"),
        ("the conclusion began", "intent", "conclude"),
    ] {
        let model = fake_ollama(vec![reference(FIXTURE)]);
        let run = crashed_after(
            FIXTURE,
            whole(),
            |entry| is(entry, phase, command, None),
            &model.url,
        );
        let ended = run.once();

        assert_locked_pass(&run, &ended);
        assert_eq!(model.hits(), 0, "{label}: the model was asked again");
        let journal = run.journal();
        assert_eq!(count(&journal, "intent", Some("verify")), 1, "{label}");
        assert_eq!(count(&journal, "result", Some("verify")), 1, "{label}");
        assert_eq!(count(&journal, "intent", Some("apply")), 1, "{label}");
        let last = journal.last().expect("entries");
        assert!(is(last, "result", "conclude", None), "{label}: {last}");
        assert_eq!(
            document(&run, "verdict.json"),
            document(whole(), "verdict.json"),
            "{label}: the recorded verdict is the one concluded"
        );
        assert_eq!(
            stage(&document(&run, "receipt.json"), "green")["seq"],
            stage(&document(whole(), "receipt.json"), "green")["seq"],
            "{label}: the receipt rests on the recorded verdict"
        );
        assert!(
            support::standalone::bundle(&run)
                .join("bundle.sha256")
                .is_file()
        );
    }
}

#[test]
fn applied_code_is_never_applied_twice() {
    let whole_diff = stage(&document(whole(), "receipt.json"), "receipt")["diff_sha256"].clone();

    // The apply is recorded: it is reused, and the code is not written again.
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let run = crashed_after(
        FIXTURE,
        whole(),
        |entry| is(entry, "result", "apply", None),
        &model.url,
    );
    let ended = run.once();
    assert_locked_pass(&run, &ended);
    let journal = run.journal();
    assert_eq!(count(&journal, "intent", Some("apply")), 1);
    assert_eq!(count(&journal, "result", Some("apply")), 1);
    assert_eq!(count(&journal, "intent", Some("verify")), 1);
    assert_eq!(model.hits(), 0);
    assert_eq!(
        stage(&document(&run, "receipt.json"), "receipt")["diff_sha256"],
        whole_diff
    );

    // The apply began and its result is unknown: it is recorded as interrupted, and the same code
    // goes once onto the fresh candidate of the new process.
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let run = crashed_after(
        FIXTURE,
        whole(),
        |entry| is(entry, "intent", "apply", None),
        &model.url,
    );
    let ended = run.once();
    assert_locked_pass(&run, &ended);
    let journal = run.journal();
    assert_eq!(count(&journal, "interrupted", Some("apply")), 1);
    let intents: Vec<&Value> = journal
        .iter()
        .filter(|entry| is(entry, "intent", "apply", None))
        .collect();
    assert_eq!(intents.len(), 2);
    assert_eq!(
        intents[0]["inputs"], intents[1]["inputs"],
        "the same effect"
    );
    assert_eq!(count(&journal, "result", Some("apply")), 1);
    assert_eq!(model.hits(), 0);
    assert_eq!(
        stage(&document(&run, "receipt.json"), "receipt")["diff_sha256"],
        whole_diff
    );
    let receipt = document(&run, "receipt.json");
    assert_eq!(receipt["reconciled"]["interrupted_effects"], 1);

    // GREEN began and its verdict is unknown: the run says so and verifies again.
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let run = crashed_after(
        FIXTURE,
        whole(),
        |entry| is(entry, "intent", "verify", None),
        &model.url,
    );
    let ended = run.once();
    assert_locked_pass(&run, &ended);
    let journal = run.journal();
    assert_eq!(count(&journal, "reconciled", None), 1);
    assert_eq!(count(&journal, "intent", Some("verify")), 2);
    assert_eq!(count(&journal, "result", Some("verify")), 1);
    assert_eq!(count(&journal, "intent", Some("apply")), 1);
    assert_eq!(model.hits(), 0);
    let receipt = document(&run, "receipt.json");
    assert_eq!(receipt["reconciled"]["reconciled_verifications"], 1);
}

#[test]
fn an_effect_lost_twice_stops_the_run() {
    for command in ["apply", "verify"] {
        let model = fake_ollama(vec![reference(FIXTURE)]);
        let once = crashed_after(
            FIXTURE,
            whole(),
            |entry| is(entry, "intent", command, None),
            &model.url,
        );
        let (code, summary) = once.once();
        assert_eq!(code, 0, "{summary}");

        // The process that took over dies at the same point.
        let twice = crashed_after(
            FIXTURE,
            &once,
            |entry| is(entry, "intent", command, Some(2)),
            &model.url,
        );
        let (code, summary) = twice.once();

        assert_eq!(code, 3, "{command}: {summary}");
        assert_eq!(summary["verdict"], "NOT_RUN", "{command}");
        let verdict = document(&twice, "verdict.json");
        let blockers = verdict["blockers"].to_string();
        assert!(blockers.contains("effect_lost_repeatedly"), "{blockers}");
        assert!(blockers.contains("2 times"), "{blockers}");
        let journal = twice.journal();
        assert_eq!(
            count(&journal, "intent", Some(command)),
            2,
            "{command} did not start a third time"
        );
        assert_eq!(model.hits(), 0);
        assert_ne!(verdict["outcome"], "PASS");
    }
}

#[test]
fn a_changed_base_gets_its_own_red_and_lock() {
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let first = own_copy(FIXTURE, "atomic-stale-base", &model.url);
    let (code, summary) = first.once();
    assert_eq!(code, 0, "{summary}");

    // The process died after the apply, and then somebody changed the repository.
    let model = fake_ollama(vec![reference(FIXTURE)]);
    let run = crashed_after(
        FIXTURE,
        &first,
        |entry| is(entry, "result", "apply", None),
        &model.url,
    );
    std::fs::remove_dir_all(run.state().join("work/trusted-e1")).expect("the frozen base");
    let lib = run.task.with_file_name("repo/src/lib.rs");
    let source = std::fs::read_to_string(&lib).expect("lib.rs");
    std::fs::write(
        &lib,
        format!("//! Changed after the first process.\n{source}"),
    )
    .expect("lib");
    let ended = run.once();

    assert_locked_pass(&run, &ended);
    let journal = run.journal();
    let bases: Vec<&Value> = journal
        .iter()
        .filter(|entry| entry["phase"] == "base_frozen")
        .map(|entry| &entry["base"])
        .collect();
    assert_eq!(bases.len(), 2, "the base was frozen again");
    assert_ne!(bases[0], bases[1]);
    assert_eq!(
        count(&journal, "intent", Some("red")),
        2,
        "one RED per base"
    );
    assert_eq!(count(&journal, "test_locked", None), 2, "one lock per base");
    assert_eq!(
        count(&journal, "result", Some("apply")),
        2,
        "the old apply is not reused"
    );
    assert_eq!(model.hits(), 1);
    let verdict = document(&run, "verdict.json");
    assert_eq!(
        &verdict["frozen_base"], bases[1],
        "GREEN is about the new base"
    );
    assert_eq!(document(&run, "test-lock.json")["base"], *bases[1]);
}
