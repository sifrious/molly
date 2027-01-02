//! Who did something, and what a person approved.

use crate::gaps::Gaps;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    Person,
    Agent,
    Program,
}

/// Who acted. The caller vouches for the kind: this crate cannot tell a person from a
/// program that claims to be one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    pub kind: ActorKind,
    pub name: String,
}

impl Actor {
    /// Whether a named person acted.
    #[must_use]
    pub fn is_person(&self) -> bool {
        self.kind == ActorKind::Person && !self.name.trim().is_empty()
    }
}

/// A person's approval of one exact thing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub by: Actor,
    /// The digest of what was approved. The approval ends when the digest changes.
    pub covers: String,
}

impl Approval {
    /// Checks that a person approved exactly this digest.
    pub fn check(approval: Option<&Self>, covers: &str, field: &str, gaps: &mut Gaps<'_>) {
        match approval {
            None => gaps.person(field, "a person has not approved it"),
            Some(approval) if !approval.by.is_person() => {
                gaps.person(field, "only a person can approve it");
            }
            Some(approval) if approval.covers != covers => {
                gaps.person(field, "the approval covers something else");
            }
            Some(_) => {}
        }
    }
}
