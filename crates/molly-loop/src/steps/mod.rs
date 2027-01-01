//! What each step hands over, and what the step that receives it checks.

mod drafts;
mod evidence;
mod fix;
mod follow_up;
mod hypothesis;
mod inventory;
mod maintain;
mod plan_comparison;
mod statement;
mod system_check;

pub use drafts::{Draft, DraftKind, Drafts, Location, Publish, Published, Receipt};
pub use evidence::{Evidence, Outcome};
pub use fix::{Delivery, Fix, FixedItem, Removed};
pub use follow_up::{Decision, FollowUp, Followed, Limits, OpenedRun, WorkKind};
pub use hypothesis::Hypothesis;
pub use inventory::{Failing, Inventory, Item, LockedTest};
pub use maintain::{
    Compare, Crawl, Difference, Flag, Monitor, Parity, Platform, Target, Tracked, Tracking, Visit,
};
pub use plan_comparison::{Clash, OpenSystem, PlanComparison, Recheck, Resolution};
pub use statement::{AfterCase, Plan, RejectedPlan, Statement, Story, Undo};
pub use system_check::{SystemCheck, SystemOutcome, SystemResult};

use crate::digest;
use crate::gaps::Gaps;
use crate::step::Step;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The record of one step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum Record {
    Hypothesis(Box<Hypothesis>),
    Evidence(Box<Evidence>),
    Statement(Box<Statement>),
    Inventory(Inventory),
    Fix(Fix),
    SystemCheck(SystemCheck),
    PlanComparison(PlanComparison),
    Drafts(Drafts),
    Publish(Publish),
    Monitor(Box<Monitor>),
    Compare(Compare),
    FollowUp(FollowUp),
}

/// The current records of the steps before the one that is checked.
#[derive(Debug, Default)]
pub struct Earlier<'a>(BTreeMap<Step, &'a Record>);

macro_rules! earlier {
    ($($name:ident: $variant:ident),*) => {
        $(#[must_use]
        pub fn $name(&self) -> Option<&'a $variant> {
            match self.0.get(&Step::$variant) {
                Some(Record::$variant(record)) => Some(record),
                _ => None,
            }
        })*
    };
}

impl<'a> Earlier<'a> {
    pub fn insert(&mut self, record: &'a Record) {
        self.0.insert(record.step(), record);
    }

    earlier!(
        hypothesis: Hypothesis, evidence: Evidence, statement: Statement, inventory: Inventory,
        fix: Fix, system_check: SystemCheck, plan_comparison: PlanComparison, drafts: Drafts,
        publish: Publish, monitor: Monitor, compare: Compare
    );
}

impl Record {
    #[must_use]
    pub fn step(&self) -> Step {
        match self {
            Self::Hypothesis(_) => Step::Hypothesis,
            Self::Evidence(_) => Step::Evidence,
            Self::Statement(_) => Step::Statement,
            Self::Inventory(_) => Step::Inventory,
            Self::Fix(_) => Step::Fix,
            Self::SystemCheck(_) => Step::SystemCheck,
            Self::PlanComparison(_) => Step::PlanComparison,
            Self::Drafts(_) => Step::Drafts,
            Self::Publish(_) => Step::Publish,
            Self::Monitor(_) => Step::Monitor,
            Self::Compare(_) => Step::Compare,
            Self::FollowUp(_) => Step::FollowUp,
        }
    }

    /// The digest that messages use to name this record.
    #[must_use]
    pub fn sha256(&self) -> String {
        digest::of(self)
    }

    /// Lists everything that the receiving step would have to ask for.
    pub fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        match self {
            Self::Hypothesis(record) => record.check(gaps),
            Self::Evidence(record) => record.check(earlier, gaps),
            Self::Statement(record) => record.check(earlier, gaps),
            Self::Inventory(record) => record.check(earlier, gaps),
            Self::Fix(record) => record.check(earlier, gaps),
            Self::SystemCheck(record) => record.check(earlier, gaps),
            Self::PlanComparison(record) => record.check(earlier, gaps),
            Self::Drafts(record) => record.check(gaps),
            Self::Publish(record) => record.check(earlier, gaps),
            Self::Monitor(record) => record.check(gaps),
            Self::Compare(record) => record.check(earlier, gaps),
            Self::FollowUp(record) => record.check(earlier, gaps),
        }
    }
}

/// Checks that the listed files are exactly the ones that a Git diff changes.
fn check_diff(diff: &str, files: &[String], field: &str, gaps: &mut Gaps<'_>) {
    let headers = diff
        .lines()
        .filter_map(|line| line.strip_prefix("diff --git a/"));
    let names = headers.flat_map(|names| names.split(" b/"));
    let changed: Vec<&str> = names.map(str::trim).collect();
    gaps.need(!changed.is_empty(), field, "has no `diff --git` header");
    let listed = |path: &&str| files.iter().any(|file| file == path);
    let why = "changes a file that is not listed";
    gaps.need(changed.iter().all(listed), field, why);
    let in_diff = |file: &String| changed.contains(&file.as_str());
    let why = "does not change every listed file";
    gaps.need(files.iter().all(in_diff), field, why);
}

/// The digest of a fix, as [`Record::sha256`] gives it.
fn sha256_of_fix(fix: &Fix) -> String {
    Record::Fix(fix.clone()).sha256()
}
