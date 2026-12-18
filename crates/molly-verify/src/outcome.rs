//! The verdict values, and what each one means to the rest of Molly.

/// The verdict values from MME-5240.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail,
    ReviewRequired,
    NotRun,
}

impl Outcome {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Pass => "PASS",
            Outcome::Fail => "FAIL",
            Outcome::ReviewRequired => "REVIEW_REQUIRED",
            Outcome::NotRun => "NOT_RUN",
        }
    }

    /// Read a verdict back from its text. Text that names no outcome means nothing was
    /// verified.
    #[must_use]
    pub fn parse(verdict: &str) -> Self {
        match verdict {
            "PASS" => Outcome::Pass,
            "FAIL" => Outcome::Fail,
            "REVIEW_REQUIRED" => Outcome::ReviewRequired,
            _ => Outcome::NotRun,
        }
    }

    /// The status a concluded run ends with.
    #[must_use]
    pub fn run_status(self) -> &'static str {
        match self {
            Outcome::Pass => "succeeded",
            Outcome::ReviewRequired => "needs_input",
            Outcome::Fail | Outcome::NotRun => "failed",
        }
    }

    /// The process exit code. A run status alone cannot give it, because `FAIL` and
    /// `NOT_RUN` are both failed runs with different codes.
    #[must_use]
    pub fn exit_code(self) -> u8 {
        match self {
            Outcome::Pass => 0,
            Outcome::Fail => 1,
            Outcome::ReviewRequired | Outcome::NotRun => 3,
        }
    }
}

/// Why a verification ends before a command runs: the verdict, and what it says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Stop {
    pub outcome: Outcome,
    pub blockers: Vec<String>,
}

impl Stop {
    /// The candidate breaks a rule.
    pub(crate) fn fail(blockers: Vec<String>) -> Self {
        Self {
            outcome: Outcome::Fail,
            blockers,
        }
    }

    /// Git gave no answer to `step`, and that says nothing about the candidate.
    pub(crate) fn not_run(step: &str, error: impl std::fmt::Display) -> Self {
        Self {
            outcome: Outcome::NotRun,
            blockers: vec![format!("{step}: {error}")],
        }
    }
}
