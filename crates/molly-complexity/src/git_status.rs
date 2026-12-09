//! Port of `src/Complexity/Support/GitStatus.php`: why a Clever git probe could or could not run.

/// The outcome of looking for git history, as PHP's `GitStatus` backed enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitStatus {
    Ok,
    NotFound,
    NotARepo,
    NoCommits,
}

impl GitStatus {
    /// The report value, the PHP enum's backing string.
    pub fn as_str(self) -> &'static str {
        todo!("MME-9510 loop task clever-git-status")
    }

    /// The canonical `skip_reason` string for the report; `None` for `Ok`.
    pub fn skip_reason(self) -> Option<&'static str> {
        todo!("MME-9510 loop task clever-git-status")
    }

    /// Parse a report value back, exactly and case-sensitively; `None` for anything else.
    pub fn from_value(_value: &str) -> Option<Self> {
        todo!("MME-9510 loop task clever-git-status")
    }
}
