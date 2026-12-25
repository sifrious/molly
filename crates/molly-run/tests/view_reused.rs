//! Which results of earlier processes a process went on from is found in the journal entries
//! alone, by the first thing that it did.

use molly_run::command::Command;
use molly_run::{entry, view};
use serde_json::{Value, json};

const CODE: &str = "```rust\nfn a() {}\n```";
const TALK: &str = "Sorry, I cannot.";

fn request(attempt: usize) -> Command {
    Command::ModelRequest {
        attempt,
        stage: "implement".to_owned(),
        prompt_sha256: "p".to_owned(),
        tier: None,
    }
}

fn check(attempt: usize) -> Command {
    Command::Verify {
        attempt,
        diff_sha256: "d".to_owned(),
    }
}

fn asks(attempt: usize) -> Value {
    entry::intent(&request(attempt))
}

fn reply(attempt: usize, response: &str) -> Value {
    entry::result(&request(attempt), &json!({"response": response}))
}

fn verifies(attempt: usize) -> Value {
    entry::intent(&check(attempt))
}

fn verdict(attempt: usize, outcome: &str) -> Value {
    let result = json!({"diff": "+ a", "verdict": {"outcome": outcome}});
    entry::result(&check(attempt), &result)
}

fn concludes() -> Value {
    entry::intent(&Command::Conclude)
}

fn conclusion(outcome: &str) -> Value {
    entry::result(&Command::Conclude, &json!({"verdict": outcome}))
}

fn lost(attempt: usize) -> Value {
    entry::interrupted(&request(attempt), 1)
}

fn warm_up() -> Value {
    json!({"phase": "warmup", "request_ms": 3})
}

/// What the last process went on from. There is a list of entries for each process, and a
/// result is given as its place in that list.
fn reused(processes: &[Vec<Value>]) -> Vec<(u64, usize)> {
    let mut entries = Vec::new();
    for (index, bodies) in processes.iter().enumerate() {
        for (at, body) in bodies.iter().enumerate() {
            entries.push(entry::seal(body.clone(), at, index as u64 + 1, 1000, ""));
        }
    }
    view::reused(&entries, processes.len() as u64)
        .iter()
        .map(|entry| {
            assert_eq!(entry["phase"], "result");
            let at = entry["seq"].as_u64().expect("seq") as usize;
            (entry["epoch"].as_u64().expect("epoch"), at)
        })
        .collect()
}

/// Two attempts, and only the first one was verified.
fn two_attempts() -> Vec<Value> {
    vec![
        asks(1),
        reply(1, CODE),
        verifies(1),
        verdict(1, "FAIL"),
        asks(2),
        reply(2, CODE),
    ]
}

#[test]
fn a_process_goes_on_from_every_result_before_its_first_command() {
    for (does, expected) in [
        (verifies(2), vec![(1, 1), (1, 3), (1, 5)]),
        (concludes(), vec![(1, 1), (1, 3), (1, 5)]),
        (asks(2), vec![(1, 1), (1, 3)]),
        (verifies(1), vec![(1, 1)]),
        (asks(1), vec![]),
    ] {
        let label = does.to_string();
        assert_eq!(reused(&[two_attempts(), vec![does]]), expected, "{label}");
    }
    let asks_again = vec![lost(2), asks(2), reply(2, CODE), verifies(2), concludes()];
    assert_eq!(
        reused(&[two_attempts(), asks_again]),
        [(1, 1), (1, 3)],
        "a lost request is no command of this process, and only the first command counts"
    );
}

/// A version with another prompt asks for the first attempt again. The old ones stay in the
/// journal.
#[test]
fn a_result_that_a_process_asked_for_again_is_not_reused_later() {
    let again = vec![asks(1), reply(1, CODE)];
    assert_eq!(reused(&[two_attempts(), again.clone()]), []);
    assert_eq!(
        reused(&[two_attempts(), again, vec![verifies(1)]]),
        [(2, 1)]
    );
    let further = vec![asks(1), reply(1, CODE), verifies(1), verdict(1, "FAIL")];
    assert_eq!(
        reused(&[two_attempts(), further.clone(), vec![asks(2)]]),
        [(2, 1), (2, 3)]
    );
    assert_eq!(
        reused(&[two_attempts(), further, vec![concludes()]]),
        [(2, 1), (2, 3)],
        "the second attempt belongs to the first one that was replaced"
    );
}

/// The base was frozen again, so the verdict was no longer about it.
#[test]
fn a_verdict_that_was_asked_for_again_is_not_reused() {
    let checks = vec![verifies(1), verdict(1, "PASS")];
    assert_eq!(reused(&[two_attempts(), checks.clone()]), [(1, 1)]);
    assert_eq!(
        reused(&[two_attempts(), checks, vec![concludes()]]),
        [(1, 1), (2, 1)]
    );
}

#[test]
fn a_process_that_did_nothing_yet_went_on_from_nothing() {
    assert_eq!(reused(&[two_attempts(), vec![]]), []);
    assert_eq!(reused(&[two_attempts(), vec![lost(2)]]), []);
    let next_one = [two_attempts(), vec![lost(2)], vec![verifies(2)]];
    assert_eq!(reused(&next_one), [(1, 1), (1, 3), (1, 5)]);
    assert_eq!(reused(&[vec![asks(1), reply(1, CODE), verifies(1)]]), []);
}

/// A process loads the model only before it sends the first request of the run.
#[test]
fn a_process_that_loads_the_model_went_on_from_nothing() {
    let failed = vec![warm_up(), concludes(), conclusion("NOT_RUN")];
    for before in [two_attempts(), vec![asks(1), reply(1, TALK)]] {
        assert_eq!(reused(&[before, failed.clone()]), []);
    }
}

/// The model cannot see the file, so this process ended the run and read no reply.
#[test]
fn a_run_that_ends_for_another_reason_went_on_from_nothing() {
    let ended = |outcome: &str| vec![concludes(), conclusion(outcome)];
    assert_eq!(reused(&[two_attempts(), ended("NOT_RUN")]), []);
    let judged = two_attempts()[..4].to_vec();
    assert_eq!(reused(&[judged, ended("NOT_RUN")]), []);
    assert_eq!(
        reused(&[two_attempts(), ended("FAIL")]),
        [(1, 1), (1, 3), (1, 5)],
        "a repair that changed nothing"
    );
}

#[test]
fn a_run_that_could_not_go_on_went_on_from_the_result_that_says_why() {
    let ended = vec![concludes(), conclusion("NOT_RUN")];
    let failed = entry::result(&request(1), &json!({"error": "refused"}));
    for last in [vec![asks(1), reply(1, TALK)], vec![asks(1), failed]] {
        assert_eq!(reused(&[last, ended.clone()]), [(1, 1)]);
    }
    let not_verified = vec![asks(1), reply(1, CODE), verifies(1), verdict(1, "NOT_RUN")];
    assert_eq!(reused(&[not_verified, ended]), [(1, 1), (1, 3)]);
}
