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

/// What `view::unanswered` says to the process `epoch`.
fn unanswered(bodies: &[Value], epoch: u64) -> Option<(Command, u64)> {
    view::unanswered(&journal(bodies), epoch)
}

#[test]
fn a_request_without_a_reply_is_lost_with_the_epoch_that_sent_it() {
    let sent = [acquired(), asked(1), recovered()];
    assert_eq!(unanswered(&sent, 2), Some((implement(), 1)));
    assert_eq!(
        unanswered(&sent, 1),
        None,
        "this epoch's own request is still open"
    );
    let settled = [acquired(), asked(1), recovered(), lost(), asked(2)];
    assert_eq!(unanswered(&settled, 2), None);
    assert_eq!(
        unanswered(&settled, 3),
        Some((implement(), 2)),
        "the second request was lost too, and the first is already settled"
    );
    assert_eq!(unanswered(&[asked(1), replied(1, "code")], 2), None);
    let answered_later = [asked(1), asked(2), replied(2, "code")];
    assert_eq!(unanswered(&answered_later, 3), None);
    assert_eq!(unanswered(&[], 2), None);
}

#[test]
fn the_lost_request_that_was_sent_first_comes_first() {
    let mut entries = vec![asked(1), asked(2)];
    assert_eq!(unanswered(&entries, 3), Some((implement(), 1)));
    entries.push(lost());
    assert_eq!(unanswered(&entries, 3), Some((implement(), 2)));
    let mut second = lost();
    second["lost_epoch"] = json!(2);
    entries.push(second);
    assert_eq!(unanswered(&entries, 3), None);
}

/// A later process can have another prompt for the same attempt. Neither its reply nor
/// its own lost request says anything about the first one.
#[test]
fn a_request_is_lost_whatever_the_next_process_asks() {
    let another = || reworded(asked(2));
    let of_another = Command::parse(&another());
    let answered = [asked(1), another(), reworded(replied(2, "y"))];
    assert_eq!(unanswered(&answered, 3), Some((implement(), 1)));
    let both_lost = [asked(1), another(), lost()];
    assert_eq!(unanswered(&both_lost, 3), of_another.map(|it| (it, 2)));
    let settled = [asked(1), another(), reworded(lost())];
    assert_eq!(
        unanswered(&settled, 3),
        Some((implement(), 1)),
        "the entry about the other request settles only that one"
    );
}

#[test]
fn only_a_model_request_can_be_lost() {
    let mut verifying = judged("PASS");
    verifying["phase"] = json!("intent");
    let mut concluding = concluded("PASS");
    concluding["phase"] = json!("intent");
    concluding["epoch"] = json!(1);
    assert_eq!(unanswered(&[verifying, concluding], 2), None);
}

#[test]
fn a_lost_request_was_still_sent_and_counts_as_not_run() {
    assert_eq!(
        view::lost_request(&lost()),
        json!({
            "attempt": 1,
            "stage": "implement",
            "prompt_sha256": PROMPT,
            "outcome": "interrupted",
            "verdict": "NOT_RUN",
            "epoch": 1,
            "note": "Sent before the holder was killed; the reply was lost, so the request is sent again.",
        })
    );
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

/// The same attempt with another prompt: a process with another plan asked it.
fn reworded(mut entry: Value) -> Value {
    entry["inputs"]["prompt_sha256"] = json!("another prompt");
    entry
}

#[test]
fn a_reply_counts_while_it_is_the_last_one_to_its_attempt() {
    let entries = journal(&[replied(1, "x"), judged("PASS"), reworded(replied(2, "y"))]);
    assert_eq!(
        view::reply(&entries[..2], &implement()),
        view::receipt(&entries, &implement())
    );
    assert_eq!(view::reply(&entries, &implement()), None, "y replaced it");
    assert_eq!(view::reply(&journal(&[asked(1)]), &implement()), None);
    assert!(view::is_reply(&entries[0], 1) && view::is_reply(&entries[2], 1));
    assert!(!view::is_reply(&entries[0], 2), "another attempt");
    assert!(!view::is_reply(&entries[1], 1), "a verification");
    assert!(!view::is_reply(&asked(1), 1), "only a request");
}

#[test]
fn a_verification_belongs_to_the_last_reply_before_it() {
    let entries = journal(&[
        replied(1, "x"),
        judged("PASS"),
        reworded(replied(2, "y")),
        judged("FAIL"),
    ]);
    let outcome = |until: usize| {
        view::verified(&entries[..until], 1).map(|receipt| receipt["verdict"]["outcome"].clone())
    };
    assert_eq!(outcome(1), None);
    assert_eq!(outcome(2), Some(json!("PASS")));
    assert_eq!(outcome(3), None, "nothing verified y yet");
    assert_eq!(outcome(4), Some(json!("FAIL")));
}

#[test]
fn what_was_written_since_the_base_was_frozen() {
    let entries = journal(&[
        acquired(),
        frozen("c1", 1),
        replied(1, "x"),
        frozen("c2", 2),
        judged("PASS"),
    ]);
    assert_eq!(view::since_base(&entries), &entries[3..]);
    assert_eq!(view::since_base(&entries[..3]), &entries[1..3]);
    assert_eq!(view::since_base(&entries[..1]), &entries[..1], "no base");
    assert_eq!(view::since_base(&[]), &[] as &[Value]);
}

#[test]
fn a_request_that_was_answered_before_can_still_be_lost() {
    let mut entries = vec![asked(1), replied(1, "x"), reworded(replied(2, "y"))];
    assert_eq!(unanswered(&entries, 4), None);
    entries.push(asked(3));
    assert_eq!(unanswered(&entries, 4), Some((implement(), 3)));
    let mut settled = lost();
    settled["lost_epoch"] = json!(3);
    entries.push(settled);
    assert_eq!(unanswered(&entries, 4), None);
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
    assert_eq!(view::lost_request(&entries[0]), view::lost_request(&lost()));
}
