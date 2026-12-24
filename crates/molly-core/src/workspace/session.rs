//! One session under the authority: its process on a pseudo-terminal, its scrollback, and the two
//! threads that read its output and wait for its end.
//!
//! Lock order: the authority's session map, then a session's `inner`. Nothing takes the map
//! while it holds an `inner`.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::daemon::Authority;
use super::lock::WorktreeLock;
use super::model::{SessionRecord, SessionSpec, SessionState, StopReason};
use super::protocol::{ErrorCode, Rejection};
use super::pty_posix::{self, Readiness};
use super::scrollback::{Scrollback, ScrollbackStats};
use super::{now_ms, random_hex};

/// How long a process group has between SIGTERM and SIGKILL.
pub const STOP_GRACE: Duration = Duration::from_millis(500);
/// How long the processes of a group have to disappear after SIGKILL.
const KILL_WAIT: Duration = Duration::from_secs(3);
/// How long a stop waits for the session's waiter thread to record the end.
const FINISH_WAIT: Duration = Duration::from_secs(5);
const POLL_STEP: Duration = Duration::from_millis(10);
/// How long the reader waits for output before it checks whether to stop.
const READ_POLL_MS: i32 = 25;

pub struct Session {
    pub spec: SessionSpec,
    inner: Mutex<Inner>,
    changed: Condvar,
}

struct Inner {
    record: SessionRecord,
    scrollback: Scrollback,
    /// The authority's side of the terminal while a process runs.
    master: Option<Arc<File>>,
    stop: Option<StopReason>,
    /// The end of the output already searched for the readiness pattern, so that a pattern
    /// split between two reads is still found.
    ready_tail: Vec<u8>,
    /// The waiter thread of the current process has recorded its end.
    instance_done: bool,
    /// A restart or cancel is in progress.
    busy: bool,
    worktree_lock: Option<WorktreeLock>,
}

/// Whether a session satisfies another session that depends on it.
pub enum DependencyState {
    Satisfied,
    Waiting,
    Unavailable(SessionState),
}

pub enum ReadyOutcome {
    Ready,
    Ended(Box<SessionRecord>),
    TimedOut,
}

/// What a stop did to a process group.
pub struct StopReport {
    pub pgid: u32,
    pub escalated_to_kill: bool,
    /// The leader was reaped and `kill(-pgid, 0)` answered ESRCH, with no process left in the
    /// session either.
    pub reaped: bool,
}

/// Marks a session as busy until dropped.
pub struct Busy<'a>(&'a Session);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.lock().busy = false;
    }
}

impl Session {
    pub fn new(spec: SessionSpec, authority: &str, worktree_lock: Option<WorktreeLock>) -> Self {
        let record = SessionRecord {
            name: spec.name.clone(),
            kind: spec.kind,
            state: SessionState::Starting,
            reason: None,
            instance_id: String::new(),
            pid: 0,
            pgid: 0,
            exit_code: None,
            exit_signal: None,
            cwd: spec.cwd.clone(),
            worktree: spec.worktree.clone(),
            command: Vec::new(),
            cols: spec.cols,
            rows: spec.rows,
            ready_pattern: None,
            depends_on: spec.depends_on.clone(),
            restarts: 0,
            previous_instance_id: None,
            started_at_ms: now_ms(),
            ended_at_ms: None,
            authority_instance_id: authority.to_owned(),
        };
        Self::with_record(spec, record, worktree_lock)
    }

    /// A session an earlier authority recorded. It has no process and no scrollback.
    pub fn restored(record: SessionRecord) -> Self {
        let spec = SessionSpec {
            name: record.name.clone(),
            kind: record.kind,
            cwd: record.cwd.clone(),
            worktree: record.worktree.clone(),
            command: record.command.clone(),
            cols: record.cols,
            rows: record.rows,
            max_scrollback_bytes: super::scrollback::MIN_CAPACITY,
            ready_pattern: record.ready_pattern.clone(),
            ready_timeout_ms: super::model::DEFAULT_READY_TIMEOUT_MS,
            depends_on: record.depends_on.clone(),
        };
        let mut session = Self::with_record(spec, record, None);
        session
            .inner
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .instance_done = true;
        session
    }

    fn with_record(
        spec: SessionSpec,
        record: SessionRecord,
        worktree_lock: Option<WorktreeLock>,
    ) -> Self {
        let scrollback = Scrollback::new(spec.max_scrollback_bytes);
        Self {
            spec,
            inner: Mutex::new(Inner {
                record,
                scrollback,
                master: None,
                stop: None,
                ready_tail: Vec::new(),
                instance_done: false,
                busy: false,
                worktree_lock,
            }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn record(&self) -> SessionRecord {
        self.lock().record.clone()
    }

    pub fn state(&self) -> SessionState {
        self.lock().record.state
    }

    /// Wait until `done` holds or `timeout` passes. Whether it held.
    fn wait_until(&self, timeout: Duration, done: impl Fn(&Inner) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        let mut inner = self.lock();
        loop {
            if done(&inner) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            inner = self
                .changed
                .wait_timeout(inner, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub fn claim(&self) -> Result<Busy<'_>, Rejection> {
        let mut inner = self.lock();
        if inner.busy {
            return Err(Rejection::new(
                ErrorCode::SessionBusy,
                format!(
                    "{} is being restarted or canceled. Try again when that ends.",
                    self.spec.name
                ),
            ));
        }
        inner.busy = true;
        Ok(Busy(self))
    }

    pub fn holds_worktree(&self, worktree: &Path) -> bool {
        self.spec.worktree.as_deref() == Some(worktree) && self.lock().worktree_lock.is_some()
    }

    pub fn has_worktree_lock(&self) -> bool {
        self.lock().worktree_lock.is_some()
    }

    pub fn set_worktree_lock(&self, lock: WorktreeLock) {
        self.lock().worktree_lock = Some(lock);
    }

    /// Wait up to `timeout` for the session to satisfy a dependent, or to end.
    pub fn wait_dependency(&self, timeout: Duration) -> DependencyState {
        self.wait_until(timeout, |inner| {
            !matches!(
                dependency_state(&self.spec, inner),
                DependencyState::Waiting
            )
        });
        dependency_state(&self.spec, &self.lock())
    }

    pub fn wait_ready(&self, timeout: Duration) -> ReadyOutcome {
        self.wait_until(timeout, |inner| {
            inner.record.state == SessionState::Ready || !inner.record.state.is_live()
        });
        let inner = self.lock();
        match inner.record.state {
            SessionState::Ready => ReadyOutcome::Ready,
            state if state.is_live() => ReadyOutcome::TimedOut,
            _ => ReadyOutcome::Ended(Box::new(inner.record.clone())),
        }
    }

    /// The record with whether a process runs, the scrollback counts, and the window size the
    /// kernel holds for the terminal.
    pub fn status_json(&self) -> Value {
        let inner = self.lock();
        let mut status = serde_json::to_value(&inner.record).unwrap_or_else(|_| json!({}));
        status["live"] = json!(inner.master.is_some() && inner.record.state.is_live());
        status["scrollback"] = json!(inner.scrollback.stats());
        if let Some(master) = &inner.master {
            if let Ok((cols, rows)) = pty_posix::window_size(master.as_ref()) {
                status["window"] = json!({"cols": cols, "rows": rows});
            }
        }
        status
    }

    /// The retained output, the offset of its end, and the counts.
    pub fn snapshot(&self) -> (Vec<u8>, u64, ScrollbackStats) {
        let inner = self.lock();
        (
            inner.scrollback.snapshot(),
            inner.scrollback.end(),
            inner.scrollback.stats(),
        )
    }

    /// Output after offset `from`: the bytes, how many were dropped unread, the new end, and
    /// whether the session still runs.
    pub fn output_since(&self, from: u64) -> (Vec<u8>, u64, u64, bool) {
        let inner = self.lock();
        let (bytes, skipped) = inner.scrollback.since(from);
        (
            bytes,
            skipped,
            inner.scrollback.end(),
            inner.record.state.is_live(),
        )
    }

    pub fn wait_for_output(&self, from: u64, timeout: Duration) {
        self.wait_until(timeout, |inner| {
            inner.scrollback.end() > from || !inner.record.state.is_live()
        });
    }

    /// The terminal and process group of a session that is running and not being stopped.
    fn running(&self) -> Result<(Arc<File>, u32), Rejection> {
        let inner = self.lock();
        match (&inner.master, inner.record.state) {
            (_, SessionState::Stale) => Err(stale(&self.spec.name)),
            (Some(master), state) if state.is_live() && state != SessionState::Stopping => {
                Ok((Arc::clone(master), inner.record.pgid))
            }
            (_, state) => Err(Rejection::new(
                ErrorCode::SessionNotLive,
                format!(
                    "{} is {}; it has no running process.",
                    self.spec.name,
                    state.as_str()
                ),
            )),
        }
    }

    /// Write `data` to the terminal, as if typed.
    pub fn write_input(&self, data: &[u8]) -> Result<(), Rejection> {
        let (master, _) = self.running()?;
        master
            .as_ref()
            .write_all(data)
            .map_err(|error| Rejection::new(ErrorCode::Io, format!("Cannot write input: {error}")))
    }

    /// Set the window size, tell the process group, and give the size the kernel now holds.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(u16, u16), Rejection> {
        let (master, pgid) = self.running()?;
        let io = |error: std::io::Error| {
            Rejection::new(
                ErrorCode::Io,
                format!("Cannot resize the terminal: {error}"),
            )
        };
        pty_posix::set_window_size(master.as_ref(), cols, rows).map_err(io)?;
        signal_group(pgid, pty_posix::SIGWINCH).map_err(io)?;
        let window = pty_posix::window_size(master.as_ref()).map_err(io)?;
        let mut inner = self.lock();
        inner.record.cols = window.0;
        inner.record.rows = window.1;
        Ok(window)
    }

    /// Send `signal` to the session's process group, and give the group id.
    pub fn signal(&self, signal: i32) -> Result<u32, Rejection> {
        let (_, pgid) = self.running()?;
        signal_group(pgid, signal).map_err(|error| {
            Rejection::new(
                ErrorCode::Io,
                format!("Cannot signal process group {pgid}: {error}"),
            )
        })?;
        Ok(pgid)
    }

    fn append(&self, authority: &Authority, instance_id: &str, chunk: &[u8]) {
        let became_ready = {
            let mut inner = self.lock();
            inner.scrollback.push(chunk);
            match &self.spec.ready_pattern {
                Some(pattern)
                    if inner.record.state == SessionState::Starting
                        && inner.record.instance_id == instance_id =>
                {
                    let pattern = pattern.as_bytes();
                    let mut window = std::mem::take(&mut inner.ready_tail);
                    window.extend_from_slice(chunk);
                    let found = window
                        .windows(pattern.len())
                        .any(|candidate| candidate == pattern);
                    if found {
                        inner.record.state = SessionState::Ready;
                    } else {
                        let keep = pattern.len().saturating_sub(1);
                        window.drain(..window.len().saturating_sub(keep));
                        inner.ready_tail = window;
                    }
                    found.then(|| inner.record.pid)
                }
                _ => None,
            }
        };
        self.changed.notify_all();
        if let Some(pid) = became_ready {
            authority.journal.record(
                "session_ready",
                json!({"session": self.spec.name, "instance_id": instance_id, "pid": pid}),
            );
            authority.persist();
        }
    }

    fn finish(
        &self,
        authority: &Authority,
        instance_id: &str,
        status: Option<ExitStatus>,
        survivors: &[i32],
    ) {
        let (event, fields) = {
            let mut inner = self.lock();
            if inner.record.instance_id != instance_id {
                return;
            }
            inner.record.exit_code = status.and_then(|status| status.code());
            inner.record.exit_signal = status.and_then(|status| status.signal());
            inner.record.ended_at_ms = Some(now_ms());
            inner.master = None;
            let (state, reason, event) = match inner.stop.take() {
                Some(StopReason::Cancel | StopReason::Shutdown) => {
                    (SessionState::Canceled, None, Some("session_canceled"))
                }
                Some(StopReason::ReadyTimeout) => (
                    SessionState::Failed,
                    Some("its readiness pattern did not appear in time"),
                    Some("session_failed"),
                ),
                Some(StopReason::Restart) => (SessionState::Stopping, None, None),
                None if self.spec.ready_pattern.is_some()
                    && inner.record.state == SessionState::Starting =>
                {
                    (
                        SessionState::Failed,
                        Some("its process ended before its readiness pattern appeared"),
                        Some("session_failed"),
                    )
                }
                None => (SessionState::Exited, None, Some("session_exited")),
            };
            inner.record.state = state;
            inner.record.reason = reason.map(str::to_owned);
            let released = state != SessionState::Stopping && inner.worktree_lock.take().is_some();
            inner.instance_done = true;
            let record = &inner.record;
            let fields = json!({
                "session": record.name,
                "instance_id": record.instance_id,
                "pid": record.pid,
                "pgid": record.pgid,
                "state": state.as_str(),
                "reason": record.reason,
                "exit_code": record.exit_code,
                "exit_signal": record.exit_signal,
                "descendants_reaped": survivors.is_empty(),
                "survivors": survivors,
                "worktree_released": released,
            });
            (event, fields)
        };
        self.changed.notify_all();
        if let Some(event) = event {
            authority.journal.record(event, fields);
        }
        authority.persist();
    }

    fn fail_to_start(&self, authority: &Authority, message: &str) {
        {
            let mut inner = self.lock();
            inner.record.state = SessionState::Failed;
            inner.record.reason = Some(message.to_owned());
            inner.record.ended_at_ms = Some(now_ms());
            inner.worktree_lock = None;
            inner.instance_done = true;
        }
        self.changed.notify_all();
        authority.journal.record(
            "session_failed",
            json!({"session": self.spec.name, "reason": message}),
        );
    }
}

fn dependency_state(spec: &SessionSpec, inner: &Inner) -> DependencyState {
    match inner.record.state {
        SessionState::Ready => DependencyState::Satisfied,
        SessionState::Running if spec.ready_pattern.is_none() => DependencyState::Satisfied,
        state if state.is_live() => DependencyState::Waiting,
        state => DependencyState::Unavailable(state),
    }
}

pub fn stale(name: &str) -> Rejection {
    Rejection::new(
        ErrorCode::SessionStale,
        format!(
            "{name} is stale: an earlier authority started it, and this authority has no process \
             for it. Start it again under a new instance."
        ),
    )
}

/// Start the session's command on a new terminal. A restart passes the count and the instance it
/// replaces.
pub fn launch(
    authority: &Arc<Authority>,
    session: &Arc<Session>,
    restarts: u32,
    previous_instance_id: Option<String>,
) -> Result<(), Rejection> {
    let spec = &session.spec;
    let Some((program, args)) = spec.command.split_first() else {
        return Err(Rejection::new(
            ErrorCode::BadRequest,
            "The session has no command.",
        ));
    };
    let instance_id = random_hex(8)
        .map_err(|error| Rejection::new(ErrorCode::Io, format!("No instance id: {error}")))?;
    let (cols, rows) = {
        let inner = session.lock();
        (inner.record.cols, inner.record.rows)
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(&spec.cwd)
        .env("PWD", &spec.cwd);
    if std::env::var_os("TERM").is_none() {
        command.env("TERM", "xterm-256color");
    }
    let spawned = pty_posix::spawn_in_pty(command, cols, rows)
        .and_then(|spawned| Ok((spawned.master.try_clone()?, spawned)));
    let (reader_master, spawned) = match spawned {
        Ok(spawned) => spawned,
        Err(error) => {
            let message = format!("Cannot start {}: {error}", spec.name);
            session.fail_to_start(authority, &message);
            return Err(Rejection::new(ErrorCode::SpawnFailed, message));
        }
    };
    let pid = spawned.child.id();
    let redact = |text: &str| {
        String::from_utf8_lossy(&authority.redactor.text(text.as_bytes())).into_owned()
    };
    let command: Vec<String> = spec.command.iter().map(|part| redact(part)).collect();
    {
        let mut inner = session.lock();
        inner.record = SessionRecord {
            name: spec.name.clone(),
            kind: spec.kind,
            state: if spec.ready_pattern.is_some() {
                SessionState::Starting
            } else {
                SessionState::Running
            },
            reason: None,
            instance_id: instance_id.clone(),
            pid,
            pgid: pid,
            exit_code: None,
            exit_signal: None,
            cwd: spec.cwd.clone(),
            worktree: spec.worktree.clone(),
            command: command.clone(),
            cols,
            rows,
            ready_pattern: spec.ready_pattern.as_deref().map(redact),
            depends_on: spec.depends_on.clone(),
            restarts,
            previous_instance_id,
            started_at_ms: now_ms(),
            ended_at_ms: None,
            authority_instance_id: authority.instance_id.clone(),
        };
        inner.master = Some(Arc::new(spawned.master));
        inner.stop = None;
        inner.ready_tail.clear();
        inner.instance_done = false;
    }
    session.changed.notify_all();
    authority.journal.record(
        "session_started",
        json!({
            "session": spec.name,
            "kind": spec.kind.as_str(),
            "instance_id": instance_id,
            "pid": pid,
            "pgid": pid,
            "cwd": spec.cwd,
            "worktree": spec.worktree,
            "command": command,
            "cols": cols,
            "rows": rows,
            "restarts": restarts,
        }),
    );

    let drain = Arc::new(AtomicBool::new(false));
    let reader = {
        let (authority, session, drain, instance_id) = (
            Arc::clone(authority),
            Arc::clone(session),
            Arc::clone(&drain),
            instance_id.clone(),
        );
        thread::spawn(move || {
            read_output(&authority, &session, &reader_master, &instance_id, &drain)
        })
    };
    let (authority, session) = (Arc::clone(authority), Arc::clone(session));
    thread::spawn(move || {
        supervise(
            &authority,
            &session,
            spawned.child,
            spawned.slave,
            reader,
            &drain,
            &instance_id,
        );
    });
    Ok(())
}

fn read_output(
    authority: &Authority,
    session: &Session,
    master: &File,
    instance_id: &str,
    drain: &AtomicBool,
) {
    let mut buffer = vec![0_u8; 16 * 1024];
    loop {
        match pty_posix::wait_readable(master, READ_POLL_MS) {
            Ok(Readiness::Readable) => match (&*master).read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => session.append(authority, instance_id, &buffer[..read]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                // EIO once no process holds the other side.
                Err(_) => break,
            },
            // Nothing is waiting to be read, and the process group is gone: the output is
            // complete.
            Ok(Readiness::Timeout) => {
                if drain.load(Ordering::Acquire) {
                    break;
                }
            }
            Ok(Readiness::Closed) | Err(_) => break,
        }
    }
}

/// Wait for the session's leader with `waitpid`, stop what is left of its process group and
/// session, read the rest of the output, and record the end.
fn supervise(
    authority: &Authority,
    session: &Session,
    mut child: Child,
    slave: OwnedFd,
    reader: JoinHandle<()>,
    drain: &AtomicBool,
    instance_id: &str,
) {
    let status = child.wait().ok();
    let pgid = i32::try_from(child.id()).unwrap_or(0);
    let survivors = terminate_group(pgid, STOP_GRACE).1;
    drain.store(true, Ordering::Release);
    let _ = reader.join();
    drop(slave);
    session.finish(authority, instance_id, status, &survivors);
}

/// Stop the session's process group: SIGTERM, up to `STOP_GRACE` to end, then SIGKILL. Waits for
/// the waiter thread to reap the leader and record the end.
pub fn stop(session: &Session, reason: StopReason) -> Result<StopReport, Rejection> {
    let pgid = {
        let mut inner = session.lock();
        if inner.record.state == SessionState::Stale {
            return Err(stale(&session.spec.name));
        }
        if inner.master.is_none() || !inner.record.state.is_live() {
            return Err(Rejection::new(
                ErrorCode::SessionNotLive,
                format!(
                    "{} is {}; it has no running process.",
                    session.spec.name,
                    inner.record.state.as_str()
                ),
            ));
        }
        if inner.stop.is_some() {
            return Err(Rejection::new(
                ErrorCode::SessionBusy,
                format!("{} is already stopping.", session.spec.name),
            ));
        }
        inner.stop = Some(reason);
        inner.record.state = SessionState::Stopping;
        inner.record.pgid
    };
    session.changed.notify_all();
    let group = i32::try_from(pgid).unwrap_or(0);
    let (escalated_to_kill, survivors) = terminate_group(group, STOP_GRACE);
    let finished = session.wait_until(FINISH_WAIT, |inner| inner.instance_done);
    let reaped = finished && survivors.is_empty() && !pty_posix::group_exists(group);
    Ok(StopReport {
        pgid,
        escalated_to_kill,
        reaped,
    })
}

/// Send SIGTERM to group `pgid` and to every process of session `pgid`, give them `grace`, then
/// SIGKILL. Whether SIGKILL was needed, and the processes left.
pub fn terminate_group(pgid: i32, grace: Duration) -> (bool, Vec<i32>) {
    if pgid <= 1 || remaining(pgid).is_empty() {
        return (false, Vec::new());
    }
    send(pgid, pty_posix::SIGTERM);
    if wait_until_gone(pgid, grace) {
        return (false, Vec::new());
    }
    send(pgid, pty_posix::SIGKILL);
    if wait_until_gone(pgid, KILL_WAIT) {
        (true, Vec::new())
    } else {
        (true, remaining(pgid))
    }
}

/// The processes of session `pgid`, or the group id alone when only the group answers.
fn remaining(pgid: i32) -> Vec<i32> {
    let mut pids = pty_posix::session_members(pgid);
    if pids.is_empty() && pty_posix::group_exists(pgid) {
        pids.push(pgid);
    }
    pids
}

fn send(pgid: i32, signal: i32) {
    let _ = pty_posix::signal_group(pgid, signal);
    for pid in pty_posix::session_members(pgid) {
        let _ = pty_posix::signal_process(pid, signal);
    }
}

fn wait_until_gone(pgid: i32, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if remaining(pgid).is_empty() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL_STEP);
    }
}

/// Signal a group; a group that has just emptied is not an error.
fn signal_group(pgid: u32, signal: i32) -> std::io::Result<()> {
    let group = i32::try_from(pgid).unwrap_or(0);
    match pty_posix::signal_group(group, signal) {
        Err(error) if pty_posix::is_no_such_process(&error) => Ok(()),
        other => other,
    }
}
