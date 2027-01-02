use super::{Earlier, Story};
use crate::actor::Actor;
use crate::claim::{Claim, is_repo_path};
use crate::digest::is_sha256;
use crate::gaps::Gaps;
use crate::manifest::{Capture, CaptureKind};
use crate::repeat::Runs;
use crate::search::Search;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An automated check, locked by the digest of its file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LockedTest {
    pub path: String,
    pub sha256: String,
    pub command: String,
    /// Words that the failure must show. A test that fails for another reason proves nothing.
    pub stated_reason: String,
    /// What the check printed.
    pub output: String,
    pub runs: Runs,
}

impl LockedTest {
    fn check_identity(&self, field: &str, gaps: &mut Gaps<'_>) {
        let path = is_repo_path(&self.path);
        gaps.need(
            path,
            format!("{field}.path"),
            "not a path in the repository",
        );
        let locked = is_sha256(&self.sha256);
        gaps.need(locked, format!("{field}.sha256"), "the test is not locked");
        gaps.text(format!("{field}.command"), &self.command);
    }

    pub(super) fn check_fails(&self, field: &str, gaps: &mut Gaps<'_>) {
        self.check_identity(field, gaps);
        gaps.need(
            self.runs.failed > 0,
            format!("{field}.runs"),
            "never failed",
        );
        gaps.text(format!("{field}.stated_reason"), &self.stated_reason);
        let same = self.output.contains(self.stated_reason.trim());
        let why = "failed for a different reason than the one stated";
        gaps.need(same, format!("{field}.output"), why);
    }

    fn check_passes(&self, field: &str, gaps: &mut Gaps<'_>) {
        self.check_identity(field, gaps);
        let passed = self.runs.always_passed();
        gaps.need(passed, format!("{field}.runs"), "did not pass every time");
    }
}

/// A capture that shows a story failing, or already working.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Failing {
    pub capture: Capture,
    /// Who looked, and confirmed that it shows the stated result.
    pub confirmed_by: Option<Actor>,
}

/// One story from the statement, with its test written first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Item {
    pub story: String,
    /// `true` when the story works before anything changes.
    pub already_works: bool,
    pub test: LockedTest,
    /// The screenshot, and any other evidence.
    pub captures: Vec<Failing>,
}

/// Every story of the statement with a failing test, or marked as already working.
///
/// A failing item is the result of this step. It does not count as a failure of the run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Inventory {
    pub items: Vec<Item>,
    /// Who calls the code, and what already does part of the job.
    pub callers: Vec<Claim>,
    pub searches: Vec<Search>,
    /// Checks outside this change that fail before it.
    pub already_failing: Vec<String>,
}

impl Inventory {
    /// The items that the fix has to turn from failing to working.
    pub fn failing(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| !item.already_works)
    }

    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        let stories = earlier.statement().map_or(&[][..], |s| &s.stories);
        for story in stories {
            let count = self.items.iter().filter(|i| i.story == story.id).count();
            let field = format!("items[{}]", story.id);
            gaps.need(count > 0, field.as_str(), "the story has no test");
            gaps.need(count < 2, field.as_str(), "the story is listed twice");
        }
        let why = "the problem was reproduced, so at least one story fails";
        gaps.need(self.failing().next().is_some(), "items", why);
        let captures = self.items.iter().flat_map(|item| &item.captures);
        for case in earlier.statement().iter().flat_map(|s| &s.after) {
            let shown = captures.clone().any(|c| c.capture.case == case.case);
            let field = format!("captures[{}]", case.case);
            gaps.need(
                shown,
                field,
                "the statement compares it, and nothing shows it",
            );
        }
        for item in &self.items {
            let field = format!("items[{}]", item.story);
            match stories.iter().find(|story| story.id == item.story) {
                None => gaps.need(false, field, "the statement has no such story"),
                Some(story) => item.check(story, &field, gaps),
            }
        }
        for (i, claim) in self.callers.iter().enumerate() {
            gaps.given(format!("callers[{i}]"), claim);
        }
        for (i, search) in self.searches.iter().enumerate() {
            search.check(&format!("searches[{i}]"), gaps);
        }
    }
}

impl Item {
    fn check(&self, story: &Story, field: &str, gaps: &mut Gaps<'_>) {
        if self.already_works {
            self.test.check_passes(&format!("{field}.test"), gaps);
        } else {
            self.test.check_fails(&format!("{field}.test"), gaps);
        }
        let screenshot = Some(CaptureKind::Screenshot);
        let shown = self.captures.iter().any(|c| c.capture.kind == screenshot);
        let why = "the story shows on a screen and has no screenshot";
        gaps.need(shown || !story.on_screen, format!("{field}.captures"), why);
        for (i, failing) in self.captures.iter().enumerate() {
            let place = format!("{field}.captures[{i}]");
            check_capture(&failing.capture, &place, gaps);
            let seen = failing.confirmed_by.is_some();
            let why = "nobody confirmed what it shows";
            gaps.need(seen, format!("{place}.confirmed_by"), why);
        }
    }
}

pub(super) fn check_capture(capture: &Capture, field: &str, gaps: &mut Gaps<'_>) {
    gaps.text(format!("{field}.case"), &capture.case);
    gaps.need(capture.kind.is_some(), format!("{field}.kind"), "not given");
    gaps.text(format!("{field}.description"), &capture.description);
    let path = is_repo_path(&capture.path);
    gaps.need(path, format!("{field}.path"), "not a relative path");
    let locked = is_sha256(&capture.sha256);
    gaps.need(locked, format!("{field}.sha256"), "not a digest");
    let checked = capture.checked_for_secrets;
    let why = "not checked for personal data and secrets";
    gaps.need(checked, format!("{field}.checked_for_secrets"), why);
}
