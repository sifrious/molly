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
        match self {
            GitStatus::Ok => "ok",
            GitStatus::NotFound => "git-not-found",
            GitStatus::NotARepo => "not-a-repo",
            GitStatus::NoCommits => "no-commits",
        }
    }

    /// The canonical `skip_reason` string for the report; `None` for `Ok`.
    pub fn skip_reason(self) -> Option<&'static str> {
        match self {
            GitStatus::Ok => None,
            GitStatus::NotFound => Some("git binary not available"),
            GitStatus::NotARepo => Some("not a git repository (git rev-parse failed)"),
            GitStatus::NoCommits => Some("no commit history"),
        }
    }

    /// Parse a report value back, exactly and case-sensitively; `None` for anything else.
    pub fn from_value(value: &str) -> Option<Self> {
        match value {
            "ok" => Some(GitStatus::Ok),
            "git-not-found" => Some(GitStatus::NotFound),
            "not-a-repo" => Some(GitStatus::NotARepo),
            "no-commits" => Some(GitStatus::NoCommits),
            _ => None,
        }
    }
}
