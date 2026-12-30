use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub duration_seconds: u64,
    pub check_every_seconds: u64,
}

impl Plan {
    pub fn valid(&self) -> bool {
        (1..=31_536_000).contains(&self.duration_seconds)
            && (1..=self.duration_seconds).contains(&self.check_every_seconds)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Window {
    pub attempt: u32,
    pub merge_sha: String,
    pub merge_evidence: String,
    pub started_at: u64,
    pub ends_at: u64,
    pub next_check_at: u64,
    pub last_at: u64,
    pub last_verification: Option<String>,
    pub last_follow_up: Option<String>,
    pub terminal_failure: Option<String>,
    pub summary: Option<String>,
    #[serde(skip)]
    pub evidence: BTreeSet<String>,
}

impl Window {
    pub fn new(
        attempt: u32,
        merge_sha: String,
        evidence: String,
        at: u64,
        plan: &Plan,
    ) -> Option<Self> {
        Some(Self {
            attempt,
            merge_sha,
            merge_evidence: evidence.clone(),
            started_at: at,
            ends_at: at.checked_add(plan.duration_seconds)?,
            next_check_at: at.checked_add(plan.check_every_seconds)?,
            last_at: at,
            last_verification: None,
            last_follow_up: None,
            terminal_failure: None,
            summary: None,
            evidence: BTreeSet::from([evidence]),
        })
    }

    pub fn active(&self, at: u64) -> bool {
        at >= self.last_at && at < self.ends_at && self.summary.is_none()
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case", tag = "effect")]
pub(super) enum Pending {
    Verify { due_at: u64, before: u64 },
    RecordSummary { not_before: u64 },
}
