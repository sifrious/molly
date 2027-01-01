//! One change restated in the loop's grammar: who does what, when, and what should happen.

use crate::claim::{Citation, Claim};
use crate::gaps::Gaps;
use crate::search::Search;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The `schema_version` of a triage record.
pub const SCHEMA_VERSION: &str = "loop-triage.v1";

/// Who or what says that an expected result is right.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Authority {
    Person {
        name: String,
        reference: String,
    },
    Ticket {
        reference: String,
    },
    /// A rule in the documentation.
    Rule {
        citation: Citation,
    },
    /// A user story that a person accepted.
    Story {
        id: String,
    },
}

impl Authority {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        match self {
            Self::Person { name, reference } => {
                gaps.text(format!("{field}.name"), name);
                gaps.text(format!("{field}.reference"), reference);
            }
            Self::Ticket { reference } => gaps.text(format!("{field}.reference"), reference),
            Self::Story { id } => gaps.text(format!("{field}.id"), id),
            Self::Rule { citation } => gaps.citation(format!("{field}.citation"), Some(citation)),
        }
    }
}

/// Whether anybody with authority stands behind an expectation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Nobody does. A result can differ from a proposal, but it cannot be broken.
    Proposed,
    Authorized,
}

/// Which actors are affected, how often, and what data is at risk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Impact {
    pub actors: Claim,
    pub frequency: Claim,
    pub data_at_risk: Claim,
}

/// Earlier or parallel work, with the searches that looked for it. An empty list with no
/// search means that nobody looked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Related {
    pub found: Vec<Claim>,
    pub searches: Vec<Search>,
}

impl Related {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        let looked = !self.found.is_empty() || !self.searches.is_empty();
        gaps.need(looked, field, "nobody looked");
        for (i, claim) in self.found.iter().enumerate() {
            gaps.given(format!("{field}.found[{i}]"), claim);
        }
        for (i, search) in self.searches.iter().enumerate() {
            search.check(&format!("{field}.searches[{i}]"), gaps);
        }
    }
}

/// Something the evidence cannot settle, and the person who can.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: String,
    pub text: String,
    /// Who can answer it.
    pub owner: String,
    /// Whether the plan depends on the answer. Nothing acts while such a question is open.
    pub affects_plan: bool,
}

impl Question {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.id"), &self.id);
        gaps.text(format!("{field}.text"), &self.text);
        gaps.text(format!("{field}.owner"), &self.owner);
    }
}

/// The triage of one problem in one change. A change with two problems gets two records.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Triage {
    pub schema_version: String,
    /// The id of the change record.
    pub change: String,
    /// The role, such as `agent.mcp`.
    pub actor: Claim,
    /// The state that changes what this actor can do or see, when there is one.
    pub variant: Option<Claim>,
    /// What the actor does.
    pub motion: Claim,
    /// What must be true when they do it.
    pub condition: Claim,
    pub expected: Claim,
    pub observed: Claim,
    /// The path and symbol where the result is decided.
    pub location: Claim,
    pub authority: Option<Authority>,
    pub impact: Impact,
    pub history: Related,
    pub open_questions: Vec<Question>,
}

impl Triage {
    /// An expectation without authority stays proposed.
    #[must_use]
    pub fn standing(&self) -> Standing {
        match self.authority {
            None => Standing::Proposed,
            Some(_) => Standing::Authorized,
        }
    }

    /// Checks what a triage record needs before it is kept. An unknown is a valid answer
    /// here, so the list names only claims whose grade is not backed and questions that
    /// nobody owns. Code is never the authority for its own behavior.
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        let version = self.schema_version == SCHEMA_VERSION;
        let why = format!("expected {SCHEMA_VERSION}");
        gaps.need(version, format!("{field}.schema_version"), why);
        let ours = self.change == gaps.context.change.id();
        gaps.need(ours, format!("{field}.change"), "names another change");
        for (name, claim) in self.claims() {
            gaps.honest(format!("{field}.{name}"), claim);
        }
        if let Some(authority) = &self.authority {
            let place = format!("{field}.authority");
            authority.check(&place, gaps);
            if let Authority::Rule { citation } = authority {
                let mut under_test = self.location.citations().iter().filter_map(Citation::path);
                let own = citation
                    .path()
                    .is_none_or(|rule| under_test.any(|p| p == rule));
                gaps.need(!own, place, "the code under test is not an authority");
            }
        }
        for (i, question) in self.open_questions.iter().enumerate() {
            let mut before = self.open_questions[..i].iter();
            let first = before.all(|other| other.id != question.id);
            gaps.need(
                first,
                format!("{field}.open_questions[{i}].id"),
                "used twice",
            );
            question.check(&format!("{field}.open_questions[{i}]"), gaps);
        }
    }

    fn claims(&self) -> Vec<(&'static str, &Claim)> {
        let mut claims = vec![
            ("actor", &self.actor),
            ("motion", &self.motion),
            ("condition", &self.condition),
            ("expected", &self.expected),
            ("observed", &self.observed),
            ("location", &self.location),
            ("impact.actors", &self.impact.actors),
            ("impact.frequency", &self.impact.frequency),
            ("impact.data_at_risk", &self.impact.data_at_risk),
        ];
        claims.extend(self.variant.iter().map(|variant| ("variant", variant)));
        claims
    }
}
