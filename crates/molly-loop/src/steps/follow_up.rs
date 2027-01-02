use super::{Earlier, Flag, Monitor};
use crate::change::{Arrival, ChangeError, ChangeRecord, Parent, Provenance, Source};
use crate::gaps::Gaps;
use crate::insight::Insight;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Why a new run is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkKind {
    Cleanup,
    ShouldFix,
    /// The mobile app needs a change that the web has.
    Parity,
    Tracking,
    Documentation,
    /// The run found another problem.
    NewProblem,
}

impl WorkKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Cleanup => "cleanup",
            Self::ShouldFix => "should_fix",
            Self::Parity => "parity",
            Self::Tracking => "tracking",
            Self::Documentation => "documentation",
            Self::NewProblem => "new_problem",
        }
    }
}

/// Work that this run leaves for a new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Followed {
    pub kind: WorkKind,
    /// The page, file or system it is about. Two items with the same kind and subject are
    /// the same work.
    pub subject: String,
    /// The signal of the new run, in full sentences.
    pub text: String,
}

/// How far follow-ups may go on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub depth: u32,
    /// How many runs one record may open.
    pub count: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: 3,
            count: 10,
        }
    }
}

/// What became of one follow-up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
pub enum OpenedRun {
    /// Start a run with this change record.
    Opened { change: Box<ChangeRecord> },
    /// Another open run already does this work.
    AlreadyOpen { change: String },
    /// The depth or count limit was reached, so a person decides.
    HeldForPerson { subject: String, why: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Decision {
    pub choice: String,
    pub reason: String,
}

/// What the next run needs, and the runs that this one opens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FollowUp {
    /// Each check that ran, as `command: result`.
    pub receipts: Vec<String>,
    pub decisions: Vec<Decision>,
    pub insights: Vec<Insight>,
    pub work: Vec<Followed>,
}

impl FollowUp {
    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        if let Some(monitor) = earlier.monitor() {
            self.check_flags(monitor, gaps);
        }
        gaps.some("decisions", &self.decisions);
        for (i, decision) in self.decisions.iter().enumerate() {
            gaps.text(format!("decisions[{i}].choice"), &decision.choice);
            gaps.text(format!("decisions[{i}].reason"), &decision.reason);
        }
        for (i, insight) in self.insights.iter().enumerate() {
            insight.check(&format!("insights[{i}]"), gaps);
        }
        for (i, item) in self.work.iter().enumerate() {
            gaps.text(format!("work[{i}].subject"), &item.subject);
            gaps.text(format!("work[{i}].text"), &item.text);
        }
    }

    /// What the monitor flagged is picked up by a run, so that no flag is lost.
    fn check_flags(&self, monitor: &Monitor, gaps: &mut Gaps<'_>) {
        for flag in monitor.flags() {
            let (kind, page) = match &flag {
                Flag::Parity { target, .. } => (WorkKind::Parity, &target.page),
                Flag::Tracking { target, .. } => (WorkKind::Tracking, &target.page),
                Flag::Changed { .. } | Flag::NotVisited { .. } => continue,
            };
            let mut work = self.work.iter();
            let picked_up = work.any(|w| w.kind == kind && w.subject.contains(page.as_str()));
            let field = format!("work[{}:{page}]", kind.as_str());
            gaps.need(
                picked_up,
                field,
                "the monitor flagged it, and no work covers it",
            );
        }
        let failed = monitor.watch.as_ref();
        let failed = failed.is_some_and(|watch| watch.reading().starts_new_run());
        let again = self.work.iter().any(|w| w.kind == WorkKind::NewProblem);
        let why = "the original signal came back, and no new problem is opened";
        gaps.need(!failed || again, "work[new_problem]", why);
    }

    /// Makes one change record for each piece of work that no open run already does.
    ///
    /// `open` holds the change records of the runs that have not finished. Leave out finished
    /// runs, so that a problem which comes back is opened again.
    ///
    /// # Errors
    /// When the subject, the text or the provenance of a follow-up is empty.
    pub fn open_runs(
        &self,
        parent: &ChangeRecord,
        open: &[ChangeRecord],
        limits: Limits,
        provenance: &Provenance,
    ) -> Result<Vec<OpenedRun>, ChangeError> {
        let depth = parent.arrival().parent.as_ref().map_or(0, |p| p.depth) + 1;
        let mut known: Vec<ChangeRecord> = open.to_vec();
        let mut results = Vec::new();
        let mut opened = 0;
        for item in &self.work {
            let change = item.change(parent, depth, provenance)?;
            let same = |other: &&ChangeRecord| {
                let (a, b) = (other.arrival(), change.arrival());
                a.source == b.source && a.source_id == b.source_id
            };
            if let Some(other) = known.iter().find(same) {
                let change = other.id().to_owned();
                results.push(OpenedRun::AlreadyOpen { change });
                continue;
            }
            if let Some(why) = limits.stops(depth, opened) {
                let subject = item.subject.clone();
                results.push(OpenedRun::HeldForPerson { subject, why });
                continue;
            }
            opened += 1;
            known.push(change.clone());
            let change = Box::new(change);
            results.push(OpenedRun::Opened { change });
        }
        Ok(results)
    }
}

impl Limits {
    fn stops(self, depth: u32, opened: usize) -> Option<String> {
        if depth > self.depth {
            return Some(format!(
                "it would be {depth} runs deep, and the limit is {}",
                self.depth
            ));
        }
        (opened >= self.count).then(|| format!("this run already opened {opened}"))
    }
}

impl Followed {
    fn change(
        &self,
        parent: &ChangeRecord,
        depth: u32,
        provenance: &Provenance,
    ) -> Result<ChangeRecord, ChangeError> {
        if self.subject.trim().is_empty() {
            return Err(ChangeError::Empty("subject"));
        }
        ChangeRecord::new(Arrival {
            source: Source::FollowUp,
            source_id: format!("{}:{}", self.kind.as_str(), self.subject.trim()),
            occurred_at: provenance.recorded_at.clone(),
            signal: self.text.clone(),
            provenance: provenance.clone(),
            parent: Some(Parent {
                change: parent.id().to_owned(),
                depth,
            }),
        })
    }
}
