//! What a record still lacks. The step that receives a record refuses it with this list.

use crate::claim::{Citation, Claim, Context};
use serde::{Deserialize, Serialize};
use std::fmt;

/// One thing that a record lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Missing {
    /// The field, such as `condition` or `plans[0].undo`.
    pub field: String,
    pub why: String,
    /// Whether only a person can supply it.
    #[serde(default)]
    pub needs_person: bool,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "missing: {} ({})", self.field, self.why)
    }
}

/// Collects what a record lacks, so that a refusal lists everything at once.
#[derive(Debug)]
pub struct Gaps<'a> {
    pub context: Context<'a>,
    found: Vec<Missing>,
}

impl<'a> Gaps<'a> {
    #[must_use]
    pub fn new(context: Context<'a>) -> Self {
        Self {
            context,
            found: Vec::new(),
        }
    }

    /// Adds the field when `holds` is false.
    pub fn need(&mut self, holds: bool, field: impl Into<String>, why: impl Into<String>) {
        if !holds {
            self.found.push(Missing {
                field: field.into(),
                why: why.into(),
                needs_person: false,
            });
        }
    }

    /// Adds the field, and says that only a person can supply it.
    pub fn person(&mut self, field: impl Into<String>, why: impl Into<String>) {
        self.found.push(Missing {
            field: field.into(),
            why: why.into(),
            needs_person: true,
        });
    }

    /// The text must not be empty.
    pub fn text(&mut self, field: impl Into<String>, text: &str) {
        self.need(!text.trim().is_empty(), field, "empty");
    }

    /// The list must not be empty.
    pub fn some<T>(&mut self, field: impl Into<String>, items: &[T]) {
        self.need(!items.is_empty(), field, "nothing listed");
    }

    /// The claim must say something. A marked assumption is allowed.
    pub fn given(&mut self, field: impl Into<String>, claim: &Claim) {
        if let Err(unusable) = claim.given(self.context) {
            self.need(false, field, unusable.to_string());
        }
    }

    /// The claim must be able to support another one.
    pub fn supported(&mut self, field: impl Into<String>, claim: &Claim) {
        if let Err(unusable) = claim.supports(self.context) {
            self.need(false, field, unusable.to_string());
        }
    }

    /// An unknown is allowed here. A claim that is made must be backed.
    pub fn honest(&mut self, field: impl Into<String>, claim: &Claim) {
        if !matches!(claim, Claim::Unknown { .. }) {
            self.given(field, claim);
        }
    }

    pub fn citation(&mut self, field: impl Into<String>, citation: Option<&Citation>) {
        match citation.map(|c| c.check(self.context)) {
            None => self.need(false, field, "no citation"),
            Some(Err(unusable)) => self.need(false, field, unusable.to_string()),
            Some(Ok(())) => {}
        }
    }

    #[must_use]
    pub fn into_list(self) -> Vec<Missing> {
        self.found
    }
}
