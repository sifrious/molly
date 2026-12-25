//! `molly-core workspace daemon`: the one authority of a state directory. It holds
//! `authority.lock`, listens on `workspace.sock`, checks the token of every request, owns every
//! session's process, and writes `journal.jsonl` and `sessions.json`.

use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::io::{self, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use molly_redaction::{Redactor, WorkspaceEnv};
use serde_json::{Value, json};

use super::graph;
use super::journal::{self, Journal};
use super::lock::{AuthorityLock, WorktreeLock};
use super::model::{
    self, MAX_READY_TIMEOUT_MS, SessionRecord, SessionSpec, SessionState, StopReason,
};
use super::protocol::{self, Command, ErrorCode, Rejection};
use super::pty_posix::{self, Readiness};
use super::scrollback::{MAX_CAPACITY, MIN_CAPACITY};
use super::session::{self, DependencyState, ReadyOutcome, Session};
use super::{Paths, now_ms, random_hex, read_json, write_private};

/// How long the authority waits for a request line after a client connects.
const REQUEST_WAIT: Duration = Duration::from_secs(10);
/// How long a write to a client may block.
const WRITE_WAIT: Duration = Duration::from_secs(5);
/// How often a following client is checked for a closed connection.
const FOLLOW_STEP: Duration = Duration::from_millis(100);

pub struct Authority {
    pub paths: Paths,
    pub instance_id: String,
    pub pid: u32,
    pub started_at_ms: u64,
    token: String,
    pub journal: Journal,
    pub redactor: Redactor,
    sessions: Mutex<BTreeMap<String, Arc<Session>>>,
    persisting: Mutex<()>,
    stopping: AtomicBool,
    clients: AtomicU64,
}

/// Run the authority for `state` until `workspace shutdown`. Exit 0 after a shutdown, 1 when
/// another authority holds the state directory.
pub fn serve(state: &Path) -> Result<u8, String> {
    let failed = |what: &str, error: &dyn std::fmt::Display| format!("{what}: {error}");
    fs::create_dir_all(state)
        .map_err(|error| failed("Cannot create the state directory", &error))?;
    fs::set_permissions(state, Permissions::from_mode(0o700))
        .map_err(|error| failed("Cannot make the state directory private", &error))?;
    let paths = Paths::new(state);

    let Some(lock) = AuthorityLock::acquire(&paths.lock)
        .map_err(|error| failed("Cannot open authority.lock", &error))?
    else {
        let holder = read_json(&paths.authority).unwrap_or(Value::Null);
        eprintln!(
            "{}: the workspace authority for {} is already running (pid {}).",
            ErrorCode::AuthorityRunning.as_str(),
            state.display(),
            holder["pid"]
        );
        return Ok(1);
    };

    let token = load_or_create_token(&paths.token)?;
    let redactor = redactor_with(&token);
    let instance_id = random_hex(8).map_err(|error| failed("No instance id", &error))?;
    let journal = Journal::open(&paths.journal, redactor.clone(), &instance_id)
        .map_err(|error| failed("Cannot open journal.jsonl", &error))?;

    if let Some(previous) = read_json(&paths.authority) {
        let pid = previous["pid"].as_i64();
        journal.record(
            "stale_pid_rejected",
            json!({
                "source": "authority.json",
                "pid": pid,
                "previous_authority": previous["instance_id"],
                "pid_running": pid.and_then(|pid| i32::try_from(pid).ok()).is_some_and(pty_posix::process_exists),
                "reason": "the authority that wrote authority.json no longer holds authority.lock",
            }),
        );
    }
    let sessions = restore_sessions(&paths, &journal)?;

    let authority = Arc::new(Authority {
        pid: std::process::id(),
        started_at_ms: now_ms(),
        instance_id,
        token,
        journal,
        redactor,
        sessions: Mutex::new(sessions),
        persisting: Mutex::new(()),
        stopping: AtomicBool::new(false),
        clients: AtomicU64::new(0),
        paths,
    });
    write_private(
        &authority.paths.authority,
        authority.identity().to_string().as_bytes(),
    )
    .map_err(|error| failed("Cannot write authority.json", &error))?;

    match fs::remove_file(&authority.paths.socket) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(failed("Cannot remove the old socket", &error));
        }
        _ => {}
    }
    let listener = UnixListener::bind(&authority.paths.socket)
        .map_err(|error| failed("Cannot listen on workspace.sock", &error))?;
    fs::set_permissions(&authority.paths.socket, Permissions::from_mode(0o600))
        .map_err(|error| failed("Cannot make workspace.sock private", &error))?;
    authority.journal.record(
        "authority_started",
        json!({"pid": authority.pid, "socket": authority.paths.socket}),
    );
    authority.persist();

    println!(
        "molly-core workspace: authority {} (pid {}) listening on {}",
        authority.instance_id,
        authority.pid,
        authority.paths.socket.display()
    );
    let _ = io::stdout().flush();

    for stream in listener.incoming() {
        if authority.stopping.load(Ordering::Acquire) {
            break;
        }
        match stream {
            Ok(stream) => {
                let authority = Arc::clone(&authority);
                thread::spawn(move || authority.handle(&stream));
            }
            Err(error) => eprintln!("molly-core workspace: accept failed: {error}"),
        }
    }

    authority.persist();
    authority
        .journal
        .record("authority_stopped", json!({"pid": authority.pid}));
    let _ = fs::remove_file(&authority.paths.socket);
    let _ = fs::remove_file(&authority.paths.authority);
    drop(lock);
    Ok(0)
}

/// Sessions from `sessions.json`. One an earlier authority recorded as running becomes `stale`:
/// nothing about its process is known now, so it is never shown as live.
fn restore_sessions(
    paths: &Paths,
    journal: &Journal,
) -> Result<BTreeMap<String, Arc<Session>>, String> {
    let Some(document) = read_json(&paths.sessions) else {
        if paths.sessions.exists() {
            return Err(format!(
                "{} is not valid JSON. Move it away to start a new authority.",
                paths.sessions.display()
            ));
        }
        return Ok(BTreeMap::new());
    };
    let records: Vec<SessionRecord> = serde_json::from_value(document["sessions"].clone())
        .map_err(|error| {
            format!(
                "{} is not a sessions file ({error}). Move it away to start a new authority.",
                paths.sessions.display()
            )
        })?;
    let mut sessions = BTreeMap::new();
    for mut record in records {
        if record.state.is_live() {
            let pid_running = i32::try_from(record.pid)
                .ok()
                .is_some_and(pty_posix::process_exists);
            journal.record(
                "stale_pid_rejected",
                json!({
                    "source": "sessions.json",
                    "session": record.name,
                    "instance_id": record.instance_id,
                    "pid": record.pid,
                    "pgid": record.pgid,
                    "recorded_state": record.state.as_str(),
                    "pid_running": pid_running,
                }),
            );
            record.reason = Some(format!(
                "authority {} recorded it as {}, and that authority is gone; pid {} is {}",
                record.authority_instance_id,
                record.state.as_str(),
                record.pid,
                if pid_running {
                    "in use, but not by a process this authority started"
                } else {
                    "not running"
                }
            ));
            record.state = SessionState::Stale;
        }
        sessions.insert(record.name.clone(), Arc::new(Session::restored(record)));
    }
    Ok(sessions)
}

fn load_or_create_token(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let token = text.trim();
            if token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                fs::set_permissions(path, Permissions::from_mode(0o600))
                    .map_err(|error| format!("Cannot make auth.token private: {error}"))?;
                return Ok(token.to_owned());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Cannot read auth.token: {error}")),
    }
    let token = random_hex(32).map_err(|error| format!("No random token: {error}"))?;
    write_private(path, token.as_bytes())
        .map_err(|error| format!("Cannot write auth.token: {error}"))?;
    Ok(token)
}

/// The redactor of this process's environment, which also knows the workspace token.
fn redactor_with(token: &str) -> Redactor {
    let mut environment: Vec<(String, Vec<u8>)> = std::env::vars_os()
        .flat_map(|(name, value)| {
            let name = name.to_string_lossy().into_owned();
            let lossy = value.to_string_lossy().into_owned().into_bytes();
            [(name.clone(), lossy), (name, value.into_encoded_bytes())]
        })
        .collect();
    environment.push((
        "MOLLY_WORKSPACE_TOKEN".to_owned(),
        token.as_bytes().to_vec(),
    ));
    Redactor::new(&environment, &WorkspaceEnv::Absent)
}

/// Compare without stopping at the first difference.
fn same_token(given: &str, expected: &str) -> bool {
    given.len() == expected.len()
        && given
            .bytes()
            .zip(expected.bytes())
            .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

fn write_line(mut stream: &UnixStream, value: &Value) -> io::Result<()> {
    let mut line = value.to_string();
    line.push('\n');
    stream.write_all(line.as_bytes())
}

/// A client that has closed its end, or sent more than its one request, is gone.
fn peer_gone(stream: &UnixStream) -> bool {
    !matches!(pty_posix::wait_readable(stream, 0), Ok(Readiness::Timeout))
}

/// A short, plain operation name for the journal. A request is not trusted to supply one.
fn op_name(request: &Value) -> String {
    match request["op"].as_str() {
        Some(op)
            if op.len() <= 16
                && op
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_') =>
        {
            op.to_owned()
        }
        _ => "unknown".to_owned(),
    }
}

fn session_name(request: &Value) -> Value {
    let name = request["name"]
        .as_str()
        .or_else(|| request["spec"]["name"].as_str());
    match name {
        Some(name) if model::valid_name(name) => json!(name),
        _ => Value::Null,
    }
}

impl Authority {
    fn sessions(&self) -> MutexGuard<'_, BTreeMap<String, Arc<Session>>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn identity(&self) -> Value {
        json!({
            "pid": self.pid,
            "instance_id": self.instance_id,
            "started_at_ms": self.started_at_ms,
            "socket": self.paths.socket,
        })
    }

    /// Write `sessions.json`. Called with no session locked.
    pub fn persist(&self) {
        let _persisting = self
            .persisting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let records: Vec<SessionRecord> = self
            .sessions()
            .values()
            .map(|session| session.record())
            .collect();
        let document = json!({"authority_instance_id": self.instance_id, "sessions": records});
        if let Err(error) = write_private(&self.paths.sessions, document.to_string().as_bytes()) {
            eprintln!("molly-core workspace: cannot write sessions.json: {error}");
        }
    }

    fn session(&self, name: &str) -> Result<Arc<Session>, Rejection> {
        self.sessions().get(name).cloned().ok_or_else(|| {
            Rejection::new(
                ErrorCode::SessionNotFound,
                format!("No session is named {name}."),
            )
        })
    }

    fn redacted_text(&self, bytes: &[u8]) -> String {
        String::from_utf8_lossy(&self.redactor.text(bytes)).into_owned()
    }

    fn handle(self: &Arc<Self>, stream: &UnixStream) {
        let _ = stream.set_read_timeout(Some(REQUEST_WAIT));
        let _ = stream.set_write_timeout(Some(WRITE_WAIT));
        let line = match protocol::read_line(&mut BufReader::new(stream)) {
            Ok(Some(line)) => line,
            Ok(None) => return,
            Err(error) => {
                let _ = write_line(
                    stream,
                    &Rejection::new(ErrorCode::BadRequest, error.to_string()).to_json(),
                );
                return;
            }
        };
        let response = match self.authorize(&line) {
            Err(rejection) => rejection.to_json(),
            Ok(Command::Attach { name, follow_ms }) => {
                self.attach(stream, &name, follow_ms);
                return;
            }
            Ok(Command::Shutdown) => {
                let response = self.shutdown();
                let _ = write_line(stream, &response);
                // Wake the accept loop so it sees `stopping`.
                let _ = UnixStream::connect(&self.paths.socket);
                return;
            }
            Ok(command) => match self.execute(command) {
                Ok(Value::Object(mut fields)) => {
                    fields.insert("ok".to_owned(), json!(true));
                    Value::Object(fields)
                }
                Ok(other) => json!({"ok": true, "result": other}),
                Err(rejection) => rejection.to_json(),
            },
        };
        let _ = write_line(stream, &response);
    }

    /// Check the token before anything else in the request is read.
    fn authorize(&self, line: &str) -> Result<Command, Rejection> {
        let request: Value = serde_json::from_str(line).unwrap_or(Value::Null);
        let reason = match request["token"].as_str() {
            Some(token) if same_token(token, &self.token) => None,
            Some(_) => Some("invalid"),
            None => Some("missing"),
        };
        if let Some(reason) = reason {
            self.journal.record(
                "unauthorized_attach",
                json!({"op": op_name(&request), "session": session_name(&request), "reason": reason}),
            );
            return Err(Rejection::new(
                ErrorCode::Unauthorized,
                if reason == "missing" {
                    "The request has no workspace token. Pass --token, or let the client read \
                     auth.token from the state directory."
                } else {
                    "The workspace token is wrong."
                },
            ));
        }
        serde_json::from_value(request)
            .map_err(|error| Rejection::new(ErrorCode::BadRequest, error.to_string()))
    }

    fn execute(self: &Arc<Self>, command: Command) -> Result<Value, Rejection> {
        match command {
            Command::Start { spec } => self.start(spec),
            Command::Input { name, data } => {
                let session = self.session(&name)?;
                session.write_input(data.as_bytes())?;
                self.journal.record(
                    "session_input",
                    json!({"session": name, "bytes": data.len()}),
                );
                Ok(json!({"session": name, "bytes": data.len()}))
            }
            Command::Resize { name, cols, rows } => {
                check_size(cols, rows)?;
                let (cols, rows) = self.session(&name)?.resize(cols, rows)?;
                self.journal.record(
                    "session_resized",
                    json!({"session": name, "cols": cols, "rows": rows}),
                );
                self.persist();
                Ok(json!({"session": name, "window": {"cols": cols, "rows": rows}}))
            }
            Command::Signal { name, signal } => {
                let number = match signal.trim_start_matches("SIG") {
                    "INT" => pty_posix::SIGINT,
                    "TERM" => pty_posix::SIGTERM,
                    "KILL" => pty_posix::SIGKILL,
                    _ => {
                        return Err(Rejection::new(
                            ErrorCode::BadRequest,
                            "--signal must be INT, TERM or KILL.",
                        ));
                    }
                };
                let pgid = self.session(&name)?.signal(number)?;
                self.journal.record(
                    "session_signaled",
                    json!({"session": name, "signal": signal, "pgid": pgid}),
                );
                Ok(json!({"session": name, "signal": signal, "pgid": pgid}))
            }
            Command::Restart {
                name,
                ready_timeout_ms,
            } => self.restart(&name, ready_timeout_ms),
            Command::Cancel { name } => self.cancel(&name),
            Command::Status { name: Some(name) } => Ok(json!({
                "authority": self.identity(),
                "session": self.session(&name)?.status_json(),
            })),
            Command::Status { name: None } => {
                let sessions: Vec<Value> = self
                    .sessions()
                    .values()
                    .map(|session| session.status_json())
                    .collect();
                Ok(json!({"authority": self.identity(), "sessions": sessions}))
            }
            Command::Journal { name } => journal::read(&self.paths.journal, name.as_deref())
                .map(|events| json!({"events": events}))
                .map_err(|error| Rejection::new(ErrorCode::Io, error.to_string())),
            Command::Attach { .. } | Command::Shutdown => Err(Rejection::new(
                ErrorCode::BadRequest,
                "This operation has its own handler.",
            )),
        }
    }

    fn refuse_while_stopping(&self) -> Result<(), Rejection> {
        if self.stopping.load(Ordering::Acquire) {
            return Err(Rejection::new(
                ErrorCode::Io,
                "The authority is shutting down.",
            ));
        }
        Ok(())
    }

    fn start(self: &Arc<Self>, spec: SessionSpec) -> Result<Value, Rejection> {
        self.refuse_while_stopping()?;
        let spec = checked(spec)?;
        {
            let sessions = self.sessions();
            refuse_live_name(&sessions, &spec.name)?;
            let mut edges: BTreeMap<String, Vec<String>> = sessions
                .iter()
                .map(|(name, session)| (name.clone(), session.spec.depends_on.clone()))
                .collect();
            edges.insert(spec.name.clone(), spec.depends_on.clone());
            if let Some(cycle) = graph::cycle_through(&spec.name, &edges) {
                return Err(Rejection::new(
                    ErrorCode::DependencyCycle,
                    format!(
                        "Starting {} would make a dependency cycle: {}.",
                        spec.name,
                        cycle.join(" -> ")
                    ),
                ));
            }
            if let Some(missing) = spec
                .depends_on
                .iter()
                .find(|dependency| !sessions.contains_key(*dependency))
            {
                return Err(Rejection::new(
                    ErrorCode::DependencyMissing,
                    format!(
                        "{} depends on {missing}, and no session has that name.",
                        spec.name
                    ),
                ));
            }
        }
        self.wait_for_dependencies(&spec)?;

        let session = {
            let mut sessions = self.sessions();
            refuse_live_name(&sessions, &spec.name)?;
            let lock = match &spec.worktree {
                Some(worktree) => Some(self.lock_worktree(&sessions, &spec.name, worktree)?),
                None => None,
            };
            let session = Arc::new(Session::new(spec, &self.instance_id, lock));
            session::launch(self, &session, 0, None)?;
            sessions.insert(session.spec.name.clone(), Arc::clone(&session));
            session
        };
        self.persist();
        if session.spec.ready_pattern.is_some() {
            self.await_ready(&session, session.spec.ready_timeout_ms)?;
        }
        Ok(json!({"session": session.status_json()}))
    }

    fn wait_for_dependencies(&self, spec: &SessionSpec) -> Result<(), Rejection> {
        if spec.depends_on.is_empty() {
            return Ok(());
        }
        self.journal.record(
            "session_waiting",
            json!({
                "session": spec.name,
                "depends_on": spec.depends_on,
                "timeout_ms": spec.ready_timeout_ms,
            }),
        );
        let deadline = Instant::now() + Duration::from_millis(spec.ready_timeout_ms);
        for dependency in &spec.depends_on {
            let session = self.session(dependency)?;
            let left = deadline.saturating_duration_since(Instant::now());
            match session.wait_dependency(left) {
                DependencyState::Satisfied => {}
                DependencyState::Waiting => {
                    return Err(Rejection::new(
                        ErrorCode::DependencyTimeout,
                        format!(
                            "{} waited {} ms for {dependency} to be ready.",
                            spec.name, spec.ready_timeout_ms
                        ),
                    ));
                }
                DependencyState::Unavailable(state) => {
                    return Err(Rejection::new(
                        ErrorCode::DependencyFailed,
                        format!(
                            "{} depends on {dependency}, which is {}.",
                            spec.name,
                            state.as_str()
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Lock `worktree` for session `name`. Refused, and journaled, while another session holds it.
    fn lock_worktree(
        &self,
        sessions: &BTreeMap<String, Arc<Session>>,
        name: &str,
        worktree: &Path,
    ) -> Result<WorktreeLock, Rejection> {
        let holder = sessions
            .values()
            .find(|session| session.holds_worktree(worktree))
            .map(|session| session.record());
        let lock = match holder {
            Some(_) => None,
            None => {
                let claim =
                    json!({"session": name, "authority": self.instance_id, "pid": self.pid});
                WorktreeLock::acquire(&self.paths.worktree_locks, worktree, &claim.to_string())
                    .map_err(|error| {
                        Rejection::new(ErrorCode::Io, format!("Cannot lock the worktree: {error}"))
                    })?
            }
        };
        if let Some(lock) = lock {
            return Ok(lock);
        }
        let message = match &holder {
            Some(holder) => format!(
                "Worktree {} is locked by session {} (pid {}, instance {}).",
                worktree.display(),
                holder.name,
                holder.pid,
                holder.instance_id
            ),
            None => format!(
                "Worktree {} is locked by another holder of its lock file.",
                worktree.display()
            ),
        };
        self.journal.record(
            "worktree_lock_rejected",
            json!({
                "session": name,
                "worktree": worktree,
                "holder": holder.as_ref().map(|holder| &holder.name),
                "holder_instance_id": holder.as_ref().map(|holder| &holder.instance_id),
                "holder_pid": holder.as_ref().map(|holder| holder.pid),
            }),
        );
        Err(Rejection::new(ErrorCode::WorktreeLocked, message))
    }

    fn await_ready(&self, session: &Session, timeout_ms: u64) -> Result<(), Rejection> {
        let name = &session.spec.name;
        match session.wait_ready(Duration::from_millis(timeout_ms)) {
            ReadyOutcome::Ready => Ok(()),
            ReadyOutcome::TimedOut => {
                let _ = session::stop(session, StopReason::ReadyTimeout);
                Err(Rejection::new(
                    ErrorCode::ReadyTimeout,
                    format!(
                        "{name} did not print its readiness pattern within {timeout_ms} ms. \
                         Its process group was stopped."
                    ),
                ))
            }
            ReadyOutcome::Ended(record) => Err(Rejection::new(
                ErrorCode::ExitedBeforeReady,
                format!(
                    "{name} is {} before it was ready (exit code {:?}, signal {:?}).",
                    record.state.as_str(),
                    record.exit_code,
                    record.exit_signal
                ),
            )),
        }
    }

    fn restart(
        self: &Arc<Self>,
        name: &str,
        ready_timeout_ms: Option<u64>,
    ) -> Result<Value, Rejection> {
        self.refuse_while_stopping()?;
        let session = self.session(name)?;
        if session.state() == SessionState::Stale {
            return Err(session::stale(name));
        }
        let timeout = ready_timeout_ms.unwrap_or(session.spec.ready_timeout_ms);
        if timeout == 0 || timeout > MAX_READY_TIMEOUT_MS {
            return Err(Rejection::new(
                ErrorCode::BadRequest,
                format!("--ready-timeout-ms must be between 1 and {MAX_READY_TIMEOUT_MS}."),
            ));
        }
        let _busy = session.claim()?;
        let old = session.record();
        let report = if old.state.is_live() {
            let report = session::stop(&session, StopReason::Restart)?;
            if !report.reaped {
                return Err(Rejection::new(
                    ErrorCode::ReapFailed,
                    format!(
                        "Process group {} of {name} did not end, so no new process was started.",
                        report.pgid
                    ),
                ));
            }
            Some(report)
        } else {
            None
        };
        if let Some(worktree) = &session.spec.worktree {
            if !session.has_worktree_lock() {
                let sessions = self.sessions();
                let lock = self.lock_worktree(&sessions, name, worktree)?;
                session.set_worktree_lock(lock);
            }
        }
        session::launch(
            self,
            &session,
            old.restarts + 1,
            Some(old.instance_id.clone()),
        )?;
        let new = session.record();
        let previous = json!({
            "instance_id": old.instance_id,
            "pid": old.pid,
            "pgid": old.pgid,
            "state": old.state.as_str(),
            "reaped": report.as_ref().is_none_or(|report| report.reaped),
            "escalated_to_kill": report.as_ref().is_some_and(|report| report.escalated_to_kill),
        });
        self.journal.record(
            "session_restarted",
            json!({
                "session": name,
                "previous": previous,
                "instance_id": new.instance_id,
                "pid": new.pid,
                "pgid": new.pgid,
                "restarts": new.restarts,
            }),
        );
        self.persist();
        if session.spec.ready_pattern.is_some() {
            self.await_ready(&session, timeout)?;
        }
        Ok(json!({"session": session.status_json(), "previous": previous}))
    }

    fn cancel(&self, name: &str) -> Result<Value, Rejection> {
        let session = self.session(name)?;
        let _busy = session.claim()?;
        let report = session::stop(&session, StopReason::Cancel)?;
        if !report.reaped {
            return Err(Rejection::new(
                ErrorCode::ReapFailed,
                format!(
                    "{name} was signaled, but process group {} did not end.",
                    report.pgid
                ),
            ));
        }
        Ok(json!({
            "session": session.status_json(),
            "pgid": report.pgid,
            "reaped": report.reaped,
            "escalated_to_kill": report.escalated_to_kill,
        }))
    }

    fn shutdown(&self) -> Value {
        self.stopping.store(true, Ordering::Release);
        let live: Vec<Arc<Session>> = self
            .sessions()
            .values()
            .filter(|session| session.state().is_live())
            .cloned()
            .collect();
        let stopped: Vec<Value> = thread::scope(|scope| {
            let stops: Vec<_> = live
                .iter()
                .map(|session| {
                    scope.spawn(move || (session, session::stop(session, StopReason::Shutdown)))
                })
                .collect();
            stops
                .into_iter()
                .filter_map(|stop| stop.join().ok())
                .map(|(session, outcome)| match outcome {
                    Ok(report) => json!({
                        "session": session.spec.name,
                        "pgid": report.pgid,
                        "reaped": report.reaped,
                        "escalated_to_kill": report.escalated_to_kill,
                    }),
                    Err(rejection) => json!({
                        "session": session.spec.name,
                        "error": rejection.code.as_str(),
                        "message": rejection.message,
                    }),
                })
                .collect()
        });
        json!({"ok": true, "authority": self.identity(), "stopped": stopped})
    }

    /// Send the retained output, then with `follow_ms` the new output as it arrives. The client
    /// may leave at any time; the session keeps running.
    fn attach(&self, stream: &UnixStream, name: &str, follow_ms: u64) {
        let session = match self.session(name) {
            Ok(session) if session.state() == SessionState::Stale => {
                let _ = write_line(stream, &session::stale(name).to_json());
                return;
            }
            Ok(session) => session,
            Err(rejection) => {
                let _ = write_line(stream, &rejection.to_json());
                return;
            }
        };
        let client = self.clients.fetch_add(1, Ordering::Relaxed) + 1;
        self.journal.record(
            "client_attached",
            json!({
                "session": name,
                "client": client,
                "instance_id": session.record().instance_id,
                "follow_ms": follow_ms,
            }),
        );
        let (bytes, end, stats) = session.snapshot();
        let first = json!({
            "ok": true,
            "client": client,
            "session": session.status_json(),
            "scrollback": {
                "capacity_bytes": stats.capacity_bytes,
                "retained_bytes": stats.retained_bytes,
                "dropped_bytes": stats.dropped_bytes,
                "total_bytes": stats.total_bytes,
                "text": self.redacted_text(&bytes),
            },
        });
        let (reason, skipped) = if write_line(stream, &first).is_err() {
            ("peer_closed", 0)
        } else if follow_ms == 0 {
            ("snapshot", 0)
        } else {
            self.follow(stream, &session, end, Duration::from_millis(follow_ms))
        };
        let _ = write_line(
            stream,
            &json!({"event": "detached", "reason": reason, "skipped_bytes": skipped}),
        );
        self.journal.record(
            "client_detached",
            json!({"session": name, "client": client, "reason": reason, "skipped_bytes": skipped}),
        );
    }

    /// Whole lines only, so that a secret is never split between two redacted pieces.
    fn follow(
        &self,
        stream: &UnixStream,
        session: &Session,
        mut offset: u64,
        limit: Duration,
    ) -> (&'static str, u64) {
        let deadline = Instant::now() + limit;
        let mut pending = Vec::new();
        let mut skipped_total = 0;
        let reason = loop {
            if peer_gone(stream) {
                break "peer_closed";
            }
            let now = Instant::now();
            if now >= deadline {
                break "follow_elapsed";
            }
            session.wait_for_output(offset, (deadline - now).min(FOLLOW_STEP));
            let (bytes, skipped, end, live) = session.output_since(offset);
            offset = end;
            skipped_total += skipped;
            pending.extend_from_slice(&bytes);
            if let Some(newline) = pending.iter().rposition(|&byte| byte == b'\n') {
                let lines: Vec<u8> = pending.drain(..=newline).collect();
                let event = json!({"event": "output", "text": self.redacted_text(&lines)});
                if write_line(stream, &event).is_err() {
                    break "peer_closed";
                }
            }
            if !live && bytes.is_empty() {
                break "session_ended";
            }
        };
        if !pending.is_empty() {
            let _ = write_line(
                stream,
                &json!({"event": "output", "text": self.redacted_text(&pending)}),
            );
        }
        (reason, skipped_total)
    }
}

fn refuse_live_name(
    sessions: &BTreeMap<String, Arc<Session>>,
    name: &str,
) -> Result<(), Rejection> {
    match sessions.get(name) {
        Some(session) if session.state().is_live() => Err(Rejection::new(
            ErrorCode::SessionExists,
            format!(
                "A session named {name} is {}. Cancel it first, or pick another name.",
                session.state().as_str()
            ),
        )),
        _ => Ok(()),
    }
}

fn check_size(cols: u16, rows: u16) -> Result<(), Rejection> {
    if (1..=1000).contains(&cols) && (1..=1000).contains(&rows) {
        Ok(())
    } else {
        Err(Rejection::new(
            ErrorCode::BadRequest,
            "--cols and --rows must be between 1 and 1000.",
        ))
    }
}

/// The spec with its directories made canonical, or the first thing wrong with it.
fn checked(mut spec: SessionSpec) -> Result<SessionSpec, Rejection> {
    let bad = |message: String| Rejection::new(ErrorCode::BadRequest, message);
    if !model::valid_name(&spec.name) {
        return Err(bad(format!(
            "--name must be 1 to {} letters, digits, '.', '_' or '-', and not start with '.'.",
            model::NAME_MAX
        )));
    }
    if spec.command.is_empty() || spec.command[0].is_empty() {
        return Err(bad("Give the command after --.".to_owned()));
    }
    check_size(spec.cols, spec.rows)?;
    if !(MIN_CAPACITY..=MAX_CAPACITY).contains(&spec.max_scrollback_bytes) {
        return Err(bad(format!(
            "--max-scrollback-bytes must be between {MIN_CAPACITY} and {MAX_CAPACITY}."
        )));
    }
    if spec.ready_pattern.as_deref() == Some("") {
        return Err(bad("--ready-pattern cannot be empty.".to_owned()));
    }
    if spec.ready_timeout_ms == 0 || spec.ready_timeout_ms > MAX_READY_TIMEOUT_MS {
        return Err(bad(format!(
            "--ready-timeout-ms must be between 1 and {MAX_READY_TIMEOUT_MS}."
        )));
    }
    if let Some(bad_name) = spec
        .depends_on
        .iter()
        .find(|dependency| !model::valid_name(dependency))
    {
        return Err(bad(format!(
            "--depends-on {bad_name} is not a session name."
        )));
    }
    spec.depends_on.sort();
    spec.depends_on.dedup();
    spec.cwd = directory(&spec.cwd, "--cwd")?;
    spec.worktree = match &spec.worktree {
        Some(worktree) => Some(directory(worktree, "--worktree")?),
        None => None,
    };
    Ok(spec)
}

fn directory(path: &Path, flag: &str) -> Result<std::path::PathBuf, Rejection> {
    let canonical = fs::canonicalize(path).map_err(|error| {
        Rejection::new(
            ErrorCode::BadRequest,
            format!("{flag} {}: {error}", path.display()),
        )
    })?;
    if !canonical.is_dir() {
        return Err(Rejection::new(
            ErrorCode::BadRequest,
            format!("{flag} {} is not a directory.", path.display()),
        ));
    }
    Ok(canonical)
}
