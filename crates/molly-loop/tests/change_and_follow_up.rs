//! Change records, the triage of one problem, and what follows after the result is out.

mod support;

use molly_loop::change::{Arrival, ChangeError, ChangeRecord, Changes, Parent, Provenance, Source};
use molly_loop::claim::Context;
use molly_loop::facilitator::{Action, Reason};
use molly_loop::gaps::Gaps;
use molly_loop::step::Step;
use molly_loop::steps::{Flag, FollowUp, Limits, Monitor, OpenedRun};
use molly_loop::triage::{Standing, Triage};
use serde_json::{Value, json};
use support::{Example, example, fields};

fn provenance(at: &str) -> Provenance {
    serde_json::from_value(json!({"recorded_by": "example", "recorded_at": at})).unwrap()
}

fn arrival(signal: &str) -> Arrival {
    let value = json!({
        "source": "other", "source_id": "note-1", "occurred_at": "2026-01-05T09:58:00Z",
        "signal": signal, "provenance": provenance("2026-01-05T10:00:00Z")
    });
    serde_json::from_value(value).unwrap()
}

fn record(signal: &str) -> ChangeRecord {
    ChangeRecord::new(arrival(signal)).unwrap()
}

#[test]
fn the_id_follows_from_the_source_the_source_id_and_the_signal_only() {
    let first = record("The queue is stuck.");
    let mut later = arrival("The queue is stuck.");
    later.occurred_at = "2026-02-01T00:00:00Z".to_owned();
    later.provenance = provenance("2026-02-01T00:00:01Z");
    later.provenance.command_id = Some("c-2".to_owned());
    assert_eq!(ChangeRecord::new(later).unwrap().id(), first.id());

    let mut source = arrival("The queue is stuck.");
    source.source = Source::Prompt;
    let mut source_id = arrival("The queue is stuck.");
    source_id.source_id = "note-2".to_owned();
    for other in [
        arrival("The queue is stuck!"),
        arrival("The queue is stuck. "),
        arrival("The queue  is stuck."),
        arrival("The queue is stuck.\n"),
        source,
        source_id,
    ] {
        let other = ChangeRecord::new(other).unwrap();
        assert_ne!(other.id(), first.id(), "{other:?}");
    }
}

#[test]
fn a_repeated_change_keeps_the_first_record() {
    let mut changes = Changes::default();
    let first = record("The queue is stuck.");
    let mut repeat = arrival("The queue is stuck.");
    repeat.provenance.recorded_by = "somebody else".to_owned();
    assert!(changes.add(first.clone()));
    assert!(!changes.add(ChangeRecord::new(repeat).unwrap()));
    assert_eq!(changes.get(first.id()), Some(&first));
    assert_eq!(changes.iter().count(), 1);
}

#[test]
fn an_edited_stored_record_is_refused() {
    let stored = serde_json::to_value(record("The queue is stuck.")).unwrap();
    let kept: ChangeRecord = serde_json::from_value(stored.clone()).unwrap();
    assert_eq!(kept, record("The queue is stuck."));
    for (field, value, why) in [
        ("signal", "The queue is stuck. ", "signal_sha256"),
        ("signal_sha256", "00", "signal_sha256"),
        ("id", "00", "id does not match"),
        ("source_id", "note-2", "id does not match"),
        ("schema_version", "loop-change.v2", "schema_version"),
    ] {
        let mut edited = stored.clone();
        edited[field] = json!(value);
        let error = serde_json::from_value::<ChangeRecord>(edited).unwrap_err();
        assert!(error.to_string().contains(why), "{field}: {error}");
    }
}

#[test]
fn an_empty_field_is_refused_by_name() {
    for (field, pointer) in [
        ("source_id", "/source_id"),
        ("occurred_at", "/occurred_at"),
        ("signal", "/signal"),
        ("provenance.recorded_by", "/provenance/recorded_by"),
        ("provenance.recorded_at", "/provenance/recorded_at"),
    ] {
        let mut value = serde_json::to_value(arrival("The queue is stuck.")).unwrap();
        *value.pointer_mut(pointer).unwrap() = json!(" \n");
        let result = ChangeRecord::new(serde_json::from_value(value).unwrap());
        assert_eq!(result, Err(ChangeError::Empty(field)));
    }
}

#[test]
fn a_follow_up_and_nothing_else_names_its_parent() {
    let parent = Parent {
        change: record("The queue is stuck.").id().to_owned(),
        depth: 1,
    };
    for (source, parent, allowed) in [
        (Source::FollowUp, Some(parent.clone()), true),
        (Source::FollowUp, None, false),
        (Source::Review, Some(parent), false),
        (Source::Review, None, true),
    ] {
        let mut arrival = arrival("Clean up the queue.");
        arrival.source = source;
        arrival.parent = parent;
        let result = ChangeRecord::new(arrival);
        assert_eq!(result.is_ok(), allowed, "{source:?}");
        assert!(allowed || result == Err(ChangeError::Parent));
    }
}

fn triage_gaps(pointer: &str, value: Value) -> Vec<String> {
    let mut run = example();
    *run.record(Step::Hypothesis)["triage"]
        .pointer_mut(pointer)
        .unwrap() = value;
    let triage = run.record(Step::Hypothesis)["triage"].clone();
    let triage: Triage = serde_json::from_value(triage).unwrap();
    let run_record = example().load().unwrap();
    let mut gaps = Gaps::new(Context {
        change: run_record.change(),
        current: &run.texts.base,
    });
    triage.check("triage", &mut gaps);
    fields(&gaps.into_list())
}

#[test]
fn a_triage_may_say_unknown_but_not_claim_without_a_citation() {
    let unknown = json!({"grade": "unknown", "reason": "nobody saw it"});
    let uncited = json!({"grade": "observed", "text": "it hangs", "citations": []});
    for field in ["actor", "observed", "location", "impact/frequency"] {
        let name = format!("triage.{}", field.replace('/', "."));
        let pointer = format!("/{field}");
        assert!(triage_gaps(&pointer, unknown.clone()).is_empty(), "{field}");
        assert_eq!(triage_gaps(&pointer, uncited.clone()), [name]);
    }
}

#[test]
fn a_triage_question_needs_an_owner_and_a_triage_names_its_own_change() {
    let missing = triage_gaps("/open_questions/0/owner", json!(""));
    assert_eq!(missing, ["triage.open_questions[0].owner"]);
    let other = record("Something else.").id().to_owned();
    assert!(triage_gaps("/change", json!(other)).contains(&"triage.change".to_owned()));
}

#[test]
fn an_expectation_is_authorized_only_when_somebody_stands_behind_it() {
    let mut triage = Triage::default();
    assert_eq!(triage.standing(), Standing::Proposed);
    let ticket = json!({"kind": "ticket", "reference": "note-1"});
    triage.authority = Some(serde_json::from_value(ticket).unwrap());
    assert_eq!(triage.standing(), Standing::Authorized);
}

const WEB: &str = "/crawls/0/visits/0";

fn monitor() -> Example {
    example().until(Step::Monitor)
}

fn flags(run: &mut Example) -> Value {
    let record = run.record(Step::Monitor);
    record.as_object_mut().unwrap().remove("step");
    let monitor: Monitor = serde_json::from_value(record.take()).unwrap();
    json!(monitor.flags())
}

fn proceeds(run: &Example, wanted: Step) -> bool {
    matches!(run.next(), Action::Run { step, reason: Reason::InOrder } if step == wanted)
}

#[test]
fn a_changed_web_page_needs_a_parity_answer_and_tracking() {
    let run = monitor()
        .set(Step::Monitor, &format!("{WEB}/parity"), Value::Null)
        .set(Step::Monitor, &format!("{WEB}/tracking"), json!([]));
    let visit = "crawls[0].visits[task page]";
    let wanted = vec![format!("{visit}.parity"), format!("{visit}.tracking")];
    assert_eq!(run.refused(), (Step::Monitor, wanted));

    // The same page on a phone changed too. Parity is a question about the web page only.
    let ios = "/crawls/0/visits/1/previous_sha256";
    let run = monitor().set(Step::Monitor, ios, json!("0".repeat(64)));
    assert_eq!(run.refused().1, [format!("{visit}.tracking")]);
}

#[test]
fn an_unchanged_page_and_a_first_visit_need_no_answer_and_raise_no_flag() {
    let same = monitor().record(Step::Monitor)["crawls"][0]["visits"][0]["sha256"].clone();
    for previous in [same, Value::Null] {
        let mut run = monitor()
            .set(Step::Monitor, &format!("{WEB}/previous_sha256"), previous)
            .set(Step::Monitor, &format!("{WEB}/parity"), Value::Null)
            .set(Step::Monitor, &format!("{WEB}/tracking"), json!([]));
        assert!(proceeds(&run, Step::Compare));
        assert_eq!(flags(&mut run), json!([]));
    }
}

#[test]
fn a_changed_page_is_flagged_with_what_is_missing_and_what_nobody_knows() {
    let target = json!({"page": "task page", "account": "member", "platform": "web"});
    for (parity, tracked, known) in [
        ("needs_update", "missing", true),
        ("unknown", "unknown", false),
    ] {
        let tracking = json!([
            {"event": "start", "tracked": tracked},
            {"event": "open", "tracked": "complete"}
        ]);
        let mut run = monitor()
            .set(Step::Monitor, &format!("{WEB}/parity"), json!(parity))
            .set(Step::Monitor, &format!("{WEB}/tracking"), tracking);
        let wanted = json!([
            {"kind": "changed", "target": target},
            {"kind": "parity", "target": target, "known": known},
            {"kind": "tracking", "target": target, "event": "start", "known": known}
        ]);
        assert_eq!(flags(&mut run), wanted);
    }
}

#[test]
fn a_page_that_the_newest_crawl_did_not_reach_is_flagged() {
    let mut run = monitor();
    let crawls = run.record(Step::Monitor)["crawls"].as_array_mut().unwrap();
    crawls.push(json!({"at": "2026-01-05T13:00:00Z", "visits": []}));
    let found: Vec<Flag> = serde_json::from_value(flags(&mut run)).unwrap();
    assert_eq!(found.len(), 2);
    let missed = |flag: &Flag| matches!(flag, Flag::NotVisited { .. });
    assert!(found.iter().all(missed), "{found:?}");
}

#[test]
fn an_accidental_part_of_the_result_goes_back_to_the_statement() {
    let label = "/review/parts/0/label";
    let run = example()
        .until(Step::Compare)
        .set(Step::Compare, label, json!("accidental"));
    let parts = vec!["Pass through the flag from QueueTask::request()".to_owned()];
    let (step, reason) = (Step::Statement, Reason::AccidentalParts { parts });
    assert_eq!(run.next(), Action::Run { step, reason });
}

#[test]
fn more_than_the_plan_allows_needs_an_accepted_difference() {
    let result = |lines: u32, names: Value, differences: Value| {
        example()
            .until(Step::Compare)
            .set(Step::Compare, "/lines_added", json!(lines))
            .set(Step::Compare, "/new_names", names)
            .set(Step::Compare, "/differences", differences)
    };
    let run = result(3, json!(["QueueReply"]), json!([]));
    let wanted = vec!["lines_added".to_owned(), "new_names[QueueReply]".to_owned()];
    assert_eq!(run.refused(), (Step::Compare, wanted));

    let differences = |why: Value| {
        json!([
            {"part": "lines_added", "planned": "2", "result": "3", "accepted_because": why},
            {"part": "QueueReply", "planned": "none", "result": "one class", "accepted_because": why}
        ])
    };
    let run = result(3, json!(["QueueReply"]), differences(json!(" ")));
    assert_eq!(run.refused().1, ["differences[0]", "differences[1]"]);
    let run = result(
        3,
        json!(["QueueReply"]),
        differences(json!("It is clearer.")),
    );
    assert!(proceeds(&run, Step::FollowUp));
}

fn work(items: &[(&str, &str)]) -> FollowUp {
    let item = |(kind, subject): &(&str, &str)| json!({"kind": kind, "subject": subject, "text": format!("Look at the {subject}.")});
    let items: Vec<Value> = items.iter().map(item).collect();
    serde_json::from_value(json!({"work": items})).unwrap()
}

fn open(
    follow_up: &FollowUp,
    parent: &ChangeRecord,
    others: &[ChangeRecord],
    limits: Limits,
) -> Vec<OpenedRun> {
    let provenance = provenance("2026-01-06T10:00:00Z");
    follow_up
        .open_runs(parent, others, limits, &provenance)
        .unwrap()
}

fn opened(run: &OpenedRun) -> ChangeRecord {
    match run {
        OpenedRun::Opened { change } => (**change).clone(),
        other => panic!("not opened: {other:?}"),
    }
}

#[test]
fn each_opened_run_names_its_parent_and_is_one_deeper_until_the_limit() {
    let follow_up = work(&[("cleanup", "queue")]);
    let limits = Limits { depth: 2, count: 9 };
    let mut parent = record("The queue is stuck.");
    for depth in 1..=2 {
        let run = opened(&open(&follow_up, &parent, &[], limits)[0]);
        let link = run.arrival().parent.clone().unwrap();
        assert_eq!((link.change.as_str(), link.depth), (parent.id(), depth));
        assert_eq!(run.arrival().source, Source::FollowUp);
        parent = run;
    }
    let held = open(&follow_up, &parent, &[], limits);
    assert!(
        matches!(&held[..], [OpenedRun::HeldForPerson { subject, .. }] if subject == "queue"),
        "{held:?}"
    );
}

#[test]
fn work_that_is_already_open_is_not_opened_again() {
    let parent = record("The queue is stuck.");
    let limits = Limits::default();
    let first = opened(&open(&work(&[("cleanup", "queue")]), &parent, &[], limits)[0]);
    let again = OpenedRun::AlreadyOpen {
        change: first.id().to_owned(),
    };

    // Another text about the same subject is still the same work.
    let mut reworded = work(&[("cleanup", " queue ")]);
    reworded.work[0].text = "Tidy the queue.".to_owned();
    assert_eq!(
        open(&reworded, &parent, std::slice::from_ref(&first), limits),
        std::slice::from_ref(&again)
    );

    let twice = work(&[
        ("cleanup", "queue"),
        ("cleanup", "queue"),
        ("parity", "queue"),
    ]);
    let runs = open(&twice, &parent, &[], limits);
    assert_eq!(opened(&runs[0]), first);
    assert_eq!(runs[1], again);
    assert_ne!(opened(&runs[2]).id(), first.id());
}

#[test]
fn work_over_the_count_waits_for_a_person_and_is_not_lost() {
    let parent = record("The queue is stuck.");
    let follow_up = work(&[
        ("cleanup", "a"),
        ("cleanup", "b"),
        ("cleanup", "a"),
        ("cleanup", "c"),
    ]);
    let runs = open(&follow_up, &parent, &[], Limits { depth: 3, count: 1 });
    assert!(
        matches!(
            &runs[..],
            [
                OpenedRun::Opened { .. },
                OpenedRun::HeldForPerson { subject: b, .. },
                OpenedRun::AlreadyOpen { .. },
                OpenedRun::HeldForPerson { subject: c, .. },
            ] if b == "b" && c == "c"
        ),
        "{runs:?}"
    );
}

#[test]
fn the_same_work_gives_the_same_ids_whenever_it_is_opened() {
    let parent = record("The queue is stuck.");
    let follow_up = work(&[("cleanup", "queue"), ("tracking", "task page")]);
    let ids = |at: &str| -> Vec<String> {
        let limits = Limits::default();
        let runs = follow_up.open_runs(&parent, &[], limits, &provenance(at));
        let runs = runs.unwrap();
        runs.iter().map(|run| opened(run).id().to_owned()).collect()
    };
    assert_eq!(ids("2026-01-06T10:00:00Z"), ids("2026-01-07T10:00:00Z"));
    let empty = work(&[("cleanup", " ")]);
    let now = provenance("2026-01-06T10:00:00Z");
    let refused = empty.open_runs(&parent, &[], Limits::default(), &now);
    assert_eq!(refused, Err(ChangeError::Empty("subject")));
}
