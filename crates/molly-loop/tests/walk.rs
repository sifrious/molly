//! The example run, step by step, and everything that stops it before it acts.

mod support;

use molly_loop::entry::StopCause;
use molly_loop::facilitator::{Action, Ending, Reason, may_act, next, next_of_each};
use molly_loop::run::Return;
use molly_loop::step::Step;
use serde_json::{Value, json};
use support::{example, person};

fn runs(action: &Action, wanted: Step) -> bool {
    matches!(action, Action::Run { step, .. } if *step == wanted)
}

fn question(affects_plan: bool) -> Value {
    json!([{"id": "q", "text": "Which rule is right?", "owner": "maintainer", "affects_plan": affects_plan}])
}

#[test]
fn each_record_leads_to_the_next_step_until_the_run_is_finished() {
    for step in Step::ALL {
        let action = example().until(step).next();
        match step.receiver() {
            Some(receiver) => assert_eq!(
                action,
                Action::Run {
                    step: receiver,
                    reason: Reason::InOrder
                }
            ),
            None => assert_eq!(
                action,
                Action::Finished {
                    ending: Ending::Fixed
                }
            ),
        }
    }
}

#[test]
fn a_statement_with_a_missing_condition_is_refused_by_name() {
    let run = example()
        .until(Step::Statement)
        .without(Step::Statement, "", "condition");
    assert_eq!(
        run.refused(),
        (Step::Statement, vec!["condition".to_owned()])
    );
}

#[test]
fn an_assumed_claim_cannot_support_the_statement() {
    for field in ["actor", "motion", "condition", "expected", "observed"] {
        let assumed = json!({"grade": "assumed", "text": "the queue is busy"});
        let run =
            example()
                .until(Step::Statement)
                .set(Step::Statement, &format!("/{field}"), assumed);
        assert_eq!(run.refused(), (Step::Statement, vec![field.to_owned()]));
    }
}

#[test]
fn a_claim_that_calls_itself_observed_without_a_citation_is_refused() {
    let run =
        example()
            .until(Step::Statement)
            .set(Step::Statement, "/condition/citations", json!([]));
    assert_eq!(run.refused().1, ["condition"]);
}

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
fn a_statement_with_two_readings_is_refused() {
    let run = example().until(Step::Statement).set(
        Step::Statement,
        "/motion/text",
        json!("starts or retries a task"),
    );
    assert_eq!(run.refused().1, ["motion"]);
}

#[test]
fn a_plan_without_a_passed_complexity_review_is_refused() {
    let run =
        example()
            .until(Step::Statement)
            .without(Step::Statement, "/plan/review", "checks_run");
    let (step, missing) = run.refused();
    assert_eq!(step, Step::Statement);
    assert_eq!(missing.len(), 7, "one for each check: {missing:?}");

    let run = example().until(Step::Statement).set(
        Step::Statement,
        "/plan/review/parts/0/label",
        json!("accidental"),
    );
    assert_eq!(run.refused().0, Step::Statement);
}

#[test]
fn an_expectation_without_authority_stays_proposed_and_stops_the_run() {
    let run =
        example()
            .until(Step::Hypothesis)
            .set(Step::Hypothesis, "/triage/authority", Value::Null);
    assert_eq!(
        run.refused(),
        (Step::Hypothesis, vec!["authority".to_owned()])
    );
}

#[test]
fn code_is_not_the_authority_for_its_own_behavior() {
    let mut run = example().until(Step::Hypothesis);
    let own = run.record(Step::Hypothesis)["triage"]["location"]["citations"][0].clone();
    let run = run.set(Step::Hypothesis, "/triage/authority/citation", own);
    assert_eq!(run.refused().1, ["triage.authority"]);
}

#[test]
fn nothing_acts_while_an_early_step_has_a_failure_whatever_else_the_journal_holds() {
    for step in [Step::Hypothesis, Step::Evidence, Step::Statement] {
        let (pointer, broken) = match step {
            Step::Hypothesis => ("/motive", json!({"grade": "unknown", "reason": "not said"})),
            Step::Evidence => ("/control", json!({"passed": 9, "failed": 1})),
            _ => ("/stories", json!([])),
        };
        // Every later record and approval is in the journal, and none of it helps.
        let run = example().set(step, pointer, broken);
        assert!(runs(&run.next(), step), "{step}: {:?}", run.next());
        assert!(!may_act(&run.load().unwrap(), &run.texts), "{step}");
    }
}

#[test]
fn an_early_step_cannot_be_skipped() {
    let change = example().run["change"]["id"].clone();
    for step in ["hypothesis", "evidence", "statement", "inventory", "fix"] {
        let mut run = example();
        run.run["entries"] = json!([]);
        let skip =
            json!({"entry": "not_needed", "from": step, "about": change, "reason": "in a hurry"});
        let error = run.entry(skip).load().unwrap_err();
        assert!(error.contains("may not be skipped"), "{error}");
    }
}

#[test]
fn a_question_that_affects_the_plan_waits_for_its_answer() {
    let ask = |affects| {
        example().until(Step::Statement).set(
            Step::Hypothesis,
            "/triage/open_questions",
            question(affects),
        )
    };
    assert!(runs(&ask(false).next(), Step::Inventory));
    let run = ask(true);
    assert!(
        matches!(run.next(), Action::AskPerson { questions, .. } if questions[0].owner == "maintainer")
    );
    assert!(!may_act(&run.load().unwrap(), &run.texts));

    let answer =
        |by| json!({"entry": "answer", "question": "q", "text": "The documentation.", "by": by});
    let agent = json!({"kind": "agent", "name": "writer"});
    assert!(ask(true).entry(answer(agent)).load().is_err());
    // The answer may change the plan, so the statement is handed over again.
    let answered = ask(true).entry(answer(person()));
    let because = Return::Answered {
        question: "q".to_owned(),
        text: "The documentation.".to_owned(),
    };
    let (step, reason) = (Step::Statement, Reason::Returned { because });
    assert_eq!(answered.next(), Action::Run { step, reason });
    let confirmed = example().record(Step::Statement).clone();
    let confirmed = answered.entry(json!({"entry": "handoff", "record": confirmed}));
    assert!(runs(&confirmed.next(), Step::Inventory));
}

#[test]
fn an_old_answer_does_not_settle_a_new_question_with_the_same_id() {
    let answer = json!({"entry": "answer", "question": "q", "text": "Yes.", "by": person()});
    let run = example()
        .until(Step::Hypothesis)
        .set(Step::Hypothesis, "/triage/open_questions", question(true))
        .entry(answer);
    let mut other = example().record(Step::Hypothesis).clone();
    other["triage"]["open_questions"] = question(true);
    other["triage"]["open_questions"][0]["text"] = json!("May the fix delete rows?");
    let mut run = run.entry(json!({"entry": "handoff", "record": other}));
    for step in [Step::Evidence, Step::Statement] {
        let record = example().record(step).clone();
        run = run.entry(json!({"entry": "handoff", "record": record}));
    }
    assert!(
        matches!(run.next(), Action::AskPerson { questions, .. } if questions[0].text == "May the fix delete rows?")
    );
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

#[test]
fn each_outcome_without_a_problem_ends_the_run_without_acting() {
    let mut cite = example();
    let citation = cite.record(Step::Statement)["location"]["citations"][0].clone();
    for (outcome, extra, ending) in [
        (
            "already_exists",
            json!({"found_at": citation}),
            Ending::AlreadyExists,
        ),
        (
            "expectation_wrong",
            json!({
                "corrected": {"grade": "observed", "text": "true means requested", "citations": [citation]},
                "corrected_by": {"kind": "person", "name": "Sample Reviewer", "reference": "note"}
            }),
            Ending::ExpectationWrong,
        ),
    ] {
        let mut run = example().until(Step::Evidence);
        let mut record = json!({"step": "evidence", "outcome": outcome});
        let fields = extra.as_object().unwrap().clone();
        record.as_object_mut().unwrap().extend(fields);
        *run.record(Step::Evidence) = record;
        let reason = Reason::NothingToFix { outcome: ending };
        let step = Step::FollowUp;
        assert_eq!(run.next(), Action::Run { step, reason });
        let last = example().record(Step::FollowUp).clone();
        let run = run.entry(json!({"entry": "handoff", "record": last}));
        assert_eq!(run.next(), Action::Finished { ending });
    }
}

#[test]
fn a_problem_that_did_not_appear_goes_back_with_the_list_of_what_was_tried() {
    let mut run = example().until(Step::Evidence);
    *run.record(Step::Evidence) =
        json!({"step": "evidence", "outcome": "not_reproduced", "tried": ["one worker"]});
    let tried = vec!["one worker".to_owned()];
    assert_eq!(
        run.next(),
        Action::Run {
            step: Step::Hypothesis,
            reason: Reason::NotReproduced { tried }
        }
    );
    let same = run.record(Step::Hypothesis).clone();
    let run = run.entry(json!({"entry": "handoff", "record": same}));
    assert!(matches!(
        run.next(),
        Action::Stopped {
            step: Step::Hypothesis,
            cause: StopCause::NoProgress,
            ..
        }
    ));
}

#[test]
fn a_challenge_returns_the_record_and_puts_later_ones_out_of_date() {
    let run = example().until(Step::SystemCheck);
    let about = run.sha256(Step::Statement);
    let mut source = example();
    let citation = source.record(Step::Statement)["location"]["citations"][0].clone();
    let challenge = |citations: Value| json!({"entry": "challenge", "from": "plan_comparison", "about": about, "reason": "The reply is written elsewhere.", "citations": citations});
    let uncited = example().until(Step::SystemCheck);
    assert!(uncited.entry(challenge(json!([]))).load().is_err());

    let run = run.entry(challenge(json!([citation])));
    assert!(matches!(
        run.next(),
        Action::Run {
            step: Step::Statement,
            reason: Reason::Returned {
                because: Return::Challenge { .. }
            }
        }
    ));
    assert!(!may_act(&run.load().unwrap(), &run.texts));
    let mut better = example().record(Step::Statement).clone();
    better["disproved_by"] = json!("tests/Feature/OtherTest.php");
    let run = run.entry(json!({"entry": "handoff", "record": better}));
    let because = Return::OutOfDate {
        changed: Step::Statement,
    };
    let reason = Reason::Returned { because };
    let step = Step::Inventory;
    assert_eq!(run.next(), Action::Run { step, reason });
}

#[test]
fn missing_context_goes_to_the_step_that_owns_the_record() {
    let run = example().until(Step::Inventory);
    let about = run.sha256(Step::Inventory);
    let ask = json!({"entry": "need_context", "from": "fix", "about": about, "missing": ["QueueTask::request()"]});
    let same = example().record(Step::Inventory).clone();
    let run = run.entry(ask);
    assert!(runs(&run.next(), Step::Inventory));
    let run = run.entry(json!({"entry": "handoff", "record": same}));
    assert!(matches!(
        run.next(),
        Action::Stopped {
            cause: StopCause::NoProgress,
            ..
        }
    ));
}

#[test]
fn a_blocked_run_asks_a_person_and_holds_up_no_other_run() {
    let run = example().until(Step::Inventory);
    let about = run.sha256(Step::Inventory);
    let blocked = run.entry(json!({"entry": "blocked", "from": "fix", "about": about,
        "question": {"id": "access", "text": "May the fix change the queue?", "owner": "maintainer", "affects_plan": true}}));
    let free = example().until(Step::Fix);
    let (a, b) = (blocked.load().unwrap(), free.load().unwrap());
    let actions = next_of_each([(&a, &blocked.texts), (&b, &free.texts)]);
    assert!(matches!(
        &actions[0],
        Action::AskPerson {
            step: Step::Fix,
            ..
        }
    ));
    assert!(runs(&actions[1], Step::SystemCheck));
}

#[test]
fn a_used_up_budget_stops_the_step_and_a_later_record_does_not_hide_it() {
    let stop = json!({"entry": "stopped", "from": "evidence", "cause": "out_of_budget", "known": "two cases tried"});
    let run = example().entry(stop);
    assert!(
        matches!(run.next(), Action::Stopped { step: Step::Evidence, cause: StopCause::OutOfBudget, known } if known == "two cases tried")
    );
    assert!(!may_act(&run.load().unwrap(), &run.texts));
}

#[test]
fn only_a_person_closes_a_run_and_then_nothing_acts() {
    let close = |by| json!({"entry": "close", "reason": "Not worth it.", "by": by});
    let program = json!({"kind": "program", "name": "timer"});
    assert!(
        example()
            .until(Step::Fix)
            .entry(close(program))
            .load()
            .is_err()
    );
    let run = example().until(Step::Fix).entry(close(person()));
    let outcome = Ending::ClosedByPerson;
    let reason = Reason::NothingToFix { outcome };
    let step = Step::FollowUp;
    assert_eq!(run.next(), Action::Run { step, reason });
    assert!(!may_act(&run.load().unwrap(), &run.texts));
}

#[test]
fn the_same_run_gives_the_same_answer_after_a_round_trip() {
    let example = example();
    let run = example.load().unwrap();
    let again = serde_json::from_value(serde_json::to_value(&run).unwrap()).unwrap();
    assert_eq!(run, again);
    assert_eq!(next(&run, &example.texts), next(&again, &example.texts));
}
