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

    #[must_use]
    /// Read a verdict back from its text. Text that names no outcome means nothing was verified.
    pub fn parse(verdict: &str) -> Self {
        match verdict {
            "PASS" => Outcome::Pass,
            "FAIL" => Outcome::Fail,
            "REVIEW_REQUIRED" => Outcome::ReviewRequired,
            _ => Outcome::NotRun,
        }
    }

    #[must_use]
    /// The status a concluded run ends with.
    pub fn run_status(self) -> &'static str {
        match self {
            Outcome::Pass => "succeeded",
            Outcome::ReviewRequired => "needs_input",
            Outcome::Fail | Outcome::NotRun => "failed",
        }
    }

    #[must_use]
    /// The process exit code; a run status alone cannot give it because FAIL and NOT_RUN are both failed runs with different codes.
    pub fn exit_code(self) -> u8 {
        match self {
            Outcome::Pass => 0,
            Outcome::Fail => 1,
            Outcome::ReviewRequired | Outcome::NotRun => 3,
        }
    }
}
