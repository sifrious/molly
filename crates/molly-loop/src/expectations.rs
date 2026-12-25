//! Expectations, the user stories under them, and the program that keeps both current.
//!
//! Tests attach to stories. Citations, history and the assessment attach to the expectation.

use crate::actor::Actor;
use crate::claim::{Citation, Claim, CurrentText, is_repo_path};
use crate::digest::{is_commit, is_sha256};
use crate::gaps::Gaps;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const OTHER_ID: &str = "differs from the id it is stored under";

/// What the stories of an expectation add up to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assessment {
    /// Every story is verified.
    Supported,
    /// At least one story fails.
    Contradicted,
    #[default]
    Unknown,
}

/// Whether a check saw the result of a story.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The check saw the result, and has been seen to fail when the behavior is wrong.
    Verified,
    /// The check ran and saw something else.
    Fails,
    /// No check exists, it did not run, or the code changed since.
    #[default]
    NotVerified,
}

/// Whether somebody promised the expectation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Proposed,
    Obligation,
}

/// How one test checks a story.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TestPlan {
    pub set_up: String,
    pub action: String,
    pub see: String,
    pub must_not_happen: String,
    /// Something nearby that works, which the same test sees working.
    pub control: String,
    /// How to break the behavior so that the check fails.
    pub break_by: String,
    /// A feature, browser or device test, a worker run, or a person who performs the plan.
    pub level: String,
    /// Whether somebody broke the behavior and saw the check fail.
    pub seen_to_fail: bool,
}

/// One actor, place, trigger, condition and observable result. If a change to one of them
/// changes the result, it is a different story.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Story {
    pub id: String,
    /// The id of the actor.
    pub actor: String,
    pub place: String,
    pub trigger: String,
    pub condition: String,
    pub result: String,
    /// What must not happen, or who is refused.
    pub boundary: String,
    /// Why the actor needs it. Unknown when nobody has said.
    pub motive: Claim,
    /// The ids of the expectations that the story supports.
    pub expectations: BTreeSet<String>,
    /// The test plans, by the name of the test.
    pub tests: BTreeMap<String, TestPlan>,
    /// The last result that was written down. [`Story::shown`] says what it is worth.
    pub status: Status,
}

/// Code that an expectation depends on, with the digest it had at the last assessment.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CitedCode {
    pub path: String,
    pub symbol: String,
    pub sha256: String,
}

/// One earlier assessment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Assessed {
    pub assessment: Assessment,
    pub commit: String,
    /// The ids of the stories that were assessed.
    pub stories: BTreeSet<String>,
}

/// What a group of user stories adds up to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Expectation {
    pub id: String,
    pub text: String,
    /// The person who confirmed the expectation. See [`Expectation::standing`].
    pub confirmed_by: Option<Actor>,
    /// What says that the expected result is right.
    pub oracle: Vec<Citation>,
    pub participants: BTreeSet<String>,
    pub code: BTreeSet<CitedCode>,
    pub stories: BTreeSet<String>,
    /// Every assessment, oldest first.
    pub history: Vec<Assessed>,
    /// The last recorded assessment. [`ExpectationStore::assess`] never reads it.
    pub assessment: Assessment,
    pub assessed_at: Option<String>,
}

/// Why an expectation needs a recheck. Code is named by its path and symbol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "what", rename_all = "snake_case")]
pub enum Reason {
    CodeChanged(String),
    CodeGone(String),
    /// Nobody gave the current digest of the code.
    Unchecked(String),
    /// The test of a linked story was renamed or removed.
    TestMissing(String),
    /// The story was not part of the last assessment.
    StoryAdded(String),
}

/// An expectation that needs a recheck, with every reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recheck {
    pub expectation: String,
    pub reasons: Vec<Reason>,
}

/// One thing that an actor does, taken from a story.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ability {
    pub story: String,
    pub place: String,
    pub trigger: String,
    pub result: String,
    pub status: Status,
}

/// The expectations and stories of a project, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExpectationStore {
    pub stories: BTreeMap<String, Story>,
    pub expectations: BTreeMap<String, Expectation>,
}

impl TestPlan {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.set_up"), &self.set_up);
        gaps.text(format!("{field}.action"), &self.action);
        gaps.text(format!("{field}.see"), &self.see);
        gaps.text(format!("{field}.must_not_happen"), &self.must_not_happen);
        gaps.text(format!("{field}.control"), &self.control);
        gaps.text(format!("{field}.break_by"), &self.break_by);
        gaps.text(format!("{field}.level"), &self.level);
    }
}

impl Story {
    /// The status that the test plans allow. A story written down as verified counts only
    /// when it has a test and each of its tests has been seen to fail.
    #[must_use]
    pub fn shown(&self) -> Status {
        let proven = !self.tests.is_empty() && self.tests.values().all(|test| test.seen_to_fail);
        match self.status {
            Status::Verified if !proven => Status::NotVerified,
            status => status,
        }
    }

    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.id"), &self.id);
        gaps.text(format!("{field}.actor"), &self.actor);
        gaps.text(format!("{field}.place"), &self.place);
        gaps.text(format!("{field}.trigger"), &self.trigger);
        gaps.text(format!("{field}.condition"), &self.condition);
        gaps.text(format!("{field}.result"), &self.result);
        gaps.text(format!("{field}.boundary"), &self.boundary);
        gaps.honest(format!("{field}.motive"), &self.motive);
        let holds = !self.expectations.is_empty();
        gaps.need(holds, format!("{field}.expectations"), "nothing listed");
        for (name, test) in &self.tests {
            gaps.text(format!("{field}.tests"), name);
            test.check(&format!("{field}.tests[{name}]"), gaps);
        }
        let why = "verified needs a test, and every test must have been seen to fail";
        gaps.need(self.shown() == self.status, format!("{field}.status"), why);
    }
}

impl CitedCode {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        let holds = is_repo_path(&self.path);
        gaps.need(holds, format!("{field}.path"), "not a repository path");
        gaps.text(format!("{field}.symbol"), &self.symbol);
        let holds = is_sha256(&self.sha256);
        gaps.need(holds, format!("{field}.sha256"), "not a SHA-256");
    }

    /// Why the code needs a recheck, or `None` when it is as it was.
    fn compare(&self, current: &[CurrentText]) -> Option<Reason> {
        let mut now = current.iter();
        let now = now.find(|text| text.path == self.path && text.symbol == self.symbol);
        let cited = format!("{} {}", self.path, self.symbol);
        match now.map(|text| text.sha256.as_ref()) {
            None => Some(Reason::Unchecked(cited)),
            Some(None) => Some(Reason::CodeGone(cited)),
            Some(Some(sha256)) if *sha256 == self.sha256 => None,
            Some(Some(_)) => Some(Reason::CodeChanged(cited)),
        }
    }
}

impl Expectation {
    /// An expectation is a proposal until a named person confirms it.
    #[must_use]
    pub fn standing(&self) -> Standing {
        match &self.confirmed_by {
            Some(actor) if actor.is_person() => Standing::Obligation,
            _ => Standing::Proposed,
        }
    }

    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.id"), &self.id);
        gaps.text(format!("{field}.text"), &self.text);
        let confirmed = self.confirmed_by.is_none() || self.standing() == Standing::Obligation;
        gaps.need(confirmed, format!("{field}.confirmed_by"), "not a person");
        for (i, citation) in self.oracle.iter().enumerate() {
            gaps.citation(format!("{field}.oracle[{i}]"), Some(citation));
            let why = "the code is not the authority for its own behavior";
            gaps.need(!self.cites(citation), format!("{field}.oracle[{i}]"), why);
        }
        let holds = !self.participants.is_empty();
        gaps.need(holds, format!("{field}.participants"), "nothing listed");
        for (i, code) in self.code.iter().enumerate() {
            code.check(&format!("{field}.code[{i}]"), gaps);
        }
        let holds = !self.stories.is_empty();
        gaps.need(holds, format!("{field}.stories"), "nothing listed");
        for (i, past) in self.history.iter().enumerate() {
            let place = format!("{field}.history[{i}].commit");
            gaps.need(is_commit(&past.commit), place, "not a full commit id");
        }
        let last = self.history.last();
        let last = last.map(|past| (past.assessment, Some(&past.commit)));
        let same = last.unwrap_or_default() == (self.assessment, self.assessed_at.as_ref());
        let why = "differs from the last entry of the history";
        gaps.need(same, format!("{field}.assessment"), why);
    }

    fn cites(&self, citation: &Citation) -> bool {
        self.code.iter().any(|code| {
            matches!(citation, Citation::Text { path, symbol, .. }
                if *path == code.path && *symbol == code.symbol)
        })
    }
}

impl ExpectationStore {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        for (id, story) in &self.stories {
            let place = format!("{field}.stories[{id}]");
            story.check(&place, gaps);
            gaps.need(story.id == *id, format!("{place}.id"), OTHER_ID);
            for other in &story.expectations {
                let found = self.expectations.get(other);
                let linked = found.is_some_and(|e| e.stories.contains(id));
                let why = format!("{other} does not list this story");
                gaps.need(linked, format!("{place}.expectations"), why);
            }
        }
        for (id, expectation) in &self.expectations {
            let place = format!("{field}.expectations[{id}]");
            expectation.check(&place, gaps);
            gaps.need(expectation.id == *id, format!("{place}.id"), OTHER_ID);
            for other in &expectation.stories {
                let found = self.stories.get(other);
                let linked = found.is_some_and(|s| s.expectations.contains(id));
                let why = format!("{other} does not name this expectation");
                gaps.need(linked, format!("{place}.stories"), why);
            }
        }
    }

    /// The stories linked from either side, so that a link missing on one side hides nothing.
    fn linked(&self, id: &str, expectation: &Expectation) -> BTreeSet<String> {
        let naming = self.stories.iter();
        let naming = naming.filter(|(_, story)| story.expectations.contains(id));
        let naming = naming.map(|(story, _)| story.clone());
        expectation.stories.iter().cloned().chain(naming).collect()
    }

    /// Works out the assessment from the stories. `None` means there is no such expectation.
    ///
    /// The answer rests on the stored statuses. Ask [`Self::needs_recheck`] whether the code
    /// or the tests changed since.
    #[must_use]
    pub fn assess(&self, id: &str) -> Option<Assessment> {
        let stories = self.linked(id, self.expectations.get(id)?);
        let shown = |id| self.stories.get(id).map(Story::shown).unwrap_or_default();
        let shown: Vec<Status> = stories.iter().map(shown).collect();
        Some(if shown.contains(&Status::Fails) {
            Assessment::Contradicted
        } else if !shown.is_empty() && shown.iter().all(|status| *status == Status::Verified) {
            Assessment::Supported
        } else {
            Assessment::Unknown
        })
    }

    /// Records the assessment at this commit, after the linked tests ran and the caller
    /// updated the statuses and the digests of the cited code.
    pub fn record_assessment(&mut self, id: &str, commit: &str) -> Option<Assessment> {
        let assessment = self.assess(id)?;
        let stories = self.linked(id, self.expectations.get(id)?);
        let expectation = self.expectations.get_mut(id)?;
        expectation.assessment = assessment;
        expectation.assessed_at = Some(commit.to_owned());
        expectation.history.push(Assessed {
            assessment,
            commit: commit.to_owned(),
            stories,
        });
        Some(assessment)
    }

    /// The expectations whose code, tests or stories changed since the last assessment.
    /// `tests` holds the name of every test that exists now.
    #[must_use]
    pub fn needs_recheck(&self, current: &[CurrentText], tests: &[String]) -> Vec<Recheck> {
        let mut found = Vec::new();
        for (id, expectation) in &self.expectations {
            let code = expectation.code.iter();
            let mut reasons: Vec<Reason> = code.filter_map(|code| code.compare(current)).collect();
            reasons.extend(self.story_reasons(id, expectation, tests));
            let expectation = id.clone();
            found.push(Recheck {
                expectation,
                reasons,
            });
        }
        found.retain(|recheck| !recheck.reasons.is_empty());
        found
    }

    fn story_reasons(&self, id: &str, expectation: &Expectation, tests: &[String]) -> Vec<Reason> {
        let mut reasons = Vec::new();
        for story in self.linked(id, expectation) {
            let plans = self.stories.get(&story).map(|found| &found.tests);
            let names = plans.into_iter().flat_map(BTreeMap::keys);
            let gone = names.filter(|name| !tests.contains(name));
            reasons.extend(gone.cloned().map(Reason::TestMissing));
            let last = expectation.history.last();
            if !last.is_some_and(|past| past.stories.contains(&story)) {
                reasons.push(Reason::StoryAdded(story));
            }
        }
        reasons
    }

    /// What each actor does, where, and whether a check saw it, by the id of the actor.
    #[must_use]
    pub fn can_do(&self) -> BTreeMap<String, Vec<Ability>> {
        let mut actors: BTreeMap<String, Vec<Ability>> = BTreeMap::new();
        for (id, story) in &self.stories {
            let abilities = actors.entry(story.actor.clone()).or_default();
            abilities.push(Ability {
                story: id.clone(),
                place: story.place.clone(),
                trigger: story.trigger.clone(),
                result: story.result.clone(),
                status: story.shown(),
            });
        }
        actors
    }
}
