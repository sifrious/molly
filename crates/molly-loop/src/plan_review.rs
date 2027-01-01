//! The complexity review of a plan, before any code is written.
//!
//! The seven checks and the three labels are the ones that Molly's reviewer uses on finished
//! code. This module only holds the answers and says what is missing from them.

use crate::actor::Actor;
use crate::gaps::Gaps;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One of the seven checks. JSON uses the letter.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub enum Check {
    /// Derivable stored data.
    A,
    /// Impure decisions.
    B,
    /// Decisions in transport code.
    C,
    /// Hidden ordering.
    D,
    /// Speculative generality.
    E,
    /// Volume.
    F,
    /// Leaky caches and indexes.
    G,
}

impl Check {
    pub const ALL: [Self; 7] = [
        Self::A,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
    ];

    /// The question that the check asks of a plan.
    #[must_use]
    pub fn question(self) -> &'static str {
        match self {
            Self::A => "Does it store something that can be computed?",
            Self::B => "Does it mix a decision with time, input or output?",
            Self::C => "Does it put a rule in a controller, command or view?",
            Self::D => "Does it depend on something being called first?",
            Self::E => "Which current story needs each new class, interface or setting?",
            Self::F => "Is there a shorter way using code that exists?",
            Self::G => "Does a new cache or index change behavior elsewhere?",
        }
    }
}

/// Why a part of the plan is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    /// A story fails without it.
    Essential,
    /// A person agreed to keep it, for a written reason.
    Pragmatic,
    /// Every story still passes without it, so the plan must lose it.
    Accidental,
}

/// Something that the plan adds or keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub label: Option<Label>,
    /// The check that found it, when one did.
    pub check: Option<Check>,
    pub reason: String,
    /// The story that fails without it.
    pub needed_by: Option<String>,
    /// The person who agreed to keep it.
    pub agreed_by: Option<Actor>,
}

/// One number from one probe, taken before the change. Measurements stay separate and are
/// never added into a score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Measurement {
    pub probe: String,
    pub path: String,
    pub value: u64,
    /// What the number does not show.
    pub limitation: String,
}

/// A check that was not run, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkippedCheck {
    pub check: Check,
    #[serde(default)]
    pub reason: String,
}

/// The review of one plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PlanReview {
    pub checks_run: Vec<Check>,
    pub skipped: Vec<SkippedCheck>,
    /// The complexity that was there before the change, so that it is not blamed on it.
    pub baseline: Vec<Measurement>,
    pub parts: Vec<Part>,
}

impl PlanReview {
    /// The parts that the plan must lose, in the order of the plan.
    #[must_use]
    pub fn accidental(&self) -> Vec<&Part> {
        let accidental = |part: &&Part| part.label == Some(Label::Accidental);
        self.parts.iter().filter(accidental).collect()
    }

    /// Lists every check that did not run and every part that may not stay as it is.
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        for check in Check::ALL {
            self.check_ran(check, field, gaps);
        }
        for (i, measurement) in self.baseline.iter().enumerate() {
            measurement.check(&format!("{field}.baseline[{i}]"), gaps);
        }
        for (i, part) in self.parts.iter().enumerate() {
            part.check(&format!("{field}.parts[{i}]"), gaps);
        }
    }

    fn check_ran(&self, check: Check, field: &str, gaps: &mut Gaps<'_>) {
        let run = self.checks_run.contains(&check);
        let skipped = self.skipped.iter().find(|skip| skip.check == check);
        let why = match (run, skipped) {
            (true, None) => return,
            (true, Some(_)) => "listed as run and as skipped".to_owned(),
            (false, None) => "not run".to_owned(),
            (false, Some(skip)) if skip.reason.trim().is_empty() => {
                "skipped without a reason".to_owned()
            }
            (false, Some(skip)) => format!("skipped: {}", skip.reason),
        };
        gaps.need(false, format!("{field}.checks_run[{check:?}]"), why);
    }
}

impl Measurement {
    fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.probe"), &self.probe);
        gaps.text(format!("{field}.path"), &self.path);
        gaps.text(format!("{field}.limitation"), &self.limitation);
    }
}

impl Part {
    fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.name"), &self.name);
        gaps.text(format!("{field}.reason"), &self.reason);
        let label = format!("{field}.label");
        match self.label {
            None => gaps.need(false, label, "not labeled"),
            Some(Label::Essential) => {
                let story = self.needed_by.as_deref().unwrap_or_default();
                let named = !story.trim().is_empty();
                let why = "no story is named that fails without it";
                gaps.need(named, format!("{field}.needed_by"), why);
            }
            Some(Label::Pragmatic) => {
                let agreed = self.agreed_by.as_ref().is_some_and(Actor::is_person);
                if !agreed {
                    let why = "a person has not agreed to keep it";
                    gaps.person(format!("{field}.agreed_by"), why);
                }
            }
            Some(Label::Accidental) => {
                let why = format!("{} is accidental, remove it from the plan", self.name);
                gaps.need(false, label, why);
            }
        }
    }
}
