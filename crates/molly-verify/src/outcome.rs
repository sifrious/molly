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
}
