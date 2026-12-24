//! The requests a client sends over `workspace.sock`, and the errors the authority answers with.
//!
//! A client writes one JSON object on one line: `token`, `op` and the fields of the operation.
//! The authority answers with one JSON line, `{"ok": true, ...}` or
//! `{"ok": false, "error": "<code>", "message": "..."}`. `attach` with `follow_ms` then sends
//! `{"event": "output", "text": ...}` lines and ends with `{"event": "detached", ...}`.

use std::io::{self, BufRead, Read as _};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::model::SessionSpec;

/// A request line longer than this is refused.
pub const MAX_REQUEST_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    Start {
        spec: SessionSpec,
    },
    Attach {
        name: String,
        #[serde(default)]
        follow_ms: u64,
    },
    Input {
        name: String,
        data: String,
    },
    Resize {
        name: String,
        cols: u16,
        rows: u16,
    },
    Signal {
        name: String,
        signal: String,
    },
    Restart {
        name: String,
        #[serde(default)]
        ready_timeout_ms: Option<u64>,
    },
    Cancel {
        name: String,
    },
    Status {
        #[serde(default)]
        name: Option<String>,
    },
    Journal {
        #[serde(default)]
        name: Option<String>,
    },
    Shutdown,
}

impl Command {
    /// The request line for this command. A missing token is left out, and the authority
    /// refuses the request.
    pub fn to_line(&self, token: Option<&str>) -> String {
        let mut request = serde_json::to_value(self).unwrap_or_else(|_| json!({}));
        if let (Some(token), Value::Object(fields)) = (token, &mut request) {
            fields.insert("token".to_owned(), json!(token));
        }
        let mut line = request.to_string();
        line.push('\n');
        line
    }
}

/// Read one line of at most `MAX_REQUEST_BYTES`. `Ok(None)` at the end of the stream.
pub fn read_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = String::new();
    let read = reader
        .by_ref()
        .take(MAX_REQUEST_BYTES)
        .read_line(&mut line)?;
    if read == 0 {
        return Ok(None);
    }
    if !line.ends_with('\n') && read as u64 >= MAX_REQUEST_BYTES {
        return Err(io::Error::other("the request is longer than 1 MiB"));
    }
    Ok(Some(line))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    Unauthorized,
    BadRequest,
    SessionNotFound,
    SessionExists,
    SessionNotLive,
    SessionStale,
    SessionBusy,
    WorktreeLocked,
    DependencyMissing,
    DependencyCycle,
    DependencyFailed,
    DependencyTimeout,
    ReadyTimeout,
    ExitedBeforeReady,
    SpawnFailed,
    ReapFailed,
    Io,
    NoAuthority,
    StaleAuthority,
    AuthorityUnreachable,
    AuthorityRunning,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::BadRequest => "bad_request",
            Self::SessionNotFound => "session_not_found",
            Self::SessionExists => "session_exists",
            Self::SessionNotLive => "session_not_live",
            Self::SessionStale => "session_stale",
            Self::SessionBusy => "session_busy",
            Self::WorktreeLocked => "worktree_locked",
            Self::DependencyMissing => "dependency_missing",
            Self::DependencyCycle => "dependency_cycle",
            Self::DependencyFailed => "dependency_failed",
            Self::DependencyTimeout => "dependency_timeout",
            Self::ReadyTimeout => "ready_timeout",
            Self::ExitedBeforeReady => "exited_before_ready",
            Self::SpawnFailed => "spawn_failed",
            Self::ReapFailed => "reap_failed",
            Self::Io => "io",
            Self::NoAuthority => "no_authority",
            Self::StaleAuthority => "stale_authority",
            Self::AuthorityUnreachable => "authority_unreachable",
            Self::AuthorityRunning => "authority_running",
        }
    }
}

/// A refusal: its code and a message for a person.
#[derive(Debug)]
pub struct Rejection {
    pub code: ErrorCode,
    pub message: String,
}

impl Rejection {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({"ok": false, "error": self.code.as_str(), "message": self.message})
    }
}
