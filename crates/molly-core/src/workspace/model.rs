//! What the workspace authority records for each session: its kind, its state, what was asked
//! for at `workspace start`, and how its current process started and ended.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// An interactive shell or program a person types into.
    Terminal,
    /// A command that runs to the end, such as a worker in a worktree.
    Task,
    /// A long-running process, usually with a readiness pattern and dependencies.
    Service,
}

impl SessionKind {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "terminal" => Some(Self::Terminal),
            "task" => Some(Self::Task),
            "service" => Some(Self::Service),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Task => "task",
            Self::Service => "service",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// Started, and waiting for its readiness pattern.
    Starting,
    /// Started, with no readiness pattern.
    Running,
    /// Its readiness pattern appeared in its output.
    Ready,
    /// A cancel, restart or shutdown is stopping its process group.
    Stopping,
    /// Its process ended on its own or after `workspace signal`.
    Exited,
    /// It could not start, ended before its readiness pattern appeared, or the pattern did not
    /// appear in time.
    Failed,
    /// `workspace cancel` or `workspace shutdown` stopped it.
    Canceled,
    /// An earlier authority recorded it as running, and that authority is gone. Nothing about its
    /// process is known now.
    Stale,
}

impl SessionState {
    /// A process of the session may still be running under this authority.
    pub fn is_live(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running | Self::Ready | Self::Stopping
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Ready => "ready",
            Self::Stopping => "stopping",
            Self::Exited => "exited",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
            Self::Stale => "stale",
        }
    }
}

/// What `workspace start` asked for. A restart runs the same spec again.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionSpec {
    pub name: String,
    pub kind: SessionKind,
    pub cwd: PathBuf,
    pub worktree: Option<PathBuf>,
    pub command: Vec<String>,
    pub cols: u16,
    pub rows: u16,
    pub max_scrollback_bytes: usize,
    pub ready_pattern: Option<String>,
    pub ready_timeout_ms: u64,
    pub depends_on: Vec<String>,
}

/// The session as `sessions.json` keeps it and `workspace status` shows it. `command` and
/// `ready_pattern` are redacted.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionRecord {
    pub name: String,
    pub kind: SessionKind,
    pub state: SessionState,
    #[serde(default)]
    pub reason: Option<String>,
    pub instance_id: String,
    pub pid: u32,
    pub pgid: u32,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub exit_signal: Option<i32>,
    pub cwd: PathBuf,
    #[serde(default)]
    pub worktree: Option<PathBuf>,
    pub command: Vec<String>,
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    pub ready_pattern: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub restarts: u32,
    #[serde(default)]
    pub previous_instance_id: Option<String>,
    pub started_at_ms: u64,
    #[serde(default)]
    pub ended_at_ms: Option<u64>,
    pub authority_instance_id: String,
}

/// Why the authority is stopping a session's process group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Cancel,
    Restart,
    Shutdown,
    ReadyTimeout,
}

pub const NAME_MAX: usize = 64;

/// Session names go into the journal and into error messages, so they are short and plain.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        && !name.starts_with('.')
}

/// How long `workspace start` and `workspace restart` wait for a readiness pattern, and a start
/// waits for its dependencies, unless `--ready-timeout-ms` says otherwise.
pub const DEFAULT_READY_TIMEOUT_MS: u64 = 10_000;
pub const MAX_READY_TIMEOUT_MS: u64 = 10 * 60 * 1000;
