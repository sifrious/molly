//! The steps of the loop, in their usual order.
//!
//! Journal and glossary maintenance: the loop appends a dated entry to
//! `.molly/JOURNAL.md` and updates the deduplicated, alphabetical
//! `.molly/GLOSSARY.md` from structured task/run events. Both files are
//! local project state, gitignored by default, and are tracked in Git only
//! when the project opts in with `journal.track_in_git = true`.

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
    Fix,
    SystemCheck,
    PlanComparison,
    Drafts,
    Publish,
    Monitor,
    Compare,
    FollowUp,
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
        Self::Fix,
        Self::SystemCheck,
        Self::PlanComparison,
        Self::Drafts,
        Self::Publish,
        Self::Monitor,
        Self::Compare,
        Self::FollowUp,
    ];

    #[must_use]
    pub fn group(self) -> Group {
        match self {
            Self::Hypothesis | Self::Evidence | Self::Statement => Group::Identify,
            Self::Monitor | Self::Compare | Self::FollowUp => Group::Maintain,
            _ => Group::Act,
        }
    }

    /// The step that receives this step's record. The last step has none.
    #[must_use]
    pub fn receiver(self) -> Option<Self> {
        Self::ALL.get(self as usize + 1).copied()
    }

    /// Whether the step may answer that it has nothing to do. The first seven steps may not:
    /// each one is checked by the next, and nothing acts without the first three.
    /// `follow_up` runs even when nothing was fixed.
    #[must_use]
    pub fn may_be_not_needed(self) -> bool {
        matches!(
            self,
            Self::Drafts | Self::Publish | Self::Monitor | Self::Compare
        )
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hypothesis => "hypothesis",
            Self::Evidence => "evidence",
            Self::Statement => "statement",
            Self::Inventory => "inventory",
            Self::Fix => "fix",
            Self::SystemCheck => "system_check",
            Self::PlanComparison => "plan_comparison",
            Self::Drafts => "drafts",
            Self::Publish => "publish",
            Self::Monitor => "monitor",
            Self::Compare => "compare",
            Self::FollowUp => "follow_up",
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
