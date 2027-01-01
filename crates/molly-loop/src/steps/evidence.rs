use super::{Earlier, LockedTest};
use crate::claim::{Citation, Claim};
use crate::gaps::Gaps;
use crate::manifest::Manifest;
use crate::repeat::{ConditionMap, Runs};
use crate::search::{Absence, Existence};
use crate::triage::Authority;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What the test of the hypothesis showed. Each outcome has its own next move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The observed result contradicts an expectation that has authority.
    Reproduced,
    /// It did not happen in the environments that were tried.
    NotReproduced,
    /// The behavior is right and the expectation was not.
    ExpectationWrong,
    /// The functionality that seemed to be missing was found.
    AlreadyExists,
}

/// What happened when the hypothesis was tested.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Evidence {
    pub outcome: Option<Outcome>,
    /// The smallest reproduction, saved as a check that fails.
    pub reproduction: Option<LockedTest>,
    /// The same check on the case that works.
    pub control: Runs,
    /// When the problem happens, when it does not, and the edges.
    pub conditions: ConditionMap,
    /// The captures made before anybody changed code, and the environment they were made in.
    pub before: Manifest,
    /// For `not_reproduced`: every environment and case that was tried.
    pub tried: Vec<String>,
    /// For `expectation_wrong`: the corrected expectation, and who says so.
    pub corrected: Claim,
    pub corrected_by: Option<Authority>,
    /// For `already_exists`: where it is.
    pub found_at: Option<Citation>,
    /// The search record, when functionality seemed to be missing.
    pub absence: Option<Absence>,
}

impl Evidence {
    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        match self.outcome {
            None => gaps.need(false, "outcome", "not given"),
            Some(Outcome::Reproduced) => self.check_reproduced(earlier, gaps),
            Some(Outcome::NotReproduced) => gaps.some("tried", &self.tried),
            Some(Outcome::ExpectationWrong) => {
                gaps.given("corrected", &self.corrected);
                let why = "nobody with authority corrected the expectation";
                match &self.corrected_by {
                    None => gaps.need(false, "corrected_by", why),
                    Some(authority) => authority.check("corrected_by", gaps),
                }
            }
            Some(Outcome::AlreadyExists) => gaps.citation("found_at", self.found_at.as_ref()),
        }
    }

    fn check_reproduced(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        match &self.reproduction {
            None => gaps.need(false, "reproduction", "not given"),
            Some(test) => test.check_fails("reproduction", gaps),
        }
        let why = "the case that works did not pass every time";
        gaps.need(self.control.always_passed(), "control", why);
        self.conditions.check("conditions", gaps);
        self.before.check("before", gaps);
        let searched = earlier.hypothesis().is_some_and(|h| h.absence.is_some());
        if searched || self.absence.is_some() {
            let absent = self.absence.as_ref();
            let missing = absent.is_some_and(Absence::allows_new_code);
            let answer = absent.map_or(Existence::Unknown, Absence::existence);
            let why = format!("the searches answer {answer:?}, so nothing shows a gap to fill");
            gaps.need(missing, "absence", why);
        }
        if let Some(absence) = &self.absence {
            absence.check("absence", gaps);
        }
    }
}
