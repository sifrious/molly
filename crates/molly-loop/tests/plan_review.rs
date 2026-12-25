//! A plan passes its review only when every check ran and every part may stay.

use molly_loop::actor::{Actor, ActorKind};
use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::claim::Context;
use molly_loop::gaps::Gaps;
use molly_loop::plan_review::{Check, Label, Measurement, Part, PlanReview, SkippedCheck};
use serde_json::json;

/// What the review lacks, as `field: why`.
fn missing(review: &PlanReview) -> Vec<String> {
    let change = ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "1".into(),
        occurred_at: "2030-01-01T00:00:00Z".into(),
        signal: "The shop queue reports a second job.".into(),
        provenance: Provenance {
            recorded_by: "test".into(),
            recorded_at: "2030-01-01T00:00:00Z".into(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .unwrap();
    let mut gaps = Gaps::new(Context {
        change: &change,
        current: &[],
    });
    review.check("review", &mut gaps);
    let list = gaps.into_list().into_iter();
    list.map(|gap| format!("{}: {}", gap.field, gap.why))
        .collect()
}

fn part(name: &str, label: Label) -> Part {
    Part {
        name: name.into(),
        label: Some(label),
        reason: "The web page still calls it.".into(),
        ..Part::default()
    }
}

fn with_parts(parts: Vec<Part>) -> PlanReview {
    PlanReview {
        checks_run: Check::ALL.to_vec(),
        parts,
        ..PlanReview::default()
    }
}

fn actor(kind: ActorKind, name: &str) -> Option<Actor> {
    let name = name.into();
    Some(Actor { kind, name })
}

#[test]
fn a_complete_review_lacks_nothing() {
    let mut essential = part("Return the queue flag", Label::Essential);
    essential.needed_by = Some("A clerk starts an order again".into());
    let mut pragmatic = part("Keep the old entry point", Label::Pragmatic);
    pragmatic.agreed_by = actor(ActorKind::Person, "Reviewer One");
    let mut review = with_parts(vec![essential, pragmatic]);
    review.baseline.push(Measurement {
        probe: "code_lines".into(),
        path: "src/queue.rs".into(),
        value: 0,
        limitation: "Counts lines, not branches.".into(),
    });
    assert_eq!(missing(&review), Vec::<String>::new());
}

#[test]
fn an_empty_record_loads_and_lists_all_seven_checks_by_letter() {
    let review: PlanReview = serde_json::from_value(json!({})).unwrap();
    let expected = ["A", "B", "C", "D", "E", "F", "G"];
    let expected = expected.map(|letter| format!("review.checks_run[{letter}]: not run"));
    assert_eq!(missing(&review), expected);
}

#[test]
fn a_skipped_check_is_missing_with_its_reason() {
    let mut review = with_parts(vec![]);
    review
        .checks_run
        .retain(|c| !matches!(c, Check::B | Check::G));
    for (check, reason) in [(Check::G, "no index to read"), (Check::B, " ")] {
        let reason = reason.into();
        review.skipped.push(SkippedCheck { check, reason });
    }
    let expected = [
        "review.checks_run[B]: skipped without a reason",
        "review.checks_run[G]: skipped: no index to read",
    ];
    assert_eq!(missing(&review), expected);
}

#[test]
fn a_check_cannot_be_both_run_and_skipped() {
    let mut review = with_parts(vec![]);
    review.skipped.push(SkippedCheck {
        check: Check::D,
        reason: "no time".into(),
    });
    let expected = ["review.checks_run[D]: listed as run and as skipped"];
    assert_eq!(missing(&review), expected);
}

#[test]
fn an_unfinished_part_loads_and_lists_its_fields() {
    let part: Part = serde_json::from_value(json!({})).unwrap();
    let expected = [
        "review.parts[0].name: empty",
        "review.parts[0].reason: empty",
        "review.parts[0].label: not labeled",
    ];
    assert_eq!(missing(&with_parts(vec![part])), expected);
}

#[test]
fn an_essential_part_names_the_story_that_needs_it() {
    let mut blank = part("Return the queue flag", Label::Essential);
    blank.needed_by = Some(" ".into());
    let absent = part("Read the queue flag", Label::Essential);
    let why = "no story is named that fails without it";
    let expected = [0, 1].map(|i| format!("review.parts[{i}].needed_by: {why}"));
    assert_eq!(missing(&with_parts(vec![blank, absent])), expected);
}

#[test]
fn a_pragmatic_part_needs_the_agreement_of_a_named_person() {
    let agreements = [
        None,
        actor(ActorKind::Agent, "helper"),
        actor(ActorKind::Person, ""),
    ];
    for agreed_by in agreements {
        let mut kept = part("Keep the old entry point", Label::Pragmatic);
        kept.agreed_by = agreed_by;
        let expected = ["review.parts[0].agreed_by: a person has not agreed to keep it"];
        assert_eq!(missing(&with_parts(vec![kept])), expected);
    }
}

#[test]
fn an_accidental_part_is_refused_by_name_even_with_a_story_and_an_agreement() {
    let mut column = part("A stored queued column", Label::Accidental);
    column.check = Some(Check::A);
    column.needed_by = Some("A clerk starts an order again".into());
    column.agreed_by = actor(ActorKind::Person, "Reviewer One");
    let mut flag = part("Return the queue flag", Label::Essential);
    flag.needed_by = column.needed_by.clone();
    let review = with_parts(vec![flag, column.clone()]);
    let why = "A stored queued column is accidental, remove it from the plan";
    assert_eq!(missing(&review), [format!("review.parts[1].label: {why}")]);
    assert_eq!(review.accidental(), [&column]);
}

#[test]
fn a_measurement_needs_its_value_and_its_limitation() {
    let without_value = json!({"probe": "code_lines", "path": "src/queue.rs", "limitation": "x"});
    assert!(serde_json::from_value::<Measurement>(without_value).is_err());
    let mut review = with_parts(vec![]);
    review.baseline.push(Measurement {
        probe: "code_lines".into(),
        path: "src/queue.rs".into(),
        value: 12,
        limitation: String::new(),
    });
    let expected = ["review.baseline[0].limitation: empty"];
    assert_eq!(missing(&review), expected);
}

#[test]
fn json_uses_the_letters_and_the_reviewer_labels() {
    let letters = json!(["A", "B", "C", "D", "E", "F", "G"]);
    assert_eq!(serde_json::to_value(Check::ALL).unwrap(), letters);
    let labels = [Label::Essential, Label::Pragmatic, Label::Accidental];
    let words = json!(["essential", "pragmatic", "accidental"]);
    assert_eq!(serde_json::to_value(labels).unwrap(), words);
}
