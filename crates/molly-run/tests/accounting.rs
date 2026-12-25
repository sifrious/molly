//! What became of the model requests and what they cost, worked out from recorded journals
//! and compared with the evidence that those runs wrote.

mod recorded;

use molly_run::accounting::{accounting, attempts, summary, warmups};
use molly_run::command::Command;
use molly_run::entry;
use molly_run::next::Conclusion;
use serde_json::{Value, json};

fn requests(run: &str) -> Vec<Value> {
    attempts(
        &recorded::last_plan(run),
        &recorded::journal(run),
        &recorded::conclusion(run),
    )
}

fn recorded_requests(run: &str) -> Vec<Value> {
    let files = recorded::evidence(run);
    let text = String::from_utf8(files["model-requests.jsonl"].clone()).expect("utf-8");
    text.lines()
        .map(|line| serde_json::from_str(line).expect("json line"))
        .collect()
}

/// Both values with their keys in the order they are written in, field by field, so a
/// failure names the field.
fn assert_same(label: &str, actual: &Value, expected: &Value) {
    let (Some(actual), Some(expected)) = (actual.as_object(), expected.as_object()) else {
        assert_eq!(actual, expected, "{label}");
        return;
    };
    for (field, value) in expected {
        let found = actual.get(field).unwrap_or(&Value::Null);
        assert_same(&format!("{label}.{field}"), found, value);
    }
    let keys = |object: &serde_json::Map<String, Value>| object.keys().cloned().collect::<Vec<_>>();
    assert_eq!(
        keys(actual),
        keys(expected),
        "{label}, the order of the keys"
    );
}

#[test]
fn every_request_is_recorded_with_its_outcome() {
    for run in recorded::with_evidence() {
        let (actual, expected) = (requests(run), recorded_requests(run));
        assert_eq!(
            actual.len(),
            expected.len(),
            "{run}, the number of requests"
        );
        for (index, (actual, expected)) in actual.iter().zip(&expected).enumerate() {
            assert_same(&format!("{run}, request {}", index + 1), actual, expected);
        }
    }
}

#[test]
fn a_lost_request_comes_before_the_answer_to_the_same_attempt() {
    let outcomes: Vec<Value> = requests("lost-request")
        .iter()
        .map(|request| json!([request["attempt"], request["outcome"]]))
        .collect();
    assert_eq!(
        outcomes,
        [json!([1, "interrupted"]), json!([1, "patch_proposed"])]
    );
}

/// The journals were written with accounting schema 1, and the summary still holds what it said.
#[test]
fn the_summary_adds_up_the_requests() {
    for run in recorded::with_evidence() {
        let last = recorded::journal(run).pop().expect("entry");
        let wall_ms = last["result"]["wall_ms"].as_u64().expect("wall_ms");
        let actual = summary(&requests(run), &recorded::conclusion(run), wall_ms);
        recorded::assert_extends_schema_1(run, &actual, &last["result"]);
    }
}

#[test]
fn a_total_that_no_request_reported_is_unknown_and_not_zero() {
    let run = "lost-request-and-failed-warm-up";
    let last = recorded::journal(run).pop().expect("entry");
    assert_eq!(last["result"]["prompt_tokens"], 0, "what schema 1 wrote");
    let actual = summary(&requests(run), &recorded::conclusion(run), 5);
    assert_eq!(actual["model_requests"], 1);
    assert_eq!(actual["accounting"]["interrupted_requests"], 1);
    assert_eq!(actual["prompt_tokens"], Value::Null);
    assert_eq!(actual["completion_tokens"], Value::Null);
    assert_eq!(actual["accounting"]["completeness"], "unknown");

    let nothing = summary(&[], &recorded::conclusion("failed-warm-up"), 5);
    assert_eq!(nothing["prompt_tokens"], 0, "no request, exactly no tokens");
    assert_eq!(nothing["accounting"]["completeness"], "complete");
}

#[test]
fn a_conclusion_without_an_outcome_is_summed_up_as_not_run() {
    let mut conclusion = recorded::conclusion("repaired");
    conclusion.verdict = json!({});
    assert_eq!(summary(&[], &conclusion, 5)["verdict"], "NOT_RUN");
}

/// The last process can end at a lower attempt than an earlier one had reached: the repair
/// was lost, the base was frozen again, and the first patch passes on it.
#[test]
fn the_attempts_are_the_patches_and_repairs_that_were_asked_for() {
    let attempts = |requests: &[Value]| {
        let conclusion = recorded::conclusion("repaired");
        summary(requests, &conclusion, 5)["attempts"].clone()
    };
    let answered = |attempt: usize| json!({"attempt": attempt, "outcome": "patch_proposed"});
    let lost = |attempt: usize| json!({"attempt": attempt, "outcome": "interrupted"});
    assert_eq!(attempts(&[]), 0, "nothing was asked for");
    assert_eq!(attempts(&[lost(1)]), 1, "a lost request was sent");
    assert_eq!(attempts(&[lost(1), answered(1)]), 1, "asked for twice");
    assert_eq!(attempts(&[answered(1), answered(2), answered(3)]), 3);
    assert_eq!(attempts(&[answered(1), lost(2)]), 2, "ended at the first");
    assert_eq!(attempts(&[answered(1), answered(2), answered(1)]), 2);
}

#[test]
fn the_accounting_holds_the_requests_and_the_totals() {
    for run in recorded::with_evidence() {
        let last = recorded::journal(run).pop().expect("entry");
        let expected: Value =
            serde_json::from_slice(&recorded::evidence(run)["accounting.json"]).expect("json");
        assert_same(
            run,
            &accounting(
                &requests(run),
                &warmups(&recorded::last_plan(run), &recorded::journal(run)),
                &summary(&requests(run), &recorded::conclusion(run), wall_ms(&last)),
                recorded::last_plan(run).epoch,
            ),
            &expected,
        );
    }
}

fn wall_ms(last: &Value) -> u64 {
    last["result"]["wall_ms"].as_u64().expect("wall_ms")
}

#[test]
fn a_verdict_without_an_outcome_stays_empty() {
    let mut entries = recorded::journal("repaired");
    for entry in &mut entries {
        if entry["command"] == "verify" && entry["phase"] == "result" {
            entry["result"]["verdict"] = json!({});
        }
    }
    let requests = attempts(&recorded::last_plan("repaired"), &entries, &ended("PASS"));
    assert_eq!(requests[0]["outcome"], "patch_proposed");
    assert_eq!(requests[0]["verdict"], Value::Null);
}

/// The first request with this prompt, as the process `epoch` sent it.
fn request(prompt: &str) -> Command {
    Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: prompt.to_owned(),
        tier: None,
    }
}

fn replied(prompt: &str) -> Value {
    let reply = json!({"response": format!("```rust\nfn {prompt}() {{}}\n```")});
    entry::result(&request(prompt), &reply)
}

fn verified(diff: &str, outcome: &str) -> Value {
    let command = Command::Verify {
        attempt: 1,
        diff_sha256: diff.to_owned(),
    };
    let result = json!({"diff": diff, "verdict": {"outcome": outcome}});
    entry::result(&command, &result)
}

fn ended(outcome: &str) -> Conclusion {
    Conclusion {
        verdict: json!({"outcome": outcome}),
        diff: String::new(),
    }
}

/// What became of each request, for a run with these entries that ended in `FAIL`.
fn outcomes(bodies: Vec<Value>) -> Vec<Value> {
    outcomes_of(bodies, "FAIL")
}

fn outcomes_of(bodies: Vec<Value>, outcome: &str) -> Vec<Value> {
    let entries: Vec<Value> = bodies
        .into_iter()
        .enumerate()
        .map(|(seq, body)| entry::seal(body, seq, 1, 1000, ""))
        .collect();
    attempts(&recorded::last_plan("passed"), &entries, &ended(outcome))
        .iter()
        .map(|request| {
            json!([
                request["prompt_sha256"],
                request["outcome"],
                request["verdict"]
            ])
        })
        .collect()
}

#[test]
fn two_replies_to_one_attempt_keep_their_own_verdicts() {
    let mut journal = vec![replied("x"), verified("+ x", "PASS"), replied("y")];
    let unverified = outcomes(journal.clone());
    assert_eq!(unverified[0], json!(["x", "patch_proposed", "PASS"]));
    assert_ne!(unverified[1][2], "PASS", "nothing verified the code of y");
    journal.push(verified("+ y", "FAIL"));
    assert_eq!(
        outcomes(journal),
        [
            json!(["x", "patch_proposed", "PASS"]),
            json!(["y", "patch_proposed", "FAIL"])
        ]
    );
}

/// A process died before it could verify the code, and the next one asked something else.
#[test]
fn code_that_was_replaced_before_it_was_verified_counts_as_not_run() {
    assert_eq!(
        outcomes(vec![replied("x"), replied("y"), verified("+ y", "PASS")]),
        [
            json!(["x", "patch_proposed", "NOT_RUN"]),
            json!(["y", "patch_proposed", "PASS"])
        ]
    );
}

/// Only a run that ends in `FAIL` looked at the code and found the same patch again. Any other
/// one ended before that, for example because the model does not see the file any more.
#[test]
fn code_that_no_process_looked_at_counts_as_not_run() {
    let unchanged = json!(["x", "no_progress", "FAIL"]);
    assert_eq!(outcomes_of(vec![replied("x")], "FAIL"), [unchanged]);
    for outcome in ["NOT_RUN", "PASS", "REVIEW_REQUIRED"] {
        assert_eq!(
            outcomes_of(vec![replied("x")], outcome),
            [json!(["x", "patch_proposed", "NOT_RUN"])],
            "{outcome}"
        );
        assert_eq!(
            outcomes_of(vec![replied("x"), verified("+ x", "FAIL")], outcome),
            [json!(["x", "patch_proposed", "FAIL"])],
            "{outcome}, a verdict stays what it was"
        );
    }
}

#[test]
fn a_lost_request_is_counted_once_when_its_attempt_has_two_replies() {
    let lost = entry::interrupted(&request("x"), 1);
    assert_eq!(
        outcomes(vec![
            lost,
            replied("x"),
            verified("+ x", "PASS"),
            replied("y"),
            verified("+ y", "FAIL")
        ]),
        [
            json!(["x", "interrupted", "NOT_RUN"]),
            json!(["x", "patch_proposed", "PASS"]),
            json!(["y", "patch_proposed", "FAIL"])
        ]
    );
}
