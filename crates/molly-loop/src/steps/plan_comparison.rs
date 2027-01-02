use super::{Earlier, SystemOutcome};
use crate::claim::Claim;
use crate::gaps::Gaps;
use crate::repeat::Runs;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One part of the plan beside what came of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Resolution {
    pub planned: String,
    pub observed: Claim,
    /// Whether the result follows the plan.
    pub follows: bool,
    /// Why a difference is accepted.
    pub accepted_because: Option<String>,
}

/// A clash with another system, and the fix made for it in this step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Clash {
    pub system: String,
    pub cause: Claim,
    pub fix: String,
    pub diff: String,
    pub files: Vec<String>,
}

/// A system whose outcome nobody could tell, and what happens with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OpenSystem {
    pub system: String,
    pub next: String,
}

/// A locked test, run again after the clashes were fixed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Recheck {
    pub story: String,
    pub test_sha256: String,
    pub runs: Runs,
}

/// The plan beside what the system check found, with every clash fixed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PlanComparison {
    pub resolutions: Vec<Resolution>,
    pub clashes: Vec<Clash>,
    pub open: Vec<OpenSystem>,
    /// Needed when a clash was fixed.
    pub rechecks: Vec<Recheck>,
}

impl PlanComparison {
    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        gaps.some("resolutions", &self.resolutions);
        for (i, part) in self.resolutions.iter().enumerate() {
            let field = format!("resolutions[{i}]");
            gaps.text(format!("{field}.planned"), &part.planned);
            gaps.supported(format!("{field}.observed"), &part.observed);
            let reason = part.accepted_because.as_ref();
            let accepted = part.follows || reason.is_some_and(|r| !r.trim().is_empty());
            let why = "differs from the plan and nobody accepted the difference";
            gaps.need(accepted, field, why);
        }
        if let Some(found) = earlier.system_check() {
            for result in found.with(SystemOutcome::Clash) {
                let named = self.clashes.iter().any(|c| c.system == result.system);
                let field = format!("clashes[{}]", result.system);
                gaps.need(named, field, "the clash has no fix");
            }
            for result in found.with(SystemOutcome::Unknown) {
                let mut open = self.open.iter();
                let named = open.any(|o| o.system == result.system && !o.next.trim().is_empty());
                let field = format!("open[{}]", result.system);
                gaps.need(named, field, "nobody said what happens with it");
            }
        }
        for clash in &self.clashes {
            clash.check(earlier, gaps);
        }
        if !self.clashes.is_empty() {
            self.check_rechecks(earlier, gaps);
        }
    }

    /// A fix for a clash can break what worked, so every locked test runs again.
    fn check_rechecks(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        for item in earlier.inventory().iter().flat_map(|i| &i.items) {
            let field = format!("rechecks[{}]", item.story);
            let mut rechecks = self.rechecks.iter();
            let recheck = rechecks.find(|r| r.story == item.story);
            let same = recheck.is_some_and(|r| r.test_sha256 == item.test.sha256);
            let why = "the locked test was not run after the clash was fixed";
            gaps.need(same, field.as_str(), why);
            let passed = recheck.is_none_or(|r| r.runs.always_passed());
            gaps.need(passed, field, "does not pass every time");
        }
    }
}

impl Clash {
    fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        let field = format!("clashes[{}]", self.system);
        gaps.supported(format!("{field}.cause"), &self.cause);
        gaps.text(format!("{field}.fix"), &self.fix);
        super::check_diff(&self.diff, &self.files, &format!("{field}.diff"), gaps);
        gaps.some(format!("{field}.files"), &self.files);
        let planned = earlier.statement().map_or(&[][..], |s| &s.plan.files);
        for file in &self.files {
            let why = "outside the plan, so the statement has to change first";
            let inside = planned.contains(file);
            gaps.need(inside, format!("{field}.files[{file}]"), why);
        }
        for item in earlier.inventory().iter().flat_map(|i| &i.items) {
            let edited = self.files.contains(&item.test.path);
            let why = "the change edits a locked test";
            gaps.need(!edited, format!("{field}.files"), why);
        }
    }
}
