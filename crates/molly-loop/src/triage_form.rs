//! The two forms of a triage record.
//!
//! A [`Triage`] says who does what, when, and what should happen, with a graded claim for each
//! part. A [`Desk`] record says what a person at a desk should do with the change, and why. The
//! `triage` command checks either. The `hypothesis` step keeps the first form, because its
//! claims are what the later steps cite.

use crate::gaps::Gaps;
use crate::triage::Triage;
use serde::{Deserialize, Serialize};

/// The `schema_version` of a desk record.
pub const DESK_SCHEMA_VERSION: &str = "loop-desk-triage.v1";

/// What the change needs from a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeskGroup {
    /// The sources settle it.
    Clear,
    /// A person has to decide.
    Judgment,
    /// The work it asks for is already closed.
    Stale,
    /// Something has to be read or run first.
    Waiting,
}

/// One change as a decision for a person.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Desk {
    pub schema_version: String,
    /// The id of the change record.
    pub change: String,
    /// The suggested answer, in words.
    pub answer: String,
    /// The offered choice that the answer picks. `None` when no choice fits.
    pub choice: Option<String>,
    /// Each fact behind the answer.
    pub why: Vec<String>,
    /// Where the facts were read, as links, ticket keys or paths.
    pub sources: Vec<String>,
    /// What happens next.
    pub next: String,
    pub group: Option<DeskGroup>,
}

impl Desk {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        let version = self.schema_version == DESK_SCHEMA_VERSION;
        let why = format!("expected {DESK_SCHEMA_VERSION}");
        gaps.need(version, format!("{field}.schema_version"), why);
        let ours = self.change == gaps.context.change.id();
        gaps.need(ours, format!("{field}.change"), "names another change");
        gaps.text(format!("{field}.answer"), &self.answer);
        if let Some(choice) = &self.choice {
            gaps.text(format!("{field}.choice"), choice);
        }
        for (name, list) in [("why", &self.why), ("sources", &self.sources)] {
            gaps.some(format!("{field}.{name}"), list);
            for (i, text) in list.iter().enumerate() {
                gaps.text(format!("{field}.{name}[{i}]"), text);
            }
        }
        gaps.text(format!("{field}.next"), &self.next);
        gaps.need(self.group.is_some(), format!("{field}.group"), "not given");
    }
}

/// A triage record in one of its two forms. The `schema_version` says which one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum TriageForm {
    Claims(Box<Triage>),
    Desk(Desk),
}

impl<'de> Deserialize<'de> for TriageForm {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(deserializer)?;
        let desk = value["schema_version"] == DESK_SCHEMA_VERSION;
        let form = if desk {
            serde_json::from_value(value).map(Self::Desk)
        } else {
            serde_json::from_value(value).map(Self::Claims)
        };
        form.map_err(D::Error::custom)
    }
}

impl TriageForm {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        match self {
            Self::Claims(triage) => triage.check(field, gaps),
            Self::Desk(desk) => desk.check(field, gaps),
        }
    }
}
