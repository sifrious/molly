use super::Earlier;
use crate::claim::{Citation, Claim, Unusable, is_repo_path};
use crate::gaps::Gaps;
use crate::insight::Insight;
use crate::plan_review::PlanReview;
use crate::watch::Signals;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One result that one actor should see.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Story {
    pub id: String,
    /// The expectation that the story belongs to.
    pub expectation: String,
    pub text: String,
    /// Whether the result shows on a page or device screen, so that a screenshot is needed.
    pub on_screen: bool,
}

/// How to undo the change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Undo {
    pub how: String,
    /// What cannot be undone. A person agrees to it before the plan is handed over.
    pub permanent: Vec<String>,
    pub agreed_by: Option<crate::actor::Actor>,
}

/// The plan that the statement recommends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Plan {
    pub id: String,
    pub change: String,
    /// The only files that the change may touch.
    pub files: Vec<String>,
    pub seam: String,
    pub pattern: String,
    /// The most source lines that the change may add.
    pub lines_added: u32,
    /// New classes, interfaces, settings, tables and dependencies, each with an owner as
    /// `name: owner`. The usual answer is none.
    pub new_names: Vec<String>,
    /// The other systems that the change could disturb.
    pub systems: Vec<String>,
    pub risk: String,
    pub undo: Undo,
    /// The complexity review of this plan, made before any code is written.
    pub review: PlanReview,
}

/// What a capture must show once the change works.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AfterCase {
    pub case: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RejectedPlan {
    pub plan: String,
    pub reason: String,
}

/// One place where the framework lets the change go, with what a test of it needs to know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Seam {
    pub name: String,
    /// What the documentation shows, with a citation for each example. When there is none, an
    /// unknown claim says where somebody looked.
    pub documentation: Vec<Claim>,
    /// Patterns in the code that fit this seam.
    pub patterns: Vec<String>,
    /// What to do, and what to avoid.
    pub advice: Vec<String>,
}

/// The problem in one reading, and the plan that solves it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Statement {
    pub actor: Claim,
    pub motion: Claim,
    pub condition: Claim,
    pub expected: Claim,
    pub observed: Claim,
    pub location: Claim,
    /// The check that could prove the statement wrong.
    pub disproved_by: String,
    pub stories: Vec<Story>,
    pub plan: Plan,
    pub rejected: Vec<RejectedPlan>,
    pub must_not_change: Vec<String>,
    pub after: Vec<AfterCase>,
    pub signals: Signals,
    pub findings: Vec<Claim>,
    pub insights: Vec<Insight>,
    /// Every seam that the change uses, so that the tests can be written from them. `None` when
    /// the caller does not record seams.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seams: Option<Vec<Seam>>,
}

impl Statement {
    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        for (field, claim) in [
            ("actor", &self.actor),
            ("motion", &self.motion),
            ("condition", &self.condition),
            ("observed", &self.observed),
            ("location", &self.location),
        ] {
            gaps.supported(field, claim);
            one_reading(field, claim, gaps);
        }
        self.check_expected(earlier, gaps);
        let placed = self.location.citations().iter().any(|c| c.path().is_some());
        gaps.need(placed, "location", "names no path in the repository");
        gaps.text("disproved_by", &self.disproved_by);
        self.check_stories(gaps);
        self.check_plan(gaps);
        gaps.some("must_not_change", &self.must_not_change);
        for (i, kept) in self.must_not_change.iter().enumerate() {
            gaps.text(format!("must_not_change[{i}]"), kept);
        }
        for (i, finding) in self.findings.iter().enumerate() {
            gaps.supported(format!("findings[{i}]"), finding);
        }
        for (i, insight) in self.insights.iter().enumerate() {
            insight.check(&format!("insights[{i}]"), gaps);
        }
        self.check_seams(gaps);
        gaps.some("after", &self.after);
        for (i, case) in self.after.iter().enumerate() {
            gaps.text(format!("after[{i}].case"), &case.case);
            gaps.text(format!("after[{i}].before"), &case.before);
            gaps.text(format!("after[{i}].after"), &case.after);
        }
        self.signals.check("signals", gaps);
    }

    fn check_seams(&self, gaps: &mut Gaps<'_>) {
        let Some(seams) = &self.seams else {
            return;
        };
        gaps.some("seams", seams);
        for (i, seam) in seams.iter().enumerate() {
            gaps.text(format!("seams[{i}].name"), &seam.name);
            gaps.some(format!("seams[{i}].documentation"), &seam.documentation);
            for (j, claim) in seam.documentation.iter().enumerate() {
                let field = format!("seams[{i}].documentation[{j}]");
                match claim {
                    Claim::Unknown { reason } => gaps.text(field, reason),
                    _ => gaps.supported(field, claim),
                }
            }
        }
    }

    /// A person or a ticket can stand behind the expected result without a cited text.
    fn check_expected(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        one_reading("expected", &self.expected, gaps);
        let authorized = earlier
            .hypothesis()
            .is_some_and(|h| h.triage.authority.is_some());
        match self.expected.supports(gaps.context) {
            Err(Unusable::NoCitation) if authorized => {}
            _ => gaps.supported("expected", &self.expected),
        }
    }

    fn check_stories(&self, gaps: &mut Gaps<'_>) {
        gaps.some("stories", &self.stories);
        for (i, story) in self.stories.iter().enumerate() {
            gaps.text(format!("stories[{i}].id"), &story.id);
            gaps.text(format!("stories[{i}].expectation"), &story.expectation);
            gaps.text(format!("stories[{i}].text"), &story.text);
            let first = self.stories[..i].iter().all(|other| other.id != story.id);
            gaps.need(first, format!("stories[{i}].id"), "used twice");
        }
    }

    fn check_plan(&self, gaps: &mut Gaps<'_>) {
        let plan = &self.plan;
        gaps.text("plan.id", &plan.id);
        gaps.text("plan.change", &plan.change);
        gaps.text("plan.risk", &plan.risk);
        gaps.text("plan.undo.how", &plan.undo.how);
        gaps.some("plan.files", &plan.files);
        for (i, file) in plan.files.iter().enumerate() {
            let why = "not a path in the repository";
            gaps.need(is_repo_path(file), format!("plan.files[{i}]"), why);
        }
        gaps.some("plan.systems", &plan.systems);
        for (i, name) in plan.new_names.iter().enumerate() {
            let owned = name
                .split_once(':')
                .is_some_and(|(n, owner)| !n.trim().is_empty() && !owner.trim().is_empty());
            gaps.need(owned, format!("plan.new_names[{i}]"), "has no owner");
        }
        let agreed = plan.undo.agreed_by.as_ref().is_some_and(|a| a.is_person());
        if !plan.undo.permanent.is_empty() && !agreed {
            gaps.person("plan.undo.agreed_by", "part of the change cannot be undone");
        }
        plan.review.check("plan.review", gaps);
        self.check_review(gaps);
    }

    /// The review names every new name, and only stories that the statement has.
    fn check_review(&self, gaps: &mut Gaps<'_>) {
        let parts = &self.plan.review.parts;
        for part in parts {
            let mut stories = self.stories.iter();
            let known = |story: &String| stories.any(|s| s.id == *story);
            let field = format!("plan.review.parts[{}].needed_by", part.name);
            let named = part.needed_by.as_ref().is_none_or(known);
            gaps.need(named, field, "the statement has no such story");
        }
        for name in &self.plan.new_names {
            let new = name.split(':').next().unwrap_or_default().trim();
            let reviewed = parts.iter().any(|part| part.name.contains(new));
            let field = format!("plan.review.parts[{new}]");
            gaps.need(reviewed, field, "the complexity review does not name it");
        }
    }

    /// The repository texts that the location names.
    #[must_use]
    pub fn located_at(&self) -> Vec<&Citation> {
        let citations = self.location.citations().iter();
        citations.filter(|c| c.path().is_some()).collect()
    }
}

/// A statement with an "or" in it has two readings.
fn one_reading(field: &str, claim: &Claim, gaps: &mut Gaps<'_>) {
    let text = claim.text().unwrap_or_default().to_lowercase();
    let mut words = text.split(|c: char| !c.is_alphanumeric());
    let why = "has two readings: it contains \"or\"";
    gaps.need(!words.any(|word| word == "or"), field, why);
}
