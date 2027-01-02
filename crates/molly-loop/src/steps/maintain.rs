//! The records of the monitor and compare steps.

use super::Earlier;
use crate::digest::is_sha256;
use crate::gaps::Gaps;
use crate::plan_review::PlanReview;
use crate::watch::Watch;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The most minutes between two crawls.
pub const LONGEST_PAUSE: u32 = 30;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Web,
    Ios,
    Android,
}

/// One page or view, as one seeded account sees it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub page: String,
    pub account: String,
    pub platform: Platform,
}

/// Whether the mobile app needs the change that a web page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Parity {
    NeedsUpdate,
    UpToDate,
    /// The page has no mobile view.
    NotOnMobile,
    Unknown,
}

/// Whether the analytics events of a page arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tracked {
    Complete,
    Missing,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tracking {
    pub event: String,
    pub tracked: Tracked,
}

/// One screenshot of a target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    pub target: Target,
    /// The digest of the screenshot.
    pub sha256: String,
    /// The digest of the screenshot before it. `None` on the first visit.
    #[serde(default)]
    pub previous_sha256: Option<String>,
    /// Asked of a web page that changed.
    #[serde(default)]
    pub parity: Option<Parity>,
    /// Asked of every page that changed.
    #[serde(default)]
    pub tracking: Vec<Tracking>,
}

impl Visit {
    /// Whether the page looks different from the visit before.
    #[must_use]
    pub fn changed(&self) -> bool {
        let previous = self.previous_sha256.as_ref();
        previous.is_some_and(|previous| *previous != self.sha256)
    }
}

/// One pass over every page and account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Crawl {
    pub at: String,
    pub visits: Vec<Visit>,
}

/// Something that a person should look at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Flag {
    /// The page looks different.
    Changed { target: Target },
    /// The mobile view may need the same change. `known` is false when nobody could tell.
    Parity { target: Target, known: bool },
    /// The event does not arrive, or nobody could tell.
    Tracking {
        target: Target,
        event: String,
        known: bool,
    },
    /// The crawl did not reach the page.
    NotVisited { target: Target },
}

/// The crawls that watch the result.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Monitor {
    /// Minutes between two crawls. The caller schedules them.
    pub every_minutes: u32,
    /// Every page, account and platform that a crawl should reach.
    pub targets: Vec<Target>,
    pub crawls: Vec<Crawl>,
    /// The two release signals, when the change was released.
    pub watch: Option<Watch>,
}

impl Monitor {
    /// What the newest crawl found, sorted by target.
    #[must_use]
    pub fn flags(&self) -> Vec<Flag> {
        let Some(crawl) = self.crawls.last() else {
            return Vec::new();
        };
        let mut targets: Vec<&Target> = self.targets.iter().collect();
        targets.sort();
        targets.dedup();
        targets
            .into_iter()
            .flat_map(
                |target| match crawl.visits.iter().find(|v| v.target == *target) {
                    None => vec![Flag::NotVisited {
                        target: target.clone(),
                    }],
                    Some(visit) => visit.flags(),
                },
            )
            .collect()
    }

    pub(super) fn check(&self, gaps: &mut Gaps<'_>) {
        let often = (1..=LONGEST_PAUSE).contains(&self.every_minutes);
        let why = format!("a crawl runs at least every {LONGEST_PAUSE} minutes");
        gaps.need(often, "every_minutes", why);
        gaps.some("targets", &self.targets);
        gaps.some("crawls", &self.crawls);
        for (i, crawl) in self.crawls.iter().enumerate() {
            gaps.text(format!("crawls[{i}].at"), &crawl.at);
            for visit in &crawl.visits {
                let page = &visit.target.page;
                visit.check(&format!("crawls[{i}].visits[{page}]"), gaps);
            }
        }
        for flag in self.flags() {
            if let Flag::NotVisited { target } = flag {
                let field = format!("crawls.visits[{}]", target.page);
                gaps.need(false, field, "the newest crawl did not reach the page");
            }
        }
        if let Some(watch) = &self.watch {
            watch.check("watch", gaps);
        }
    }
}

impl Visit {
    fn flags(&self) -> Vec<Flag> {
        if !self.changed() {
            return Vec::new();
        }
        let target = || self.target.clone();
        let mut flags = vec![Flag::Changed { target: target() }];
        let web = self.target.platform == Platform::Web;
        let parity = self.parity.unwrap_or(Parity::Unknown);
        if web && matches!(parity, Parity::NeedsUpdate | Parity::Unknown) {
            let known = parity == Parity::NeedsUpdate;
            let target = target();
            flags.push(Flag::Parity { target, known });
        }
        if self.tracking.is_empty() {
            flags.push(Flag::Tracking {
                target: target(),
                event: "not checked".to_owned(),
                known: false,
            });
        }
        for event in &self.tracking {
            if event.tracked != Tracked::Complete {
                flags.push(Flag::Tracking {
                    target: target(),
                    event: event.event.clone(),
                    known: event.tracked == Tracked::Missing,
                });
            }
        }
        flags
    }

    fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        let digest = is_sha256(&self.sha256);
        gaps.need(digest, format!("{field}.sha256"), "not a digest");
        let previous = self.previous_sha256.as_deref().is_none_or(is_sha256);
        gaps.need(previous, format!("{field}.previous_sha256"), "not a digest");
        for (i, event) in self.tracking.iter().enumerate() {
            gaps.text(format!("{field}.tracking[{i}].event"), &event.event);
        }
        if !self.changed() {
            return;
        }
        let web = self.target.platform == Platform::Web;
        let why = "the web page changed and nobody asked whether mobile needs it";
        let asked = !web || self.parity.is_some();
        gaps.need(asked, format!("{field}.parity"), why);
        let why = "the page changed and nobody checked its tracking";
        gaps.need(!self.tracking.is_empty(), format!("{field}.tracking"), why);
    }
}

/// One part of the result that differs from the plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Difference {
    pub part: String,
    pub planned: String,
    pub result: String,
    pub accepted_because: Option<String>,
}

/// The finished change, measured first and judged second, beside the plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Compare {
    pub lines_added: u32,
    pub new_names: Vec<String>,
    pub differences: Vec<Difference>,
    /// The same complexity review as in the statement, made on the finished code.
    pub review: PlanReview,
}

impl Compare {
    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        for (i, difference) in self.differences.iter().enumerate() {
            gaps.text(format!("differences[{i}].part"), &difference.part);
            let reason = difference.accepted_because.as_ref();
            let accepted = reason.is_some_and(|r| !r.trim().is_empty());
            let why = "nobody accepted the difference";
            gaps.need(accepted, format!("differences[{i}]"), why);
        }
        let Some(statement) = earlier.statement() else {
            return;
        };
        let listed = |part: &str| self.differences.iter().any(|d| d.part == part);
        let within = self.lines_added <= statement.plan.lines_added;
        let why = "more lines than the plan allows, and no difference named lines_added";
        gaps.need(within || listed("lines_added"), "lines_added", why);
        for name in &self.new_names {
            let mut planned = statement.plan.new_names.iter();
            let allowed = planned.any(|p| p.split(':').next().map(str::trim) == Some(name));
            let why = "a new name that the plan does not have, and no difference names it";
            gaps.need(allowed || listed(name), format!("new_names[{name}]"), why);
        }
        if self.review.accidental().is_empty() {
            self.review.check("review", gaps);
        }
    }
}
