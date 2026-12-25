//! The entries of a run's journal: the five messages between steps, and what a person or the
//! caller adds.

use crate::actor::Actor;
use crate::claim::Citation;
use crate::step::Step;
use crate::steps::Record;
use crate::triage::Question;
use serde::{Deserialize, Serialize};

/// Why a step stopped without a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopCause {
    Crashed,
    OutOfBudget,
    /// The step handed back the same record that was refused or returned.
    NoProgress,
}

/// One line of the journal. `about` is the digest of the record that a message cites, or the
/// id of the change before there is a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "entry", rename_all = "snake_case", deny_unknown_fields)]
pub enum Entry {
    /// My record is ready.
    Handoff { record: Record },
    /// I am missing this path, symbol or rule. It does not count as a failed attempt.
    NeedContext {
        from: Step,
        about: String,
        missing: Vec<String>,
    },
    /// This record conflicts with evidence that I can cite.
    Challenge {
        from: Step,
        about: String,
        reason: String,
        citations: Vec<Citation>,
    },
    /// I need a decision or a permission.
    Blocked {
        from: Step,
        about: String,
        question: Question,
    },
    /// This step has nothing to do, for this reason.
    NotNeeded {
        from: Step,
        about: String,
        reason: String,
    },
    /// The step ended without a record. `known` is what it had by then.
    Stopped {
        from: Step,
        cause: StopCause,
        known: String,
    },
    /// A person answers a question.
    Answer {
        question: String,
        text: String,
        by: Actor,
    },
    /// A person ends the run. Nothing acts after it.
    Close { reason: String, by: Actor },
}
