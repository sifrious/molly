use crate::claim::Claim;
use crate::gaps::Gaps;
use crate::search::Absence;
use crate::triage::{Related, Triage};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The claim that there is a problem. The evidence step can prove it wrong.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Hypothesis {
    pub triage: Triage,
    /// Why the code should change.
    pub motive: Claim,
    /// Runtime facts that could cause or hide the problem.
    pub environment: Vec<String>,
    /// Places where the framework lets the change go. The statement step chooses one.
    pub seam_options: Vec<String>,
    /// Patterns that could fit. "None needed" is the usual answer.
    pub pattern_options: Vec<String>,
    /// Other runs or open changes that touch the same files.
    pub overlap: Related,
    /// Needed when functionality seems to be missing.
    pub absence: Option<Absence>,
}

impl Hypothesis {
    pub(super) fn check(&self, gaps: &mut Gaps<'_>) {
        let triage = &self.triage;
        triage.check("triage", gaps);
        for (field, claim) in [
            ("actor", &triage.actor),
            ("motion", &triage.motion),
            ("expected", &triage.expected),
            ("observed", &triage.observed),
            ("motive", &self.motive),
        ] {
            gaps.given(field, claim);
        }
        let why = "the expected result is only proposed: nobody with authority stands behind it";
        gaps.need(triage.authority.is_some(), "authority", why);
        match &self.absence {
            Some(absence) => absence.check("absence", gaps),
            None => gaps.given("location", &triage.location),
        }
        gaps.some("environment", &self.environment);
        triage.history.check("history", gaps);
        self.overlap.check("overlap", gaps);
    }
}
