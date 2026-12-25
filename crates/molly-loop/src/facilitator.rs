//! Which step runs next, decided from the records of a run.
//!
//! [`next`] is a program. It judges no work, writes no code and changes no record. It looks at
//! the steps in order and stops at the first one that is not finished, so nothing acts while
//! `hypothesis`, `evidence` or `statement` has a failure. No entry in the journal can move it
//! past one: an answer, an approval or a used-up budget changes only what it asks for.

use crate::claim::{Context, CurrentText};
use crate::entry::StopCause;
use crate::gaps::{Gaps, Missing};
use crate::run::{Return, Run, Slot};
use crate::step::Step;
use crate::steps::{Earlier, Outcome, Record};
use crate::triage::Question;
use serde::{Deserialize, Serialize};

/// The cited texts as they are now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Texts {
    /// On the base branch, without this run's change.
    pub base: Vec<CurrentText>,
    /// With this run's change. Steps from `system_check` on look here first.
    pub fixed: Vec<CurrentText>,
}

/// Why a step runs now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Reason {
    /// It is the next step in the usual order.
    InOrder,
    /// The step that receives the record refused it, and lists exactly what is missing.
    Refused { by: Step, missing: Vec<Missing> },
    /// Another step sent the record back, or an earlier record changed.
    Returned { because: Return },
    /// The problem did not appear in anything that was tried.
    NotReproduced { tried: Vec<String> },
    /// The finished code has parts that no story needs.
    AccidentalParts { parts: Vec<String> },
    /// The run ends without a change, and the next run should still find out why.
    NothingToFix { outcome: Ending },
}

/// How a run ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    Fixed,
    /// The change went out and the original signal came back. A new run takes it from here.
    NotFixed,
    ExpectationWrong,
    AlreadyExists,
    ClosedByPerson,
}

/// The one thing to do now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Run {
        step: Step,
        reason: Reason,
    },
    /// Only a person can move the run. Other runs go on.
    AskPerson {
        step: Step,
        questions: Vec<Question>,
        missing: Vec<Missing>,
    },
    /// The step gave up. Show what is known. A new record of the step starts it again.
    Stopped {
        step: Step,
        cause: StopCause,
        known: String,
    },
    Finished {
        ending: Ending,
    },
}

/// What the run does next. The same run and texts always give the same action.
#[must_use]
pub fn next(run: &Run, texts: &Texts) -> Action {
    if run.closed().is_some() {
        return finish(run, texts, Ending::ClosedByPerson);
    }
    let blocking = run.blocking();
    if !blocking.is_empty() {
        let questions = blocking.into_iter().cloned().collect();
        return ask(first_unfinished(run), questions, Vec::new());
    }
    for step in Step::ALL {
        if let Some(action) = look_at(run, texts, step) {
            return action;
        }
    }
    let ending = if came_back(run) {
        Ending::NotFixed
    } else {
        Ending::Fixed
    };
    Action::Finished { ending }
}

/// Whether the release watch saw the original signal again.
fn came_back(run: &Run) -> bool {
    match run.record(Step::Monitor) {
        Some(Record::Monitor(monitor)) => {
            let watch = monitor.watch.as_ref();
            watch.is_some_and(|watch| watch.reading().starts_new_run())
        }
        _ => false,
    }
}

/// Decides every run on its own, so a run that waits for a person holds up no other.
#[must_use]
pub fn next_of_each<'a>(runs: impl IntoIterator<Item = (&'a Run, &'a Texts)>) -> Vec<Action> {
    let runs = runs.into_iter();
    runs.map(|(run, texts)| next(run, texts)).collect()
}

/// Everything that keeps the run from acting: the failures of the first three steps.
#[must_use]
pub fn may_act(run: &Run, texts: &Texts) -> bool {
    let before = [Step::Hypothesis, Step::Evidence, Step::Statement];
    run.closed().is_none()
        && run.blocking().is_empty()
        && before
            .into_iter()
            .all(|step| look_at(run, texts, step).is_none())
}

/// What a finished run of the step still lacks.
#[must_use]
pub fn missing(run: &Run, texts: &Texts, step: Step) -> Vec<Missing> {
    let Some(record) = run.record(step) else {
        return Vec::new();
    };
    let mut current = Vec::new();
    if step >= Step::SystemCheck {
        current.extend(texts.fixed.iter().cloned());
    }
    let base = texts.base.iter().filter(|text| {
        let mut fixed = current.iter();
        !fixed.any(|f: &CurrentText| f.path == text.path && f.symbol == text.symbol)
    });
    let base: Vec<CurrentText> = base.cloned().collect();
    current.extend(base);
    let change = run.change();
    let context = Context {
        change,
        current: &current,
    };
    let mut earlier = Earlier::default();
    for before in Step::ALL.into_iter().filter(|before| *before < step) {
        if let Some(record) = run.record(before) {
            earlier.insert(record);
        }
    }
    let mut gaps = Gaps::new(context);
    record.check(&earlier, &mut gaps);
    gaps.into_list()
}

/// The action that this step calls for, or `None` when the next step may be looked at.
fn look_at(run: &Run, texts: &Texts, step: Step) -> Option<Action> {
    match run.slot(step) {
        Slot::Empty => Some(start(step, Reason::InOrder)),
        Slot::NotNeeded(_) => None,
        Slot::Returned { why, .. } => {
            let because = why.clone();
            Some(start(step, Reason::Returned { because }))
        }
        Slot::Stopped { cause, known } => {
            let (cause, known) = (*cause, known.clone());
            Some(Action::Stopped { step, cause, known })
        }
        Slot::Ready { record, repeated } => {
            let missing = missing(run, texts, step);
            if missing.is_empty() {
                return after(run, texts, record);
            }
            Some(refuse(step, *repeated, missing))
        }
    }
}

fn refuse(step: Step, repeated: bool, missing: Vec<Missing>) -> Action {
    if missing.iter().all(|m| m.needs_person) {
        return ask(step, Vec::new(), missing);
    }
    if repeated {
        let fields: Vec<&str> = missing.iter().map(|m| m.field.as_str()).collect();
        return no_progress(step, &format!("still missing: {}", fields.join(", ")));
    }
    let by = step.receiver().unwrap_or(step);
    start(step, Reason::Refused { by, missing })
}

/// Where a complete record leads when it is not simply the next step.
fn after(run: &Run, texts: &Texts, record: &Record) -> Option<Action> {
    match record {
        Record::Evidence(evidence) => match run.outcome()? {
            Outcome::Reproduced => None,
            Outcome::NotReproduced => {
                let tried = evidence.tried.clone();
                Some(again(
                    run,
                    Step::Hypothesis,
                    Reason::NotReproduced { tried },
                ))
            }
            Outcome::ExpectationWrong => Some(finish(run, texts, Ending::ExpectationWrong)),
            Outcome::AlreadyExists => Some(finish(run, texts, Ending::AlreadyExists)),
        },
        Record::Statement(_) => {
            let open = run.open_questions().into_iter();
            let questions: Vec<Question> = open.filter(|q| q.affects_plan).cloned().collect();
            let waits = !questions.is_empty();
            waits.then(|| ask(Step::Statement, questions, Vec::new()))
        }
        Record::Compare(compare) => {
            let parts = compare.review.accidental().into_iter();
            let parts: Vec<String> = parts.map(|part| part.name.clone()).collect();
            let returns = !parts.is_empty();
            returns.then(|| again(run, Step::Statement, Reason::AccidentalParts { parts }))
        }
        _ => None,
    }
}

/// Runs an earlier step again, unless it already answered with the same record.
fn again(run: &Run, step: Step, reason: Reason) -> Action {
    if matches!(run.slot(step), Slot::Ready { repeated: true, .. }) {
        return no_progress(step, "the same record was handed back");
    }
    start(step, reason)
}

/// Ends a run that changes nothing. Its last record is still written.
fn finish(run: &Run, texts: &Texts, ending: Ending) -> Action {
    match look_at(run, texts, Step::FollowUp) {
        None => Action::Finished { ending },
        Some(Action::Run {
            reason: Reason::InOrder,
            step,
        }) => start(step, Reason::NothingToFix { outcome: ending }),
        Some(action) => action,
    }
}

fn first_unfinished(run: &Run) -> Step {
    let mut steps = Step::ALL.into_iter();
    let open = |step: &Step| !matches!(run.slot(*step), Slot::Ready { .. } | Slot::NotNeeded(_));
    steps.find(open).unwrap_or(Step::FollowUp)
}

fn start(step: Step, reason: Reason) -> Action {
    Action::Run { step, reason }
}

fn ask(step: Step, questions: Vec<Question>, missing: Vec<Missing>) -> Action {
    Action::AskPerson {
        step,
        questions,
        missing,
    }
}

fn no_progress(step: Step, known: &str) -> Action {
    Action::Stopped {
        step,
        cause: StopCause::NoProgress,
        known: known.to_owned(),
    }
}
