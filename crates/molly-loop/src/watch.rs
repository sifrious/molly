//! The watch on a release: whether the problem came back, and whether the fix was seen to work.
//!
//! The problem going quiet does not prove that the fix works. A watch therefore counts two
//! signals: the original one, and the right result in the same situation.

use crate::gaps::Gaps;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The two signals to watch, and where they show.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Signals {
    /// What shows that the problem is still there.
    pub original: String,
    /// The right result, in the same situation as the original.
    pub fix_worked: String,
    /// The log or report that shows both signals.
    pub where_logged: String,
}

impl Signals {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.original"), &self.original);
        gaps.text(format!("{field}.fix_worked"), &self.fix_worked);
        gaps.text(format!("{field}.where_logged"), &self.where_logged);
        let fix_worked = self.fix_worked.trim();
        let differ = fix_worked.is_empty() || fix_worked != self.original.trim();
        let why = "the same text as the original signal";
        gaps.need(differ, format!("{field}.fix_worked"), why);
    }
}

/// What the two counts say about the fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// Only the fix-worked signal was seen.
    Works,
    /// Neither was seen. The situation has not come up, so this proves nothing.
    NotSeenYet,
    /// Only the original signal was seen.
    DoesNotWork,
    /// Both were seen.
    WorksSometimes,
}

impl Reading {
    /// Whether the original signal came back, so that a new run has to start.
    #[must_use]
    pub fn starts_new_run(self) -> bool {
        matches!(self, Self::DoesNotWork | Self::WorksSometimes)
    }
}

/// What a line in the log reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LogEvent {
    OriginalFirstSeen,
    FixWorkedFirstSeen,
    PeriodEnded {
        reading: Reading,
        original_seen: u64,
        fix_worked_seen: u64,
    },
}

/// One line for the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogLine {
    pub at: String,
    pub run: String,
    pub expectation: String,
    pub release: String,
    pub event: LogEvent,
}

/// The two signals of one expectation, counted over a period after a release.
///
/// Every time is in UTC and whole seconds, such as `2030-01-31T09:00:00Z`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Watch {
    pub signals: Signals,
    pub run: String,
    pub expectation: String,
    pub release: String,
    pub starts_at: String,
    pub ends_at: String,
    /// How often the original signal was seen.
    pub original_seen: u64,
    /// How often the fix-worked signal was seen.
    pub fix_worked_seen: u64,
    pub first_original_at: Option<String>,
    pub first_fix_worked_at: Option<String>,
}

impl Watch {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        self.signals.check(&format!("{field}.signals"), gaps);
        gaps.text(format!("{field}.run"), &self.run);
        gaps.text(format!("{field}.expectation"), &self.expectation);
        gaps.text(format!("{field}.release"), &self.release);
        time(&format!("{field}.starts_at"), &self.starts_at, gaps);
        time(&format!("{field}.ends_at"), &self.ends_at, gaps);
        let ordered =
            !comparable(&[&self.starts_at, &self.ends_at]) || self.starts_at < self.ends_at;
        gaps.need(ordered, format!("{field}.ends_at"), "not after starts_at");
        let original = self.first_original_at.as_deref();
        let place = format!("{field}.first_original_at");
        self.first_seen(&place, self.original_seen, original, gaps);
        let fix_worked = self.first_fix_worked_at.as_deref();
        let place = format!("{field}.first_fix_worked_at");
        self.first_seen(&place, self.fix_worked_seen, fix_worked, gaps);
    }

    /// A signal that was seen has a first time inside the period. One that was not has none.
    fn first_seen(&self, field: &str, count: u64, first: Option<&str>, gaps: &mut Gaps<'_>) {
        let Some(first) = first else {
            gaps.need(count == 0, field, "the signal was seen, but not when");
            return;
        };
        gaps.need(count > 0, field, "a first time, but the count is zero");
        time(field, first, gaps);
        let (start, end) = (self.starts_at.as_str(), self.ends_at.as_str());
        let inside = !comparable(&[start, first, end]) || (start <= first && first <= end);
        gaps.need(inside, field, "outside the period");
    }

    /// What the counts say so far. The answer can change until the period ends.
    #[must_use]
    pub fn reading(&self) -> Reading {
        match (self.original_seen > 0, self.fix_worked_seen > 0) {
            (false, true) => Reading::Works,
            (false, false) => Reading::NotSeenYet,
            (true, false) => Reading::DoesNotWork,
            (true, true) => Reading::WorksSometimes,
        }
    }

    /// The lines for the log: one when each signal was first seen, and one for the end of the
    /// period, even if neither was seen. Call this after the period, on a watch that passes
    /// [`Watch::check`]. The lines are in order of time, unless a time is malformed.
    #[must_use]
    pub fn log_lines(&self) -> Vec<LogLine> {
        let ended = LogEvent::PeriodEnded {
            reading: self.reading(),
            original_seen: self.original_seen,
            fix_worked_seen: self.fix_worked_seen,
        };
        let events = [
            (self.first_original_at.as_ref(), LogEvent::OriginalFirstSeen),
            (
                self.first_fix_worked_at.as_ref(),
                LogEvent::FixWorkedFirstSeen,
            ),
            (Some(&self.ends_at), ended),
        ];
        let line = |(at, event): (Option<&String>, LogEvent)| at.map(|at| self.line(at, event));
        let mut lines: Vec<LogLine> = events.into_iter().filter_map(line).collect();
        if lines.iter().all(|line| is_utc_time(&line.at)) {
            lines.sort_by(|a, b| a.at.cmp(&b.at));
        }
        lines
    }

    fn line(&self, at: &str, event: LogEvent) -> LogLine {
        LogLine {
            at: at.to_owned(),
            run: self.run.clone(),
            expectation: self.expectation.clone(),
            release: self.release.clone(),
            event,
        }
    }
}

fn time(field: &str, text: &str, gaps: &mut Gaps<'_>) {
    let why = "not a UTC time such as 2030-01-31T09:00:00Z";
    gaps.need(is_utc_time(text), field, why);
}

/// Times sort as text only when all of them have the same shape.
fn comparable(times: &[&str]) -> bool {
    times.iter().all(|time| is_utc_time(time))
}

/// Whether the text is an RFC 3339 time in UTC with whole seconds. A fraction is refused,
/// because text with and without one does not sort by time. The day is checked only
/// against 31.
fn is_utc_time(text: &str) -> bool {
    let shape = b"0000-00-00T00:00:00Z";
    let fits = |(byte, form): (u8, &u8)| match form {
        b'0' => byte.is_ascii_digit(),
        _ => byte == *form,
    };
    if text.len() != shape.len() || !text.bytes().zip(shape).all(fits) {
        return false;
    }
    let within = |at: usize, low: &str, high: &str| (low..=high).contains(&&text[at..at + 2]);
    within(5, "01", "12")
        && within(8, "01", "31")
        && within(11, "00", "23")
        && within(14, "00", "59")
        && within(17, "00", "60")
}
