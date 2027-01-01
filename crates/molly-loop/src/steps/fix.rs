use super::inventory::check_capture;
use super::{Earlier, Item, Statement};
use crate::actor::{Actor, Approval};
use crate::change::Source;
use crate::claim::Citation;
use crate::digest;
use crate::gaps::Gaps;
use crate::manifest::Capture;
use crate::repeat::Runs;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where the change went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// A branch of this run.
    Branch,
    /// Text for the author of the reviewed change. Their branch is not touched.
    Proposal,
}

/// One story, taken from failing to working.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FixedItem {
    pub story: String,
    /// The digest of the test that ran. It must be the locked one.
    pub test_sha256: String,
    pub runs: Runs,
    /// The same captures as in the inventory, made again.
    pub after: Vec<Capture>,
}

/// Something that had to go before the change could be right.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Removed {
    pub what: String,
    pub reason: String,
    pub citation: Option<Citation>,
    /// A protected test, public behavior or stored data also needs a person.
    pub protected: bool,
    pub approval: Option<Approval>,
}

impl Removed {
    /// What an approval of this removal covers.
    #[must_use]
    pub fn sha256(&self) -> String {
        digest::of(&(&self.what, &self.reason, &self.citation))
    }
}

/// The change, and the proof that each failing story now works.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Fix {
    pub delivery: Option<Delivery>,
    /// The change as a unified diff.
    pub diff: String,
    pub files: Vec<String>,
    pub lines_added: u32,
    pub author: Option<Actor>,
    /// The records and texts that the author was given.
    pub given: Vec<String>,
    pub removed: Vec<Removed>,
    pub items: Vec<FixedItem>,
    /// The runs of the case that worked before.
    pub control: Runs,
}

impl Fix {
    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        super::check_diff(&self.diff, &self.files, "diff", gaps);
        gaps.some("files", &self.files);
        gaps.need(self.author.is_some(), "author", "not given");
        self.check_delivery(gaps);
        if let Some(statement) = earlier.statement() {
            self.check_scope(statement, gaps);
        }
        for item in earlier.inventory().iter().flat_map(|i| &i.items) {
            self.check_item(item, gaps);
        }
        self.check_listed(earlier, gaps);
        let why = "the case that worked before does not pass every time";
        gaps.need(self.control.always_passed(), "control", why);
        for (i, removed) in self.removed.iter().enumerate() {
            let field = format!("removed[{i}]");
            gaps.text(format!("{field}.what"), &removed.what);
            gaps.text(format!("{field}.reason"), &removed.reason);
            gaps.citation(format!("{field}.citation"), removed.citation.as_ref());
            if removed.protected {
                let approval = removed.approval.as_ref();
                Approval::check(
                    approval,
                    &removed.sha256(),
                    &format!("{field}.approval"),
                    gaps,
                );
            }
        }
    }

    fn check_delivery(&self, gaps: &mut Gaps<'_>) {
        gaps.need(self.delivery.is_some(), "delivery", "not given");
        let review = gaps.context.change.arrival().source == Source::Review;
        let theirs = review && self.delivery == Some(Delivery::Branch);
        let why = "a review proposes a fix and never changes the author's branch";
        gaps.need(!theirs, "delivery", why);
    }

    /// The fix carries out the plan and may not widen it.
    fn check_scope(&self, statement: &Statement, gaps: &mut Gaps<'_>) {
        for file in &self.files {
            let planned = statement.plan.files.contains(file);
            gaps.need(planned, format!("files[{file}]"), "outside the plan");
        }
    }

    /// Each story of the inventory is listed once, and no other story is.
    fn check_listed(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        for (i, item) in self.items.iter().enumerate() {
            let field = format!("items[{}]", item.story);
            let first = self.items[..i].iter().all(|o| o.story != item.story);
            gaps.need(first, field.as_str(), "the story is listed twice");
            let inventory = earlier.inventory();
            let mut stories = inventory.iter().flat_map(|i| &i.items);
            let known = stories.any(|before| before.story == item.story);
            gaps.need(known, field, "the inventory has no such story");
        }
    }

    /// An item that already worked must still pass, with the same test.
    fn check_item(&self, before: &Item, gaps: &mut Gaps<'_>) {
        let field = format!("items[{}]", before.story);
        let edited = self.files.contains(&before.test.path);
        let why = "the change edits the locked test";
        gaps.need(!edited, format!("{field}.test"), why);
        let Some(item) = self.items.iter().find(|i| i.story == before.story) else {
            gaps.need(false, field, "the story was not run again");
            return;
        };
        let same = item.test_sha256 == before.test.sha256;
        let why = "not the test that the inventory locked";
        gaps.need(same, format!("{field}.test_sha256"), why);
        let runs = item.runs.always_passed() && item.runs.total() >= before.test.runs.total();
        let why = "does not pass as many times as the test ran before";
        gaps.need(runs, format!("{field}.runs"), why);
        for failing in &before.captures {
            let old = &failing.capture;
            let mut after = item.after.iter();
            let made = after.any(|new| new.case == old.case && new.kind == old.kind);
            let place = format!("{field}.after[{}]", old.case);
            gaps.need(made, place, "has no capture beside the one from before");
        }
        for (i, capture) in item.after.iter().enumerate() {
            check_capture(capture, &format!("{field}.after[{i}]"), gaps);
        }
    }
}
