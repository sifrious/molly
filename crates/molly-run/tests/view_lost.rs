//! The requests that a killed process sent and got no reply to are found in the journal
//! entries alone.

mod entries;
mod reworded;

use entries::*;
use molly_run::command::Command;
use molly_run::view;
use serde_json::{Value, json};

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
            "note": reworded::NOTE,
        })
    );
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
