use super::Earlier;
use crate::claim::Claim;
use crate::gaps::Gaps;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How the fix gets on with one other system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SystemOutcome {
    /// Cited evidence shows that the system still works.
    Holds,
    Clash,
    /// Nobody could tell. It is never read as "holds".
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SystemResult {
    /// The name that the plan uses.
    pub system: String,
    pub outcome: Option<SystemOutcome>,
    /// What was seen. An unknown says here why nobody could tell.
    pub because: Claim,
}

/// The fix, looked at from every other system that the plan names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SystemCheck {
    /// The digest of the fix record that was looked at.
    pub fix: String,
    pub results: Vec<SystemResult>,
}

impl SystemCheck {
    /// The systems with this outcome.
    pub fn with(&self, outcome: SystemOutcome) -> impl Iterator<Item = &SystemResult> {
        let wanted = Some(outcome);
        self.results.iter().filter(move |r| r.outcome == wanted)
    }

    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        let fix = earlier.fix().map(crate::steps::sha256_of_fix);
        let same = fix.as_ref() == Some(&self.fix);
        gaps.need(same, "fix", "not the digest of the current fix");
        for system in earlier.statement().iter().flat_map(|s| &s.plan.systems) {
            let looked = self.results.iter().any(|r| r.system == *system);
            gaps.need(looked, format!("results[{system}]"), "nobody looked");
        }
        for (i, result) in self.results.iter().enumerate() {
            gaps.text(format!("results[{i}].system"), &result.system);
            let field = format!("results[{}]", result.system);
            let first = self.results[..i].iter().all(|r| r.system != result.system);
            gaps.need(first, field.as_str(), "listed twice");
            match result.outcome {
                None => gaps.need(false, field, "no outcome"),
                Some(SystemOutcome::Unknown) => {
                    let unknown = matches!(&result.because,
                        Claim::Unknown { reason } if !reason.trim().is_empty());
                    let why = "an unknown outcome gives its reason as an unknown claim";
                    gaps.need(unknown, field, why);
                }
                Some(_) => gaps.supported(field, &result.because),
            }
        }
    }
}
