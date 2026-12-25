//! A run's status, result and receipts are read from its journal entries alone.

mod entries;

use entries::*;
use molly_run::command::Command;
use molly_run::view;
use serde_json::{Value, json};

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
fn every_verification_of_every_epoch_has_a_directory_of_its_own() {
    assert_eq!(view::verify_dir("verify-001", 1), "work/verify-001-e1");
    assert_eq!(view::verify_dir("verify-012", 3), "work/verify-012-e3");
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
        tier: None,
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

/// Journals from before the program was recorded have no digest of it.
#[test]
fn a_lease_names_the_program_when_the_entry_has_it() {
    assert_eq!(
        view::lease("run-a", &recovered()).get("program_sha256"),
        None
    );
    let mut entry = recovered();
    entry["program_sha256"] = json!("cccc");
    let expected = json!({"lease_id": "lease:run-a:2", "epoch": 2, "holder": {"pid": 8, "node": "local"}, "program_sha256": "cccc", "ttl_ms": 30000});
    assert_eq!(view::lease("run-a", &entry), expected);
    let entries = journal(&[acquired(), entry]);
    assert_eq!(view::run_state("run-a", &entries)["lease"], expected);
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
