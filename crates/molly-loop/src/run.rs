//! A run: one change, and the journal of what the steps said about it.

use crate::change::ChangeRecord;
use crate::claim::Citation;
use crate::entry::{Entry, StopCause};
use crate::step::Step;
use crate::steps::{Evidence, Outcome, Record};
use crate::triage::Question;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// The `schema_version` of a run document.
pub const SCHEMA_VERSION: &str = "loop-run.v1";

/// Why the journal does not take an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused(pub String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Why a step has to run again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Return {
    /// A record that this one was built on changed.
    OutOfDate {
        changed: Step,
    },
    NeedContext {
        from: Step,
        missing: Vec<String>,
    },
    Challenge {
        from: Step,
        reason: String,
    },
    /// A person answered a question that the plan depends on.
    Answered {
        question: String,
        text: String,
    },
}

/// Where a step stands, as far as the journal alone can tell.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Slot {
    Empty,
    Ready {
        record: Box<Record>,
        /// The same record was handed over again after it was looked at.
        repeated: bool,
    },
    NotNeeded(String),
    Returned {
        why: Return,
        /// The digest of the record that was sent back. Handing it over again is no answer.
        sent_back: Option<String>,
    },
    Stopped {
        cause: StopCause,
        known: String,
    },
}

/// One change on its way through the steps. A run knows nothing about other runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Run {
    change: ChangeRecord,
    entries: Vec<Entry>,
    slots: BTreeMap<Step, Slot>,
    questions: Vec<Question>,
    /// Each question that a person answered. A new question with an old id is a new question.
    answered: Vec<Question>,
    closed: Option<String>,
}

/// The JSON of a run.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    schema_version: String,
    change: ChangeRecord,
    entries: Vec<Entry>,
}

impl TryFrom<Stored> for Run {
    type Error = Refused;

    fn try_from(stored: Stored) -> Result<Self, Refused> {
        if stored.schema_version != SCHEMA_VERSION {
            let found = stored.schema_version;
            return Err(Refused(format!(
                "schema_version is {found}, expected {SCHEMA_VERSION}"
            )));
        }
        let mut run = Self::new(stored.change);
        for (i, entry) in stored.entries.into_iter().enumerate() {
            run.add(entry)
                .map_err(|refused| Refused(format!("entries[{i}]: {refused}")))?;
        }
        Ok(run)
    }
}

impl From<Run> for Stored {
    fn from(run: Run) -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_owned(),
            change: run.change,
            entries: run.entries,
        }
    }
}

fn require(holds: bool, why: &str) -> Result<(), Refused> {
    if holds {
        Ok(())
    } else {
        Err(Refused(why.to_owned()))
    }
}

impl Run {
    #[must_use]
    pub fn new(change: ChangeRecord) -> Self {
        Self {
            change,
            entries: Vec::new(),
            slots: BTreeMap::new(),
            questions: Vec::new(),
            answered: Vec::new(),
            closed: None,
        }
    }

    #[must_use]
    pub fn change(&self) -> &ChangeRecord {
        &self.change
    }

    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The current record of a step.
    #[must_use]
    pub fn record(&self, step: Step) -> Option<&Record> {
        match self.slot(step) {
            Slot::Ready { record, .. } => Some(record),
            _ => None,
        }
    }

    /// Adds one entry to the journal. An incomplete handoff is taken here and refused by the
    /// facilitator, so that the journal shows it.
    ///
    /// # Errors
    /// When a message cites no current record, or somebody without the right to it answers,
    /// closes or skips. The run stays as it was.
    pub fn add(&mut self, entry: Entry) -> Result<(), Refused> {
        match &entry {
            Entry::Handoff { record } => self.hand_over(record.clone()),
            Entry::Stopped { from, cause, known } => {
                let (cause, known) = (*cause, known.clone());
                self.replace(*from, Slot::Stopped { cause, known });
            }
            Entry::Answer { question, text, by } => self.answer(question, text, by.is_person())?,
            Entry::Close { reason, by } => self.close(reason, by.is_person())?,
            message => self.message(message)?,
        }
        self.entries.push(entry);
        Ok(())
    }

    /// Takes a message that cites the record it is about.
    fn message(&mut self, entry: &Entry) -> Result<(), Refused> {
        match entry {
            Entry::NeedContext {
                from,
                about,
                missing,
            } => {
                let named = missing.iter().any(|m| !m.trim().is_empty());
                require(named, "need_context names nothing that is missing")?;
                let (from, missing) = (*from, missing.clone());
                self.send_back(from, about, Return::NeedContext { from, missing })
            }
            Entry::Challenge {
                from,
                about,
                reason,
                citations,
            } => {
                require(!reason.trim().is_empty(), "a challenge needs a reason")?;
                let cited = !citations.is_empty() && citations.iter().all(Citation::is_well_formed);
                require(cited, "a challenge needs a citation")?;
                let (from, reason) = (*from, reason.clone());
                self.send_back(from, about, Return::Challenge { from, reason })
            }
            Entry::Blocked {
                about, question, ..
            } => {
                self.cites(about)?;
                self.ask(question)
            }
            Entry::NotNeeded {
                from,
                about,
                reason,
            } => self.skip(*from, about, reason),
            _ => Ok(()),
        }
    }

    fn skip(&mut self, step: Step, about: &str, reason: &str) -> Result<(), Refused> {
        require(!reason.trim().is_empty(), "not_needed needs a reason")?;
        self.cites(about)?;
        let why = format!("{step} may not be skipped");
        require(step.may_be_not_needed(), &why)?;
        self.replace(step, Slot::NotNeeded(reason.to_owned()));
        Ok(())
    }

    fn close(&mut self, reason: &str, person: bool) -> Result<(), Refused> {
        require(person, "only a person can close a run")?;
        require(!reason.trim().is_empty(), "closing a run needs a reason")?;
        self.closed = Some(reason.to_owned());
        self.slots.remove(&Step::FollowUp);
        Ok(())
    }

    pub(crate) fn slot(&self, step: Step) -> &Slot {
        self.slots.get(&step).unwrap_or(&Slot::Empty)
    }

    pub(crate) fn closed(&self) -> Option<&str> {
        self.closed.as_deref()
    }

    /// The questions that nobody has answered, in the order in which they were asked.
    #[must_use]
    pub fn open_questions(&self) -> Vec<&Question> {
        let hypothesis = match self.record(Step::Hypothesis) {
            Some(Record::Hypothesis(record)) => &record.triage.open_questions[..],
            _ => &[],
        };
        let all = hypothesis.iter().chain(&self.questions);
        all.filter(|q| !self.answered.contains(q)).collect()
    }

    /// The questions that a step cannot go on without.
    pub(crate) fn blocking(&self) -> Vec<&Question> {
        let asked = self.questions.iter();
        asked.filter(|q| !self.answered.contains(q)).collect()
    }

    fn owner(&self, about: &str) -> Option<Step> {
        let mut steps = Step::ALL.into_iter();
        steps.find(|step| self.record(*step).is_some_and(|r| r.sha256() == about))
    }

    fn cites(&self, about: &str) -> Result<(), Refused> {
        let known = about == self.change.id() || self.owner(about).is_some();
        require(known, "about names no current record of this run")
    }

    fn ask(&mut self, question: &Question) -> Result<(), Refused> {
        let filled = [&question.id, &question.text, &question.owner];
        let filled = filled.iter().all(|text| !text.trim().is_empty());
        require(filled, "a question needs an id, a text and an owner")?;
        let known = self.open_questions().iter().any(|q| q.id == question.id);
        let used = known || self.answered.iter().any(|q| q.id == question.id);
        require(!used, "the question id is already used")?;
        self.questions.push(question.clone());
        Ok(())
    }

    fn answer(&mut self, question: &str, text: &str, person: bool) -> Result<(), Refused> {
        require(person, "only a person can answer a question")?;
        require(!text.trim().is_empty(), "the answer is empty")?;
        let open = self.open_questions().into_iter();
        let open: Vec<Question> = open.filter(|q| q.id == question).cloned().collect();
        require(!open.is_empty(), "no open question has this id")?;
        let affects_plan = open.iter().any(|q| q.affects_plan);
        self.answered.extend(open);
        // The plan was written before the answer, so its step looks at it again.
        if affects_plan && self.record(Step::Statement).is_some() {
            let (question, text) = (question.to_owned(), text.to_owned());
            let why = Return::Answered { question, text };
            let sent_back = None;
            self.replace(Step::Statement, Slot::Returned { why, sent_back });
        }
        Ok(())
    }

    fn send_back(&mut self, from: Step, about: &str, why: Return) -> Result<(), Refused> {
        let owner = self.owner(about);
        let owner = owner.ok_or_else(|| Refused("about names no current record".to_owned()))?;
        require(owner < from, "a step can send back only an earlier record")?;
        let sent_back = Some(about.to_owned());
        self.replace(owner, Slot::Returned { why, sent_back });
        Ok(())
    }

    fn hand_over(&mut self, record: Record) {
        let step = record.step();
        let record = Box::new(record);
        let sha256 = record.sha256();
        match self.slot(step) {
            Slot::Ready { record: old, .. } if old.sha256() == sha256 => {
                let repeated = true;
                self.slots.insert(step, Slot::Ready { record, repeated });
                return;
            }
            Slot::Returned { sent_back, .. } if sent_back.as_ref() == Some(&sha256) => {
                let cause = StopCause::NoProgress;
                let known = "the same record was handed back".to_owned();
                self.slots.insert(step, Slot::Stopped { cause, known });
                return;
            }
            _ => {}
        }
        for earlier in Step::ALL.into_iter().filter(|s| *s < step) {
            if let Some(Slot::Ready { repeated, .. }) = self.slots.get_mut(&earlier) {
                *repeated = false;
            }
        }
        let repeated = false;
        self.replace(step, Slot::Ready { record, repeated });
    }

    /// Puts a step in a new state and marks everything built on it as out of date.
    fn replace(&mut self, step: Step, slot: Slot) {
        self.slots.insert(step, slot);
        for (later, slot) in self.slots.range_mut(step..).skip(1) {
            debug_assert!(*later > step);
            if !matches!(slot, Slot::Returned { .. } | Slot::Empty) {
                let why = Return::OutOfDate { changed: step };
                let sent_back = None;
                *slot = Slot::Returned { why, sent_back };
            }
        }
    }

    /// The outcome of the evidence step.
    pub(crate) fn outcome(&self) -> Option<Outcome> {
        match self.record(Step::Evidence) {
            Some(Record::Evidence(evidence)) => Evidence::clone(evidence).outcome,
            _ => None,
        }
    }
}
