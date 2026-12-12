//! What became of the model requests and what they cost, worked out from recorded journals
//! and compared with the evidence that those runs wrote.

mod recorded;

use molly_run::accounting::{accounting, attempts, summary};
use serde_json::{Value, json};

fn requests(run: &str) -> Vec<Value> {
    attempts(&recorded::last_plan(run), &recorded::journal(run))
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

#[test]
fn the_summary_adds_up_the_requests() {
    for run in recorded::with_evidence() {
        let last = recorded::journal(run).pop().expect("entry");
        let wall_ms = last["result"]["wall_ms"].as_u64().expect("wall_ms");
        let actual = summary(&requests(run), &recorded::conclusion(run), wall_ms);
        assert_same(run, &actual, &last["result"]);
    }
}

#[test]
fn a_conclusion_without_an_outcome_is_summed_up_as_not_run() {
    let mut conclusion = recorded::conclusion("repaired");
    conclusion.verdict = json!({});
    assert_eq!(summary(&[], &conclusion, 5)["verdict"], "NOT_RUN");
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
                &last["result"],
                recorded::last_plan(run).epoch,
            ),
            &expected,
        );
    }
}

#[test]
fn a_verdict_without_an_outcome_stays_empty() {
    let mut entries = recorded::journal("repaired");
    for entry in &mut entries {
        if entry["command"] == "verify" && entry["phase"] == "result" {
            entry["result"]["verdict"] = json!({});
        }
    }
    let requests = attempts(&recorded::last_plan("repaired"), &entries);
    assert_eq!(requests[0]["outcome"], "patch_proposed");
    assert_eq!(requests[0]["verdict"], Value::Null);
}
