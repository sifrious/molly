//! A citation counts only while the cited text is what it was.

mod support;

use molly_loop::facilitator::may_act;
use molly_loop::step::Step;
use serde_json::json;
use support::example;

#[test]
fn a_changed_or_missing_text_makes_the_citation_stale_and_an_unlisted_one_is_not_trusted() {
    let lock = "StartSavedTask::uniqueId";
    for sha256 in [Some("0".repeat(64)), None] {
        let mut run = example();
        let mut texts = run.texts.base.iter_mut();
        texts.find(|text| text.symbol == lock).unwrap().sha256 = sha256;
        assert_eq!(
            run.refused(),
            (Step::Statement, vec!["condition".to_owned()])
        );
        assert!(!may_act(&run.load().unwrap(), &run.texts));
    }
    let mut run = example();
    run.texts.base.retain(|text| text.symbol != lock);
    assert_eq!(run.refused().1, ["condition"]);
}

#[test]
fn a_quote_that_the_signal_does_not_hold_is_refused() {
    let run = example().until(Step::Statement).set(
        Step::Statement,
        "/actor/citations/0/quote",
        json!("A person"),
    );
    assert_eq!(run.refused().1, ["actor"]);
}

#[test]
fn two_digests_for_one_text_support_nothing() {
    let mut run = example();
    let mut twice = run.texts.base.clone();
    for text in &mut twice {
        text.sha256 = Some("0".repeat(64));
    }
    run.texts.base.extend(twice);
    assert!(!may_act(&run.load().unwrap(), &run.texts));
    assert_eq!(run.refused().0, Step::Hypothesis);
}
