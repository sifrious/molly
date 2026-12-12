//! A run's status, result and receipts are read from its journal entries alone. The
//! entries below are literal, so each test shows exactly what a conclusion rests on.

use molly_run::command::Command;
use molly_run::view;
use serde_json::{Value, json};

const PROMPT: &str = "aaaa";
const DIFF: &str = "bbbb";

fn implement() -> Command {
    Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: PROMPT.to_owned(),
    }
}

/// Number the entries and give each a time, as the journal does.
fn journal(bodies: &[Value]) -> Vec<Value> {
    bodies
        .iter()
        .enumerate()
        .map(|(seq, body)| {
            let mut entry = body.clone();
            entry["seq"] = json!(seq);
            entry["at_ms"] = json!(1000 + 10 * seq);
            entry
        })
        .collect()
}

fn acquired() -> Value {
    json!({"phase": "lease_acquired", "holder": {"pid": 7, "node": "local"}, "ttl_ms": 30000, "epoch": 1})
}

fn started() -> Value {
    json!({"phase": "started", "task_sha256": "tttt", "workflow_sha256": "wwww", "epoch": 1})
}

fn frozen(base: &str, epoch: u64) -> Value {
    json!({"phase": "base_frozen", "base": base, "epoch": epoch})
}

fn recovered() -> Value {
    json!({"phase": "lease_recovered", "holder": {"pid": 8, "node": "local"}, "ttl_ms": 30000, "previous_holder": {"pid": 7, "node": "local"}, "expired_at_ms": 900, "epoch": 2})
}

fn asked(epoch: u64) -> Value {
    json!({"phase": "intent", "command": "model_request", "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": PROMPT}, "epoch": epoch})
}

fn lost() -> Value {
    json!({"phase": "interrupted", "command": "model_request", "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": PROMPT}, "lost_epoch": 1, "epoch": 2})
}

fn replied(epoch: u64, response: &str) -> Value {
    json!({"phase": "result", "command": "model_request", "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": PROMPT}, "result": {"response": response, "prompt_tokens": 100, "request_ms": 5}, "result_sha256": "x", "epoch": epoch})
}

fn judged(outcome: &str) -> Value {
    json!({"phase": "result", "command": "verify", "inputs": {"attempt": 1, "diff_sha256": DIFF}, "result": {"diff": "+ a", "verdict": {"outcome": outcome}}, "result_sha256": "x", "epoch": 1})
}

fn concluded(verdict: &str) -> Value {
    json!({"phase": "result", "command": "conclude", "inputs": {}, "result": {"verdict": verdict, "attempts": 1, "wall_ms": 12}, "result_sha256": "x", "epoch": 2})
}

#[test]
fn the_status_of_a_concluded_run_follows_its_verdict() {
    for (verdict, status) in [
        ("PASS", "succeeded"),
        ("REVIEW_REQUIRED", "needs_input"),
        ("FAIL", "failed"),
        ("NOT_RUN", "failed"),
        ("", "failed"),
    ] {
        let entries = journal(&[acquired(), started(), frozen("c1", 1), concluded(verdict)]);
        assert_eq!(view::status(&entries), status, "{verdict}");
        let conclusion = view::conclusion(&entries).expect("concluded");
        assert_eq!(conclusion["verdict"], verdict);
        assert_eq!(conclusion["attempts"], 1);
        assert_eq!(conclusion["epoch"], 2, "the epoch comes from the entry");
        assert_eq!(
            conclusion["resumed"], true,
            "a later epoch took the run over"
        );
    }
}

#[test]
fn a_run_that_its_first_process_concluded_was_not_resumed() {
    let mut first = concluded("PASS");
    first["epoch"] = json!(1);
    let conclusion = view::conclusion(&journal(&[first])).expect("concluded");
    assert_eq!(conclusion["epoch"], 1);
    assert_eq!(conclusion["resumed"], false);
}

#[test]
fn a_run_without_a_conclusion_is_preparing_until_its_base_is_frozen() {
    assert_eq!(view::status(&[]), "preparing");
    let mut bodies = vec![acquired(), started()];
    assert_eq!(view::status(&journal(&bodies)), "preparing");
    bodies.push(frozen("c1", 1));
    assert_eq!(view::status(&journal(&bodies)), "running");
    // A verdict of one attempt does not conclude a run.
    bodies.extend([asked(1), replied(1, "code"), judged("PASS")]);
    assert_eq!(view::status(&journal(&bodies)), "running");
    // Neither does saying that the run is about to conclude.
    bodies.push(json!({"phase": "intent", "command": "conclude", "inputs": {}, "epoch": 1}));
    assert_eq!(view::status(&journal(&bodies)), "running");
    assert_eq!(view::conclusion(&journal(&bodies)), None);
}

#[test]
fn the_started_entry_holds_the_digests_the_run_began_with() {
    assert_eq!(view::started(&journal(&[acquired()])), None);
    let entries = journal(&[acquired(), started()]);
    let found = view::started(&entries).expect("started");
    assert_eq!(found["task_sha256"], "tttt");
    assert_eq!(found["workflow_sha256"], "wwww");
}

#[test]
fn the_base_names_the_trusted_copy_of_the_epoch_that_froze_it() {
    assert_eq!(view::base(&journal(&[acquired(), started()])), None);
    let once = journal(&[acquired(), started(), frozen("c1", 1), recovered()]);
    assert_eq!(
        view::base(&once),
        Some(("c1", "work/trusted-e1".to_owned()))
    );
    // The copy was lost, so a later epoch froze the base again.
    let twice = journal(&[
        acquired(),
        started(),
        frozen("c1", 1),
        recovered(),
        frozen("c2", 2),
    ]);
    assert_eq!(
        view::base(&twice),
        Some(("c2", "work/trusted-e2".to_owned()))
    );
    assert_eq!(view::trusted_dir(3), "work/trusted-e3");
}

#[test]
fn a_receipt_is_the_inputs_the_epoch_and_the_result() {
    let entries = journal(&[asked(2), replied(2, "code")]);
    assert_eq!(
        view::receipt(&entries, &implement()),
        Some(
            json!({"attempt": 1, "stage": "implement", "prompt_sha256": PROMPT, "epoch": 2, "response": "code", "prompt_tokens": 100, "request_ms": 5})
        )
    );
}

#[test]
fn a_receipt_belongs_to_one_exact_command() {
    let entries = journal(&[asked(1), replied(1, "code")]);
    let other = Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: "another prompt".to_owned(),
    };
    assert_eq!(view::receipt(&entries, &other), None);
    assert_eq!(view::receipt(&journal(&[asked(1)]), &implement()), None);
    // The last result wins.
    let twice = journal(&[replied(1, "first"), replied(2, "second")]);
    assert_eq!(
        view::receipt(&twice, &implement()).expect("receipt")["response"],
        "second"
    );
}

#[test]
fn receipts_are_listed_by_name() {
    let entries = journal(&[
        acquired(),
        asked(1),
        recovered(),
        lost(),
        asked(2),
        replied(2, "code"),
        judged("PASS"),
        json!({"phase": "tracker", "subject": "started", "comment_id": "c", "epoch": 2}),
        concluded("PASS"),
    ]);
    let receipts = view::receipts(&entries);
    assert_eq!(
        receipts.keys().map(String::as_str).collect::<Vec<_>>(),
        ["finalize", "interrupted-001-e1", "model-001", "verify-001"]
    );
    assert_eq!(receipts["model-001"]["response"], "code");
    assert_eq!(receipts["verify-001"]["diff_sha256"], DIFF);
    assert_eq!(receipts["verify-001"]["verdict"]["outcome"], "PASS");
    assert_eq!(receipts["finalize"]["verdict"], "PASS");
    assert_eq!(receipts["interrupted-001-e1"]["outcome"], "interrupted");
}

#[test]
fn a_request_without_a_reply_is_lost_with_the_epoch_that_sent_it() {
    let sent = journal(&[acquired(), asked(1), recovered()]);
    assert_eq!(view::lost_epochs(&sent, &implement(), 2), [1]);
    assert!(
        view::lost_epochs(&sent, &implement(), 1).is_empty(),
        "this epoch's own request is still open"
    );
    let settled = journal(&[acquired(), asked(1), recovered(), lost(), asked(2)]);
    assert!(view::lost_epochs(&settled, &implement(), 2).is_empty());
    assert_eq!(
        view::lost_epochs(&settled, &implement(), 3),
        [2],
        "the second request was lost too, and the first is already settled"
    );
    let answered = journal(&[asked(1), asked(2), replied(2, "code")]);
    assert!(view::lost_epochs(&answered, &implement(), 3).is_empty());
}

#[test]
fn a_lost_request_was_still_sent_and_counts_as_not_run() {
    let entries = journal(&[asked(1), recovered(), lost(), asked(2), replied(2, "code")]);
    assert_eq!(
        view::lost_requests(&entries, 1),
        [json!({
            "attempt": 1,
            "stage": "implement",
            "prompt_sha256": PROMPT,
            "outcome": "interrupted",
            "verdict": "NOT_RUN",
            "epoch": 1,
            "note": "Sent before the holder was killed; the reply was lost, so the request is sent again.",
        })]
    );
    assert!(view::lost_requests(&entries, 2).is_empty());
}

#[test]
fn the_verification_of_an_attempt_is_its_last_one() {
    let entries = journal(&[asked(1), replied(1, "code"), judged("FAIL")]);
    assert_eq!(
        view::verified(&entries, 1),
        Some(
            json!({"attempt": 1, "diff_sha256": DIFF, "epoch": 1, "diff": "+ a", "verdict": {"outcome": "FAIL"}})
        )
    );
    assert_eq!(view::verified(&entries, 2), None, "another attempt");
    let twice = journal(&[judged("FAIL"), judged("PASS")]);
    assert_eq!(
        view::verified(&twice, 1).expect("verified")["verdict"]["outcome"],
        "PASS"
    );
}

#[test]
fn an_attempt_without_a_verify_result_is_not_verified() {
    let mut intent = judged("PASS");
    intent["phase"] = json!("intent");
    for (what, entry) in [
        ("the verifier was only about to run", intent),
        ("a model's reply is no verdict", replied(1, "code")),
        ("the conclusion belongs to no attempt", concluded("PASS")),
    ] {
        assert_eq!(view::verified(&journal(&[entry]), 1), None, "{what}");
    }
}

#[test]
fn a_warm_up_belongs_to_the_process_that_made_it() {
    let warm = |epoch: u64| json!({"phase": "warmup", "request_ms": 3, "epoch": epoch});
    let mut failed = warm(1);
    failed["error"] = json!("gone");
    let entries = journal(&[acquired(), failed, recovered(), asked(2)]);
    assert_eq!(view::warmup(&entries, 1).expect("epoch 1")["error"], "gone");
    assert_eq!(view::warmup(&entries, 2), None);
    let entries = journal(&[warm(1), warm(2)]);
    assert_eq!(view::warmup(&entries, 2).expect("epoch 2")["seq"], 1);
    assert_eq!(view::warmup(&entries, 3), None);
}

#[test]
fn a_lease_is_named_after_the_run_and_the_epoch() {
    assert_eq!(view::lease_id("run-a", 2), "lease:run-a:2");
    assert_eq!(
        view::lease("run-a", &recovered())["lease_id"],
        "lease:run-a:2"
    );
}

#[test]
fn the_run_state_names_the_last_lease_and_the_base() {
    let entries = journal(&[
        acquired(),
        started(),
        frozen("c1", 1),
        recovered(),
        asked(2),
    ]);
    assert_eq!(
        view::run_state("run-a", &entries),
        json!({
            "run": "run:run-a",
            "attempt": "attempt:run-a:1",
            "lease": {"lease_id": "lease:run-a:2", "epoch": 2, "holder": {"pid": 8, "node": "local"}, "ttl_ms": 30000},
            "base": "c1",
            "epochs": 2,
        })
    );
}

/// Entries written before the journal was the only record also hold `key`,
/// `inputs_sha256`, `receipt`, and a result that repeats the inputs.
#[test]
fn old_entries_give_the_same_answers() {
    let mut result = replied(2, "code");
    result["key"] = json!("k");
    result["receipt"] = json!("model-001");
    result["result"]["attempt"] = json!(1);
    result["result"]["stage"] = json!("implement");
    result["result"]["prompt_sha256"] = json!(PROMPT);
    result["result"]["epoch"] = json!(2);
    let mut interrupted = lost();
    interrupted["receipt"] = json!("interrupted-001-e1");
    interrupted["result"] = json!({"attempt": 1, "outcome": "interrupted", "epoch": 1});
    let entries = journal(&[interrupted, result]);
    assert_eq!(
        view::receipt(&entries, &implement()),
        view::receipt(&journal(&[replied(2, "code")]), &implement())
    );
    assert_eq!(
        view::lost_requests(&entries, 1),
        view::lost_requests(&journal(&[lost()]), 1)
    );
}
