//! The two release signals: what a watch refuses, what the counts say, and what is logged.

use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::claim::Context;
use molly_loop::gaps::Gaps;
use molly_loop::watch::{LogEvent, Reading, Signals, Watch};

const START: &str = "2030-01-01T09:00:00Z";
const EARLY: &str = "2030-01-02T09:00:00Z";
const LATE: &str = "2030-01-03T09:00:00Z";
const END: &str = "2030-01-08T09:00:00Z";

fn watch() -> Watch {
    Watch {
        signals: Signals {
            original: "a second order is reported as queued, and no job was added".to_owned(),
            fix_worked: "a second order is reported as already queued".to_owned(),
            where_logged: "the shop's order log".to_owned(),
        },
        run: "run-1".to_owned(),
        expectation: "order-reply".to_owned(),
        release: "1.4.0".to_owned(),
        starts_at: START.to_owned(),
        ends_at: END.to_owned(),
        ..Watch::default()
    }
}

/// A watch with these counts, first seen at these times.
fn seen(original: Option<&str>, fix_worked: Option<&str>) -> Watch {
    Watch {
        original_seen: original.map_or(0, |_| 2),
        fix_worked_seen: fix_worked.map_or(0, |_| 3),
        first_original_at: original.map(str::to_owned),
        first_fix_worked_at: fix_worked.map(str::to_owned),
        ..watch()
    }
}

/// The fields that the watch lacks, in the order in which it lists them.
fn refused(watch: &Watch) -> Vec<String> {
    let change = ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "prompt-1".to_owned(),
        occurred_at: START.to_owned(),
        signal: "A second order says that it was queued.".to_owned(),
        provenance: Provenance {
            recorded_by: "test".to_owned(),
            recorded_at: START.to_owned(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .expect("a valid change");
    let mut gaps = Gaps::new(Context {
        change: &change,
        current: &[],
    });
    watch.check("watch", &mut gaps);
    gaps.into_list().into_iter().map(|gap| gap.field).collect()
}

#[test]
fn an_empty_record_loads_and_lists_every_missing_field_once() {
    let empty: Watch = serde_json::from_str("{}").expect("an incomplete record loads");
    let fields = [
        "watch.signals.original",
        "watch.signals.fix_worked",
        "watch.signals.where_logged",
        "watch.run",
        "watch.expectation",
        "watch.release",
        "watch.starts_at",
        "watch.ends_at",
    ];
    assert_eq!(refused(&empty), fields);
}

#[test]
fn the_two_signals_must_differ_beyond_whitespace() {
    let mut same = watch();
    same.signals.fix_worked = format!(" {} ", same.signals.original);
    assert_eq!(refused(&same), ["watch.signals.fix_worked"]);
}

#[test]
fn a_count_and_a_first_time_need_each_other() {
    let complete = seen(Some(EARLY), Some(LATE));
    assert!(refused(&complete).is_empty());

    let mut no_times = complete.clone();
    no_times.first_original_at = None;
    no_times.first_fix_worked_at = None;
    let mut no_counts = complete;
    no_counts.original_seen = 0;
    no_counts.fix_worked_seen = 0;
    let both = ["watch.first_original_at", "watch.first_fix_worked_at"];
    assert_eq!(refused(&no_times), both);
    assert_eq!(refused(&no_counts), both);
}

#[test]
fn a_first_time_lies_inside_the_period_and_may_be_its_edge() {
    assert!(refused(&seen(Some(START), Some(END))).is_empty());
    let outside = seen(Some("2030-01-01T08:59:59Z"), Some("2030-01-08T09:00:01Z"));
    let both = ["watch.first_original_at", "watch.first_fix_worked_at"];
    assert_eq!(refused(&outside), both);
}

#[test]
fn the_period_ends_after_it_starts() {
    let mut watch = watch();
    watch.ends_at = START.to_owned();
    assert_eq!(refused(&watch), ["watch.ends_at"]);
}

#[test]
fn only_utc_times_with_whole_seconds_are_accepted() {
    let malformed = [
        "2030-01-02T09:00:00+00:00",
        "2030-01-02T09:00:00.5Z",
        "2030-01-02 09:00:00Z",
        "2030-01-02",
        "2030-13-02T09:00:00Z",
        "2030-01-00T09:00:00Z",
        "2030-01-02T24:00:00Z",
        "2030-01-02T09:60:00Z",
        "2030-01-02T09:00:61Z",
        "2030-01-\u{e9}T09:00:00Z",
    ];
    for time in malformed {
        let watch = seen(None, Some(time));
        assert_eq!(refused(&watch), ["watch.first_fix_worked_at"], "{time}");
    }
}

#[test]
fn the_counts_decide_the_reading_and_silence_proves_nothing() {
    let rows = [
        (None, Some(EARLY), Reading::Works, false),
        (None, None, Reading::NotSeenYet, false),
        (Some(EARLY), None, Reading::DoesNotWork, true),
        (Some(EARLY), Some(LATE), Reading::WorksSometimes, true),
    ];
    for (original, fix_worked, reading, new_run) in rows {
        let watch = seen(original, fix_worked);
        assert_eq!(watch.reading(), reading);
        assert_eq!(reading.starts_new_run(), new_run, "{reading:?}");
    }
}

#[test]
fn the_end_of_the_period_is_logged_even_if_neither_signal_was_seen() {
    let lines = serde_json::to_value(watch().log_lines()).expect("plain JSON");
    let expected = serde_json::json!([{
        "at": END,
        "run": "run-1",
        "expectation": "order-reply",
        "release": "1.4.0",
        "event": {
            "kind": "period_ended",
            "reading": "not_seen_yet",
            "original_seen": 0,
            "fix_worked_seen": 0,
        },
    }]);
    assert_eq!(lines, expected);
}

#[test]
fn log_lines_are_in_order_of_time_and_the_end_comes_last() {
    let events = |watch: &Watch| -> Vec<(String, LogEvent)> {
        let lines = watch.log_lines().into_iter();
        lines.map(|line| (line.at, line.event)).collect()
    };
    let ended = LogEvent::PeriodEnded {
        reading: Reading::WorksSometimes,
        original_seen: 2,
        fix_worked_seen: 3,
    };
    let expected = [
        (EARLY.to_owned(), LogEvent::FixWorkedFirstSeen),
        (END.to_owned(), LogEvent::OriginalFirstSeen),
        (END.to_owned(), ended),
    ];
    assert_eq!(events(&seen(Some(END), Some(EARLY))), expected);
}
