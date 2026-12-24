//! Durable storage for MOLLY-FLOW runs: one directory per run under a root.
//!
//! ```text
//! <root>/<run_id>/workflow.yaml    the workflow bytes, written once
//! <root>/<run_id>/criteria.frozen  the frozen acceptance criteria, written once
//! <root>/<run_id>/pinned.json      the PinnedDefinition, written once
//! <root>/<run_id>/state.json       the WorkflowRunRecord, replaced atomically
//! <root>/<run_id>/lease.json       the LeaseContract, replaced atomically
//! <root>/<run_id>/trace.jsonl      TraceLine records, append-only
//! ```
//!
//! A run never reads the workflow file it was created from again. [`FlowStore::load_run`]
//! reads the pinned copy and checks every digest, so an edited source file cannot change a
//! run, and a changed pinned copy stops it.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use molly_verify::sha256_hex;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::FlowError;
use super::contract::{LeaseContract, PinnedDefinition, TraceEvent, TraceLine, WorkflowRunRecord};
use super::loader::{Flow, load_flow, policy_sha256};
use super::schema::SUPPORTED_POLICY_VERSION;

pub const WORKFLOW_FILE: &str = "workflow.yaml";
pub const CRITERIA_FILE: &str = "criteria.frozen";
pub const PINNED_FILE: &str = "pinned.json";
pub const STATE_FILE: &str = "state.json";
pub const LEASE_FILE: &str = "lease.json";
pub const TRACE_FILE: &str = "trace.jsonl";
const LOCK_FILE: &str = "lease.lock";

/// A lock file older than this was left by a process that died inside the lock.
const STALE_LOCK: Duration = Duration::from_secs(10);
const LOCK_WAIT: Duration = Duration::from_secs(30);

static WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Seconds since the Unix epoch, from the local clock.
#[must_use]
pub fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// A run read back from its directory, with its pinned workflow checked and loaded.
#[derive(Debug, Clone)]
pub struct LoadedRun {
    pub record: WorkflowRunRecord,
    pub flow: Flow,
}

/// Run directories under one root.
#[derive(Debug, Clone)]
pub struct FlowStore {
    root: PathBuf,
}

fn store_error(context: impl std::fmt::Display) -> impl Fn(std::io::Error) -> FlowError {
    move |error| FlowError::Store(format!("{context}: {error}"))
}

impl FlowStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The directory of a run. The id is checked before it becomes a path.
    ///
    /// # Errors
    ///
    /// [`FlowError::Store`] when the run id is not 1 to 100 characters of `a-z`, `0-9` and `-`.
    pub fn run_dir(&self, run_id: &str) -> Result<PathBuf, FlowError> {
        crate::runid::valid(run_id).map_err(|error| FlowError::Store(error.to_string()))?;
        Ok(self.root.join(run_id))
    }

    fn existing_run_dir(&self, run_id: &str) -> Result<PathBuf, FlowError> {
        let dir = self.run_dir(run_id)?;
        if dir.is_dir() {
            Ok(dir)
        } else {
            Err(FlowError::NotFound(format!(
                "no run {run_id} under {}",
                self.root.display()
            )))
        }
    }

    /// Create a run from a workflow file. The file is read once, here.
    ///
    /// # Errors
    ///
    /// The errors of [`FlowStore::create_run_from_bytes`], or [`FlowError::Store`] when the
    /// file cannot be read.
    pub fn create_run(
        &self,
        run_id: &str,
        task_id: &str,
        workflow_path: &Path,
        criteria: &[u8],
    ) -> Result<WorkflowRunRecord, FlowError> {
        let bytes = std::fs::read(workflow_path).map_err(store_error(workflow_path.display()))?;
        self.create_run_from_bytes(run_id, task_id, &bytes, criteria)
    }

    /// Create a run and pin the workflow bytes, the policy and the frozen criteria in its
    /// directory. The workflow is checked first, so a refused workflow leaves nothing behind.
    ///
    /// # Errors
    ///
    /// [`FlowError::Parse`] or [`FlowError::Policy`] for the workflow, [`FlowError::Store`]
    /// when the run exists already, the ids are not valid, the criteria are empty, or a
    /// file cannot be written.
    pub fn create_run_from_bytes(
        &self,
        run_id: &str,
        task_id: &str,
        workflow_yaml: &[u8],
        criteria: &[u8],
    ) -> Result<WorkflowRunRecord, FlowError> {
        let dir = self.run_dir(run_id)?;
        if task_id.trim().is_empty() {
            return Err(FlowError::Store("a run needs a task id".to_owned()));
        }
        if criteria.is_empty() {
            return Err(FlowError::Store(
                "a run needs frozen acceptance criteria to be judged against".to_owned(),
            ));
        }
        let flow = load_flow(workflow_yaml)?;
        let yaml = String::from_utf8(workflow_yaml.to_vec())
            .map_err(|error| FlowError::Parse(error.to_string()))?;
        let pinned = PinnedDefinition {
            workflow_name: flow.definition.name.clone(),
            workflow_version: flow.definition.version,
            workflow_sha256: sha256_hex(workflow_yaml),
            policy_version: flow.definition.policy_version.clone(),
            policy_sha256: policy_sha256(),
            criteria_sha256: sha256_hex(criteria),
            workflow_yaml: yaml,
        };

        std::fs::create_dir_all(&self.root).map_err(store_error(self.root.display()))?;
        match std::fs::create_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(FlowError::Store(format!("run {run_id} exists already")));
            }
            Err(error) => return Err(store_error(dir.display())(error)),
        }
        write_once(&dir.join(WORKFLOW_FILE), workflow_yaml)?;
        write_once(&dir.join(CRITERIA_FILE), criteria)?;
        write_once(&dir.join(PINNED_FILE), &to_json(&pinned)?)?;

        let record = WorkflowRunRecord::new(run_id, task_id, pinned.clone());
        write_atomic(&dir.join(STATE_FILE), &to_json(&record)?).map_err(store_error(STATE_FILE))?;
        let created = TraceLine {
            seq: 0,
            run_id: run_id.to_owned(),
            event: TraceEvent::RunCreated {
                workflow_name: pinned.workflow_name,
                workflow_sha256: pinned.workflow_sha256,
                policy_version: pinned.policy_version,
                policy_sha256: pinned.policy_sha256,
                criteria_sha256: pinned.criteria_sha256,
            },
        };
        append_trace(&dir, &[created])?;
        Ok(record)
    }

    /// Read a run and its pinned workflow, and check every pin. Any mismatch fails closed.
    ///
    /// # Errors
    ///
    /// [`FlowError::NotFound`] for a missing run, [`FlowError::Pin`] when a pinned file,
    /// digest or the policy differs from what the run was created with, and the errors of
    /// [`load_flow`] when the pinned workflow no longer loads.
    pub fn load_run(&self, run_id: &str) -> Result<LoadedRun, FlowError> {
        let dir = self.existing_run_dir(run_id)?;
        let record: WorkflowRunRecord = read_json(&dir.join(STATE_FILE))?;
        let pinned: PinnedDefinition = read_json(&dir.join(PINNED_FILE))?;
        let pin = |message: &str| Err(FlowError::Pin(format!("run {run_id}: {message}")));

        if record.run_id != run_id {
            return pin("state.json belongs to another run");
        }
        if record.pinned != pinned {
            return pin("state.json and pinned.json disagree about what the run is pinned to");
        }
        let yaml = std::fs::read(dir.join(WORKFLOW_FILE)).map_err(store_error(WORKFLOW_FILE))?;
        if sha256_hex(&yaml) != pinned.workflow_sha256 {
            return pin("workflow.yaml changed after the run was created");
        }
        if pinned.workflow_yaml.as_bytes() != yaml.as_slice() {
            return pin("the pinned workflow text differs from workflow.yaml");
        }
        if pinned.policy_version != SUPPORTED_POLICY_VERSION {
            return pin("the run was created under another policy version");
        }
        if pinned.policy_sha256 != policy_sha256() {
            return pin("the mandatory policy changed after the run was created");
        }
        let criteria =
            std::fs::read(dir.join(CRITERIA_FILE)).map_err(store_error(CRITERIA_FILE))?;
        if sha256_hex(&criteria) != pinned.criteria_sha256 {
            return pin("the frozen acceptance criteria changed after the run was created");
        }
        let flow = load_flow(&yaml)?;
        if flow.definition.name != pinned.workflow_name
            || flow.definition.version != pinned.workflow_version
            || flow.definition.policy_version != pinned.policy_version
        {
            return pin("the pinned workflow does not match its name, version or policy version");
        }
        Ok(LoadedRun { record, flow })
    }

    /// Check that `criteria` are the frozen acceptance criteria of a run.
    ///
    /// # Errors
    ///
    /// [`FlowError::Pin`] when the digests differ, and the errors of [`FlowStore::load_run`].
    pub fn check_criteria(&self, run_id: &str, criteria: &[u8]) -> Result<(), FlowError> {
        let loaded = self.load_run(run_id)?;
        if sha256_hex(criteria) == loaded.record.pinned.criteria_sha256 {
            Ok(())
        } else {
            Err(FlowError::Pin(format!(
                "run {run_id}: these acceptance criteria are not the frozen ones"
            )))
        }
    }

    /// The run's lease, if it has one.
    ///
    /// # Errors
    ///
    /// [`FlowError::Store`] when `lease.json` cannot be read or is corrupt. A corrupt lease
    /// is not read as "no lease", because that would let a second holder in.
    pub fn lease(&self, run_id: &str) -> Result<Option<LeaseContract>, FlowError> {
        let dir = self.existing_run_dir(run_id)?;
        read_lease(&dir)
    }

    /// Take the run's lease.
    ///
    /// # Errors
    ///
    /// [`FlowError::Lease`] when another holder has a live lease, and store errors.
    pub fn acquire_lease(
        &self,
        run_id: &str,
        holder: &str,
        now_s: u64,
        ttl_s: u64,
    ) -> Result<LeaseContract, FlowError> {
        let dir = self.existing_run_dir(run_id)?;
        let _lock = DirLock::take(&dir)?;
        let current = read_lease(&dir)?;
        let lease = LeaseContract::acquire(current.as_ref(), run_id, holder, now_s, ttl_s)
            .map_err(FlowError::Lease)?;
        write_atomic(&dir.join(LEASE_FILE), &to_json(&lease)?).map_err(store_error(LEASE_FILE))?;
        Ok(lease)
    }

    /// Extend a live lease.
    ///
    /// # Errors
    ///
    /// [`FlowError::Lease`] when the lease expired or was replaced, and store errors.
    pub fn renew_lease(
        &self,
        lease: &LeaseContract,
        now_s: u64,
        ttl_s: u64,
    ) -> Result<LeaseContract, FlowError> {
        let dir = self.existing_run_dir(&lease.run_id)?;
        let _lock = DirLock::take(&dir)?;
        let current = read_lease(&dir)?;
        let renewed = lease
            .renew(current.as_ref(), now_s, ttl_s)
            .map_err(FlowError::Lease)?;
        write_atomic(&dir.join(LEASE_FILE), &to_json(&renewed)?)
            .map_err(store_error(LEASE_FILE))?;
        Ok(renewed)
    }

    /// End a lease now.
    ///
    /// # Errors
    ///
    /// [`FlowError::Lease`] when the lease expired or was replaced, and store errors.
    pub fn release_lease(&self, lease: &LeaseContract, now_s: u64) -> Result<(), FlowError> {
        let dir = self.existing_run_dir(&lease.run_id)?;
        let _lock = DirLock::take(&dir)?;
        let current = read_lease(&dir)?;
        let released = lease
            .release(current.as_ref(), now_s)
            .map_err(FlowError::Lease)?;
        write_atomic(&dir.join(LEASE_FILE), &to_json(&released)?).map_err(store_error(LEASE_FILE))
    }

    /// Check that a lease still authorizes writes.
    ///
    /// # Errors
    ///
    /// [`FlowError::Lease`] when it does not, and store errors.
    pub fn check_fence(&self, lease: &LeaseContract, now_s: u64) -> Result<(), FlowError> {
        let dir = self.existing_run_dir(&lease.run_id)?;
        let current = read_lease(&dir)?;
        lease
            .check_fence(current.as_ref(), now_s)
            .map_err(FlowError::Lease)
    }

    /// Replace `state.json` and append trace lines, as the holder of `lease`. A holder whose
    /// lease expired or was replaced writes nothing.
    ///
    /// # Errors
    ///
    /// [`FlowError::Lease`] for a lost lease, [`FlowError::Store`] for I/O.
    pub fn commit(
        &self,
        lease: &LeaseContract,
        now_s: u64,
        record: &WorkflowRunRecord,
        trace: &[TraceLine],
    ) -> Result<(), FlowError> {
        let dir = self.existing_run_dir(&lease.run_id)?;
        if record.run_id != lease.run_id {
            return Err(FlowError::Lease(super::contract::LeaseRejection::NotHeld));
        }
        let _lock = DirLock::take(&dir)?;
        let current = read_lease(&dir)?;
        lease
            .check_fence(current.as_ref(), now_s)
            .map_err(FlowError::Lease)?;
        write_atomic(&dir.join(STATE_FILE), &to_json(record)?).map_err(store_error(STATE_FILE))?;
        append_trace(&dir, trace)
    }

    /// Every complete line of a run's `trace.jsonl`. A torn last line, left by a crash in the
    /// middle of an append, is not returned.
    ///
    /// # Errors
    ///
    /// [`FlowError::Store`] when the file cannot be read or a complete line is not a trace
    /// line.
    pub fn read_trace(&self, run_id: &str) -> Result<Vec<TraceLine>, FlowError> {
        let dir = self.existing_run_dir(run_id)?;
        let text = match std::fs::read_to_string(dir.join(TRACE_FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(store_error(TRACE_FILE)(error)),
        };
        let complete = text.rfind('\n').map_or("", |end| &text[..end]);
        complete
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str(line)
                    .map_err(|error| FlowError::Store(format!("{TRACE_FILE}: {error}")))
            })
            .collect()
    }
}

fn to_json<T: Serialize>(value: &T) -> Result<Vec<u8>, FlowError> {
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| FlowError::Store(format!("encode: {error}")))?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, FlowError> {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let bytes = std::fs::read(path).map_err(store_error(&name))?;
    serde_json::from_slice(&bytes).map_err(|error| FlowError::Pin(format!("{name}: {error}")))
}

fn read_lease(dir: &Path) -> Result<Option<LeaseContract>, FlowError> {
    match std::fs::read(dir.join(LEASE_FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| {
            FlowError::Store("lease.json is corrupt; refusing to treat it as no lease".to_owned())
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(store_error(LEASE_FILE)(error)),
    }
}

/// Write a file that must not exist yet.
fn write_once(path: &Path, bytes: &[u8]) -> Result<(), FlowError> {
    let context = path.display().to_string();
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(store_error(&context))?;
    file.write_all(bytes).map_err(store_error(&context))?;
    file.sync_all().map_err(store_error(&context))
}

/// Write `bytes` to `path` so a reader sees the old file or the new one, never a mix. Each
/// write has its own temporary file (`<name>.tmp.<pid>.<counter>`), so two writers never
/// share one.
///
/// # Errors
///
/// The I/O error when the temporary file cannot be written, synced or renamed.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let counter = WRITE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_file_name(format!("{name}.tmp.{}.{counter}", std::process::id()));

    let written = write_and_rename(&temp, path, bytes);
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written?;

    if let Some(parent) = path.parent() {
        // Persist the rename. Directory fsync is best effort on some filesystems.
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

fn write_and_rename(temp: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temp, path)
}

fn append_trace(dir: &Path, lines: &[TraceLine]) -> Result<(), FlowError> {
    if lines.is_empty() {
        return Ok(());
    }
    let mut buffer = Vec::new();
    for line in lines {
        serde_json::to_writer(&mut buffer, line)
            .map_err(|error| FlowError::Store(format!("encode trace: {error}")))?;
        buffer.push(b'\n');
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(TRACE_FILE))
        .map_err(store_error(TRACE_FILE))?;
    file.write_all(&buffer).map_err(store_error(TRACE_FILE))?;
    file.sync_data().map_err(store_error(TRACE_FILE))
}

/// A short critical section across processes: `lease.lock`, created exclusively and removed
/// on drop.
struct DirLock {
    path: PathBuf,
}

impl DirLock {
    fn take(dir: &Path) -> Result<Self, FlowError> {
        let path = dir.join(LOCK_FILE);
        let started = Instant::now();
        loop {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(Self { path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&path)
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|modified| modified.elapsed().ok())
                        .is_some_and(|age| age > STALE_LOCK);
                    if stale {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    if started.elapsed() > LOCK_WAIT {
                        return Err(FlowError::Store(format!(
                            "{LOCK_FILE} is held by another process"
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => return Err(store_error(LOCK_FILE)(error)),
            }
        }
    }
}

impl Drop for DirLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
