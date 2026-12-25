//! The twelve steps, in their usual order.

use serde::{Deserialize, Serialize};
use std::fmt;

/// A step of the loop. The variants are in the order in which they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Hypothesis,
    Evidence,
    Statement,
    Inventory,
    Fault,
    Removal,
    Request,
    Affected,
    Repair,
    Recheck,
    Compare,
    Record,
}

/// The three parts of the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Identify,
    Act,
    Maintain,
}

impl Step {
    pub const ALL: [Self; 12] = [
        Self::Hypothesis,
        Self::Evidence,
        Self::Statement,
        Self::Inventory,
        Self::Fault,
        Self::Removal,
        Self::Request,
        Self::Affected,
        Self::Repair,
        Self::Recheck,
        Self::Compare,
        Self::Record,
    ];

    #[must_use]
    pub fn group(self) -> Group {
        match self {
            Self::Hypothesis | Self::Evidence | Self::Statement => Group::Identify,
            Self::Recheck | Self::Compare | Self::Record => Group::Maintain,
            _ => Group::Act,
        }
    }

    /// The step that receives this step's record. The last step has none.
    #[must_use]
    pub fn receiver(self) -> Option<Self> {
        Self::ALL.get(self as usize + 1).copied()
    }

    /// Whether the step may answer that it has nothing to do. The first three steps may not,
    /// because nothing acts without them. A request waits for the approved check of `fault`,
    /// a repair waits for the change of `request`, and `record` runs even without a fix.
    #[must_use]
    pub fn may_be_not_needed(self) -> bool {
        matches!(
            self,
            Self::Inventory | Self::Removal | Self::Affected | Self::Recheck | Self::Compare
        )
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hypothesis => "hypothesis",
            Self::Evidence => "evidence",
            Self::Statement => "statement",
            Self::Inventory => "inventory",
            Self::Fault => "fault",
            Self::Removal => "removal",
            Self::Request => "request",
            Self::Affected => "affected",
            Self::Repair => "repair",
            Self::Recheck => "recheck",
            Self::Compare => "compare",
            Self::Record => "record",
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
