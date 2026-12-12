//! Local durable execution for the standalone Rust loop (MME-9526).
//!
//! Molly keeps one run's state in a directory, so a run killed with `kill -9` can be
//! restarted and carry on. Nothing here needs a server, a database or MME-9416.
//!
//! The vocabulary mirrors the Logres execution-state contract (`docs/execution-state.md`
//! in `sifrious/dep-logres`), as a portable contract only. Molly does not import Logres
//! and is not a second scheduler:
//!
//! - A **Run** (`run:<id>`) is one logical execution. It has one **Attempt**
//!   (`attempt:<id>:1`). After a crash, the expired Attempt is reclaimed with a new
//!   **Lease** (`lease:<id>:<epoch>`). Logres allows this "reclaim the same non-terminal
//!   Attempt" policy. Model and repair tries inside the loop are *patch attempts*, a
//!   different thing.
//! - At most one active Lease authorizes execution. Acquiring a held, unexpired Lease
//!   fails with `already_leased`. A holder whose Lease was taken over or expired gets
//!   `lease_expired` or `foreign_lease` at its next fenced step, and stops.
//! - The lease token is a secret. It lives only in `lease.json` (mode 0600) and is
//!   never copied into `run.json`, checkpoints or evidence.
//! - `run.json` carries a `version` that rises on every save, like Logres's
//!   compare-and-swap version. Lease mutations take a lock file, so they are atomic
//!   across processes on one host.
//!
//! What is durable:
//! - `checkpoints.jsonl`: append-only and fsynced. A torn last line from a crash is
//!   discarded on reopen, and the discard is recorded.
//! - `receipts/*.json`: written atomically (temp file, fsync, rename), keyed by
//!   idempotency key. A model request that already has a receipt is never sent again.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use molly_verify::sha256_hex;
use serde_json::{Value, json};

/// Milliseconds since the Unix epoch, from the local clock.
#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Write `bytes` to `path` so a reader sees the old file or the new one, never a mix.
///
/// # Errors
///
/// Returns the I/O error when the temp file cannot be written, synced or renamed.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&temp, path)?;

    if let Some(parent) = path.parent() {
        // Persist the rename. Directory fsync is best effort on some filesystems.
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
    }

    Ok(())
}

/// Journals and checkpoint logs must not grow without bound on a local disk.
pub const JOURNAL_MAX_BYTES: u64 = 32 * 1024 * 1024;
pub const CHECKPOINTS_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Read a regular file, or `None` if it is missing. A symlink is refused so a run
/// cannot be pointed at a file outside the state directory.
pub(crate) fn read_existing_regular(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
        Ok(meta) if meta.file_type().is_symlink() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "{} is a symlink; refusing to follow it",
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned()
                )
            ),
        )),
        Ok(meta) if !meta.is_file() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "{} is not a regular file",
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned()
                )
            ),
        )),
        Ok(_) => Ok(Some(std::fs::read_to_string(path)?)),
    }
}

/// Refuse when the file is already over `cap`, or when writing `adding` more
/// bytes would put it over `cap`. `adding` is 0 for open/verify, so a file of
/// exactly `cap` bytes can still be read and replayed.
pub(crate) fn refuse_if_over_size(
    path: &Path,
    cap: u64,
    adding: u64,
    what: &str,
) -> std::io::Result<()> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{what} is a symlink; refusing to follow it"),
        ));
    }
    if meta.len() > cap || meta.len().saturating_add(adding) > cap {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{what} is over {cap} bytes; refusing to open or append"),
        ));
    }
    Ok(())
}

/// Create `path` as a real directory, or use it if it already is one. A symlink
/// is refused so receipts or work cannot be pointed outside the run directory.
pub(crate) fn ensure_real_dir(path: &Path, what: &str) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir_all(path),
        Err(error) => Err(error),
        Ok(meta) if meta.file_type().is_symlink() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{what} is a symlink; refusing to follow it"),
        )),
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{what} is not a directory"),
        )),
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// A receipt file stem: 1 to 100 characters of `A-Z`, `a-z`, `0-9`, `-` or `_`.
///
/// The name is joined under `receipts/`, so a separator, `..`, or an absolute path
/// would leave the run directory. Those are refused here, even if a caller already
/// derived a name from a trusted command.
#[must_use]
pub fn valid_receipt_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// One run's state directory.
#[derive(Debug, Clone)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    /// Open (creating if needed) the state directory for one run.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the directories cannot be created.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        ensure_real_dir(&dir.join("receipts"), "receipts")?;
        ensure_real_dir(&dir.join("work"), "work")?;

        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }

    /// The current run state (`run.json`), if the run has started.
    ///
    /// A missing file is `None`. A file that exists but cannot be parsed is an
    /// error, not `None`: treating a truncated concluded `run.json` as missing
    /// would start a new epoch instead of refusing.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the file cannot be read, or
    /// [`std::io::ErrorKind::InvalidData`] when it is not JSON.
    pub fn load_state(dir: &Path) -> std::io::Result<Option<Value>> {
        match std::fs::read(dir.join("run.json")) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
            Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|error| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("run.json is unreadable; refusing to treat it as missing: {error}"),
                )
            }),
        }
    }

    /// The current run state when it is present and valid.
    #[must_use]
    pub fn state(&self) -> Option<Value> {
        Self::load_state(&self.dir).ok().flatten()
    }

    /// Save the run state, raising its `version`.
    ///
    /// # Errors
    ///
    /// Returns the I/O error from [`write_atomic`].
    pub fn save_state(&self, state: &mut Value) -> std::io::Result<()> {
        let version = state["version"].as_u64().unwrap_or(0) + 1;
        state["version"] = json!(version);
        state["updated_at_ms"] = json!(now_ms());
        write_atomic(
            &self.dir.join("run.json"),
            &serde_json::to_vec_pretty(state).unwrap_or_default(),
        )
    }

    /// A receipt by name, if it was written.
    #[must_use]
    pub fn receipt(&self, name: &str) -> Option<Value> {
        read_json(&self.dir.join("receipts").join(format!("{name}.json")))
    }

    /// Write a receipt atomically.
    ///
    /// # Errors
    ///
    /// Returns the I/O error from [`write_atomic`], or
    /// [`std::io::ErrorKind::InvalidInput`] when `name` is not a plain file name.
    pub fn put_receipt(&self, name: &str, receipt: &Value) -> std::io::Result<()> {
        if !valid_receipt_name(name) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("receipt name {name:?} is not a plain file name"),
            ));
        }
        ensure_real_dir(&self.dir.join("receipts"), "receipts")?;
        write_atomic(
            &self.dir.join("receipts").join(format!("{name}.json")),
            &serde_json::to_vec_pretty(receipt).unwrap_or_default(),
        )
    }

    /// Every receipt whose name starts with `prefix`, sorted by name.
    #[must_use]
    pub fn receipts(&self, prefix: &str) -> Vec<(String, Value)> {
        let mut found: Vec<(String, Value)> = std::fs::read_dir(self.dir.join("receipts"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let stem = name.strip_suffix(".json")?.to_owned();
                (stem.starts_with(prefix) && !name.starts_with('.'))
                    .then(|| read_json(&entry.path()).map(|value| (stem, value)))?
            })
            .collect();
        found.sort_by(|left, right| left.0.cmp(&right.0));
        found
    }
}

/// The append-only checkpoint log. Each line is fsynced before the step it records
/// is treated as done.
#[derive(Debug)]
pub struct Checkpoints {
    path: PathBuf,
    file: File,
    seq: usize,
    epoch: u64,
}

impl Checkpoints {
    /// Open the log for appending under `epoch`, discarding a torn last line.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the log cannot be read or opened.
    pub fn open(store: &Store, epoch: u64) -> std::io::Result<Self> {
        let path = store.dir.join("checkpoints.jsonl");
        refuse_if_over_size(&path, CHECKPOINTS_MAX_BYTES, 0, "checkpoints.jsonl")?;
        let text = read_existing_regular(&path)?.unwrap_or_default();

        // Only the last line can be torn by a crash: a write that never finished has no
        // newline. A bad line anywhere else is corruption, and dropping it would also drop
        // every line after it, including model requests that were already paid for. So
        // that fails loudly and the file is left exactly as it is.
        let mut complete = Vec::new();
        let mut torn = None;
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        for (index, line) in lines.iter().enumerate() {
            let terminated = line.ends_with('\n');
            let parses = serde_json::from_str::<Value>(line.trim_end()).is_ok();
            if terminated && parses {
                complete.push(*line);
            } else if !terminated && index + 1 == lines.len() {
                torn = Some(line.len());
            } else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "checkpoints_corrupt: line {} of checkpoints.jsonl is not a complete JSON record and {} line(s) follow it; refusing to drop them",
                        index + 1,
                        lines.len() - index - 1
                    ),
                ));
            }
        }

        if torn.is_some() {
            write_atomic(&path, complete.concat().as_bytes())?;
        }

        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let mut log = Self {
            path,
            file,
            seq: complete.len(),
            epoch,
        };

        if let Some(bytes) = torn {
            log.append("checkpoint.torn_tail_discarded", &json!({"bytes": bytes}))?;
        }

        Ok(log)
    }

    /// Append one checkpoint and fsync it.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the line cannot be written or synced.
    pub fn append(&mut self, kind: &str, data: &Value) -> std::io::Result<()> {
        let line = json!({
            "seq": self.seq,
            "epoch": self.epoch,
            "at_ms": now_ms(),
            "event": kind,
            "data": data,
        });
        let adding = u64::try_from(line.to_string().len().saturating_add(1)).unwrap_or(u64::MAX);
        refuse_if_over_size(
            &self.path,
            CHECKPOINTS_MAX_BYTES,
            adding,
            "checkpoints.jsonl",
        )?;
        self.file.write_all(format!("{line}\n").as_bytes())?;
        self.file.sync_data()?;
        self.seq += 1;

        Ok(())
    }

    /// Every checkpoint written so far.
    #[must_use]
    pub fn all(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.path)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}

/// Why a lease could not be acquired or kept. The codes match Logres's rejections.
#[derive(Debug, Clone)]
pub enum LeaseError {
    /// Another live holder has the lease (`already_leased`).
    AlreadyLeased {
        holder: Value,
        expires_at_ms: u64,
    },
    /// This holder's lease expired or was taken over (`lease_expired`, `foreign_lease`).
    Lost(&'static str),
    Io(String),
}

impl LeaseError {
    /// The structured rejection code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            LeaseError::AlreadyLeased { .. } => "already_leased",
            LeaseError::Lost(code) => code,
            LeaseError::Io(_) => "lease_io_error",
        }
    }
}

impl std::fmt::Display for LeaseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LeaseError::AlreadyLeased {
                holder,
                expires_at_ms,
            } => write!(
                formatter,
                "already_leased: held by {holder} until {expires_at_ms}"
            ),
            LeaseError::Lost(code) => {
                write!(formatter, "{code}: this process no longer holds the lease")
            }
            LeaseError::Io(message) => write!(formatter, "lease_io_error: {message}"),
        }
    }
}

fn lease_io<E: std::fmt::Display>(error: E) -> LeaseError {
    LeaseError::Io(error.to_string())
}

impl Lease {
    /// Read `lease.json` if it is there, without creating `receipts/` or `work/`.
    ///
    /// A missing file is no lease. A file that cannot be read, is not JSON, or
    /// lacks the fields a lease has is [`LeaseError::Io`], never "no lease".
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::Io`] when the file is present and unreadable or corrupt.
    pub fn inspect(dir: &Path) -> Result<Option<Value>, LeaseError> {
        read_lease(&dir.join("lease.json"))
    }
}

/// Read `lease.json`. A missing file is no lease. A file that cannot be read, is not
/// JSON, or lacks the fields a lease has is an error: reading it as "no lease" would
/// let a second holder take over a run whose first holder may still be working, and
/// repeat its model request.
fn read_lease(path: &Path) -> Result<Option<Value>, LeaseError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(lease_io(error)),
    };
    let corrupt =
        || LeaseError::Io("lease.json is corrupt; refusing to treat it as no lease".to_owned());
    let lease: Value = serde_json::from_slice(&bytes).map_err(|_| corrupt())?;
    let complete = lease["token"].is_string()
        && lease["epoch"].is_u64()
        && lease["renewed_at_ms"].is_u64()
        && lease["ttl_ms"].is_u64()
        && lease["released"].is_boolean();

    if complete {
        Ok(Some(lease))
    } else {
        Err(corrupt())
    }
}

/// A short critical section across processes: a lock file created exclusively.
/// What a journal append needs in order to refuse a write after the lease is lost.
#[derive(Debug, Clone)]
pub(crate) struct LeaseFence {
    pub(crate) dir: PathBuf,
    pub(crate) token: String,
    pub(crate) epoch: u64,
}

/// Re-read `lease.json` and confirm this holder and epoch still own a live lease.
pub(crate) fn assert_live_holder(fence: &LeaseFence) -> Result<(), LeaseError> {
    let lease =
        read_lease(&fence.dir.join("lease.json"))?.ok_or(LeaseError::Lost("foreign_lease"))?;
    if lease["token"] != fence.token.as_str() || lease["epoch"].as_u64() != Some(fence.epoch) {
        return Err(LeaseError::Lost("foreign_lease"));
    }
    if !live(&lease, now_ms()) {
        return Err(LeaseError::Lost("lease_expired"));
    }
    Ok(())
}

fn with_lock<T>(dir: &Path, body: impl FnOnce() -> Result<T, LeaseError>) -> Result<T, LeaseError> {
    with_lock_result(dir, body)
}

/// Run `body` while holding `lease.lock`, so a takeover cannot finish mid-write.
pub(crate) fn with_lock_result<T, E>(
    dir: &Path,
    body: impl FnOnce() -> Result<T, E>,
) -> Result<T, E>
where
    E: From<LeaseError>,
{
    let lock = dir.join("lease.lock");
    let started = now_ms();

    loop {
        match OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(mut file) => {
                // The pid is recorded for an operator looking at a leftover lock.
                // Staleness is decided by age, not by signalling the pid: this crate
                // forbids unsafe, and the critical section is only a few milliseconds.
                let _ = writeln!(file, "{}", std::process::id());
                let _ = file.sync_all();
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // This section only reads or writes lease.json, a few milliseconds.
                // A lock older than four seconds is a killed holder, not a live one.
                // (The previous ten-second window stalled a waiter for about 11s;
                // one second made a paused holder's lock 10x easier to steal.)
                if lock_is_stale(&lock) {
                    let _ = std::fs::remove_file(&lock);
                } else if now_ms().saturating_sub(started) > 15_000 {
                    return Err(E::from(LeaseError::Io("lease.lock is busy".to_owned())));
                } else {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            Err(error) => return Err(E::from(lease_io(error))),
        }
    }

    let result = body();
    let _ = std::fs::remove_file(&lock);
    result
}

/// True when the lock has been sitting longer than a live holder ever would.
fn lock_is_stale(lock: &Path) -> bool {
    std::fs::metadata(lock)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age > Duration::from_secs(4))
}

fn unpredictable_token() -> String {
    let mut bytes = [0u8; 32];
    let filled = File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        bytes = sha256_hex(
            format!("{:?}{}", std::time::SystemTime::now(), std::process::id()).as_bytes(),
        )
        .as_bytes()[..32]
            .try_into()
            .unwrap_or([0; 32]);
    }
    sha256_hex(&bytes)
}

fn write_lease(path: &Path, lease: &Value) -> Result<(), LeaseError> {
    write_atomic(path, &serde_json::to_vec_pretty(lease).unwrap_or_default()).map_err(lease_io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn live(lease: &Value, now: u64) -> bool {
    lease["released"] != true
        && now
            < lease["renewed_at_ms"].as_u64().unwrap_or(0) + lease["ttl_ms"].as_u64().unwrap_or(0)
}

/// What came before an acquisition: nothing, a released lease, or an expired one
/// (a crashed holder whose Attempt is now reclaimed).
#[derive(Debug, Clone)]
pub enum Previous {
    None,
    Released {
        epoch: u64,
    },
    Expired {
        epoch: u64,
        holder: Value,
        expired_at_ms: u64,
    },
}

/// The lease this process holds. A heartbeat thread renews it at a third of its TTL.
#[derive(Debug)]
pub struct Lease {
    dir: PathBuf,
    pub id: String,
    token: String,
    pub epoch: u64,
    pub ttl_ms: u64,
    lost: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    heartbeat: Option<JoinHandle<()>>,
}

impl Lease {
    /// Acquire the run's lease, or report who holds it.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::AlreadyLeased`] while another holder's lease is live.
    pub fn acquire(dir: &Path, run_id: &str, ttl_ms: u64) -> Result<(Self, Previous), LeaseError> {
        let path = dir.join("lease.json");
        let token = unpredictable_token();
        let (epoch, previous) = with_lock(dir, || {
            let now = now_ms();
            let previous = read_lease(&path)?;

            if let Some(previous) = &previous {
                if live(previous, now) {
                    return Err(LeaseError::AlreadyLeased {
                        holder: previous["holder"].clone(),
                        expires_at_ms: previous["renewed_at_ms"].as_u64().unwrap_or(0)
                            + previous["ttl_ms"].as_u64().unwrap_or(0),
                    });
                }
            }

            let epoch = previous
                .as_ref()
                .and_then(|lease| lease["epoch"].as_u64())
                .unwrap_or(0)
                + 1;
            let kind = match &previous {
                None => Previous::None,
                Some(lease) if lease["released"] == true => Previous::Released { epoch: epoch - 1 },
                Some(lease) => Previous::Expired {
                    epoch: epoch - 1,
                    holder: lease["holder"].clone(),
                    expired_at_ms: lease["renewed_at_ms"].as_u64().unwrap_or(0)
                        + lease["ttl_ms"].as_u64().unwrap_or(0),
                },
            };
            write_lease(
                &path,
                &json!({
                    "lease_id": format!("lease:{run_id}:{epoch}"),
                    "token": token,
                    "holder": {"pid": std::process::id(), "node": "local"},
                    "epoch": epoch,
                    "acquired_at_ms": now,
                    "renewed_at_ms": now,
                    "ttl_ms": ttl_ms,
                    "released": false,
                }),
            )?;
            Ok((epoch, kind))
        })?;

        let mut lease = Self {
            dir: dir.to_path_buf(),
            id: format!("lease:{run_id}:{epoch}"),
            token,
            epoch,
            ttl_ms,
            lost: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
            heartbeat: None,
        };
        lease.start_heartbeat();

        Ok((lease, previous))
    }

    fn start_heartbeat(&mut self) {
        let dir = self.dir.clone();
        let token = self.token.clone();
        let lost = Arc::clone(&self.lost);
        let stop = Arc::clone(&self.stop);
        let interval = Duration::from_millis((self.ttl_ms / 3).max(10));

        self.heartbeat = Some(std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let mut waited = Duration::ZERO;
                while waited < interval && !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                    waited += Duration::from_millis(5);
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let renewed = with_lock(&dir, || {
                    let path = dir.join("lease.json");
                    let Some(mut lease) = read_lease(&path)? else {
                        return Ok(false);
                    };
                    if lease["token"] != token.as_str() || !live(&lease, now_ms()) {
                        return Ok(false);
                    }
                    lease["renewed_at_ms"] = json!(now_ms());
                    write_lease(&path, &lease)?;
                    Ok(true)
                });
                if !matches!(renewed, Ok(true)) {
                    lost.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }));
    }

    /// Fence a side effect: fail unless this process still holds a live lease.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::Lost`] with `foreign_lease` or `lease_expired`.
    pub fn check(&self) -> Result<(), LeaseError> {
        let lease =
            read_lease(&self.dir.join("lease.json"))?.ok_or(LeaseError::Lost("foreign_lease"))?;

        if lease["token"] != self.token.as_str() {
            return Err(LeaseError::Lost("foreign_lease"));
        }
        if self.lost.load(Ordering::SeqCst) || !live(&lease, now_ms()) {
            return Err(LeaseError::Lost("lease_expired"));
        }

        Ok(())
    }

    /// The non-secret view of this lease for `run.json` and evidence.
    #[must_use]
    pub fn public(&self) -> Value {
        json!({"lease_id": self.id, "epoch": self.epoch, "holder": {"pid": std::process::id(), "node": "local"}, "ttl_ms": self.ttl_ms})
    }

    /// The data a journal writer needs to re-validate this holder under the lease lock.
    #[must_use]
    pub(crate) fn fence(&self) -> LeaseFence {
        LeaseFence {
            dir: self.dir.clone(),
            token: self.token.clone(),
            epoch: self.epoch,
        }
    }

    /// Release the lease so the next process acquires it without waiting.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::Lost`] when the lease is no longer this process's.
    pub fn release(mut self) -> Result<(), LeaseError> {
        self.stop_heartbeat();
        let path = self.dir.join("lease.json");
        let token = self.token.clone();

        with_lock(&self.dir, || {
            let mut lease = read_lease(&path)?.ok_or(LeaseError::Lost("foreign_lease"))?;
            if lease["token"] != token.as_str() {
                return Err(LeaseError::Lost("foreign_lease"));
            }
            lease["released"] = json!(true);
            lease["released_at_ms"] = json!(now_ms());
            write_lease(&path, &lease)
        })
    }

    fn stop_heartbeat(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.heartbeat.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.stop_heartbeat();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(label: &str) -> PathBuf {
        let dir = molly_verify::scratch_dir(label);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn a_live_lease_rejects_a_second_holder_and_an_expired_one_is_reclaimed() {
        let dir = dir("lease-reclaim");
        let (first, previous) = Lease::acquire(&dir, "r", 300).expect("first");
        assert!(matches!(previous, Previous::None));

        let contender = Lease::acquire(&dir, "r", 300).expect_err("held");
        assert_eq!(contender.code(), "already_leased");

        // Simulate kill -9: the heartbeat stops and nothing releases the lease.
        let mut crashed = first;
        crashed.stop_heartbeat();
        std::thread::sleep(Duration::from_millis(350));

        let (second, previous) = Lease::acquire(&dir, "r", 300).expect("reclaimed");
        assert_eq!(second.epoch, 2);
        assert!(matches!(previous, Previous::Expired { epoch: 1, .. }));
        assert_eq!(crashed.check().expect_err("fenced").code(), "foreign_lease");
        second.check().expect("holder");
    }

    #[test]
    fn the_heartbeat_keeps_a_lease_past_its_ttl_and_release_frees_it() {
        // The heartbeat renews at a third of the TTL, so a TTL of 900 ms tolerates a
        // stall of about 600 ms in the heartbeat thread before the lease could lapse. The
        // test holds the lease for twice its TTL and checks it all along, rather than
        // betting that a 150 ms lease survives one sleep on a busy machine.
        let ttl = 900;
        let dir = dir("lease-heartbeat");
        let (lease, _) = Lease::acquire(&dir, "r", ttl).expect("lease");
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_millis(2 * ttl) {
            lease.check().expect("renewed");
            std::thread::sleep(Duration::from_millis(100));
        }
        lease.check().expect("renewed past its ttl");
        assert_eq!(
            Lease::acquire(&dir, "r", ttl).expect_err("held").code(),
            "already_leased"
        );

        lease.release().expect("release");
        let (next, previous) = Lease::acquire(&dir, "r", ttl).expect("free");
        assert!(matches!(previous, Previous::Released { epoch: 1 }));
        assert_eq!(next.epoch, 2);
    }

    #[test]
    fn a_corrupt_lease_file_is_an_error_not_no_lease() {
        for (label, bytes) in [
            ("garbage", b"{ not json".as_slice()),
            ("empty", b"".as_slice()),
            ("wrong shape", b"{\"epoch\": 3}".as_slice()),
            ("not an object", b"[1, 2]".as_slice()),
        ] {
            let dir = dir("lease-corrupt");
            std::fs::write(dir.join("lease.json"), bytes).expect("write");

            let error = Lease::acquire(&dir, "r", 300).expect_err(label);
            assert_eq!(error.code(), "lease_io_error", "{label}");
            assert_eq!(
                std::fs::read(dir.join("lease.json")).expect("read"),
                bytes,
                "{label}: the file is left alone"
            );
        }
    }

    #[test]
    fn a_lease_that_goes_corrupt_while_held_fails_the_fence() {
        let dir = dir("lease-corrupt-held");
        let (lease, _) = Lease::acquire(&dir, "r", 5_000).expect("lease");
        std::fs::write(dir.join("lease.json"), b"{ not json").expect("corrupt");

        assert_eq!(lease.check().expect_err("fenced").code(), "lease_io_error");
        assert_eq!(
            lease.release().expect_err("no release").code(),
            "lease_io_error"
        );
    }

    #[test]
    fn the_token_stays_out_of_the_public_view() {
        let dir = dir("lease-token");
        let (lease, _) = Lease::acquire(&dir, "r", 1000).expect("lease");
        assert!(!lease.public().to_string().contains(&lease.token));
        let on_disk = std::fs::read_to_string(dir.join("lease.json")).expect("lease file");
        assert!(on_disk.contains(&lease.token));
    }

    #[test]
    fn a_torn_checkpoint_tail_is_discarded_and_recorded() {
        let dir = dir("checkpoints-torn");
        let store = Store::open(&dir).expect("store");
        {
            let mut log = Checkpoints::open(&store, 1).expect("log");
            log.append("one", &json!({})).expect("append");
        }
        let path = dir.join("checkpoints.jsonl");
        let mut file = OpenOptions::new().append(true).open(&path).expect("open");
        file.write_all(b"{\"seq\":1,\"ev").expect("torn write");
        drop(file);

        let log = Checkpoints::open(&store, 2).expect("reopen");
        let events: Vec<String> = log
            .all()
            .iter()
            .map(|line| line["event"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(events, ["one", "checkpoint.torn_tail_discarded"]);
    }

    #[test]
    fn a_corrupt_middle_line_fails_loudly_and_drops_nothing() {
        let dir = dir("checkpoints-corrupt");
        let store = Store::open(&dir).expect("store");
        let good = |seq: u64, event: &str| {
            format!(
                "{}\n",
                json!({"seq": seq, "epoch": 1, "event": event, "data": {}})
            )
        };
        let text = format!(
            "{}not json at all\n{}{}",
            good(0, "one"),
            good(2, "model.requested"),
            good(3, "model.responded")
        );
        let path = dir.join("checkpoints.jsonl");
        std::fs::write(&path, &text).expect("write");

        let error = Checkpoints::open(&store, 2).expect_err("corrupt");
        assert!(
            error.to_string().starts_with("checkpoints_corrupt: line 2"),
            "{error}"
        );
        assert!(error.to_string().contains("2 line(s) follow"), "{error}");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            text,
            "untouched"
        );
    }

    #[test]
    fn a_newline_terminated_bad_last_line_is_corruption_not_a_torn_tail() {
        let dir = dir("checkpoints-bad-last");
        let store = Store::open(&dir).expect("store");
        let path = dir.join("checkpoints.jsonl");
        std::fs::write(&path, "{\"seq\":0,\"event\":\"one\"}\nnot json\n").expect("write");

        let error = Checkpoints::open(&store, 2).expect_err("corrupt");
        assert!(
            error.to_string().starts_with("checkpoints_corrupt: line 2"),
            "{error}"
        );
    }

    #[test]
    fn receipts_are_atomic_files_listed_by_prefix() {
        let dir = dir("receipts");
        let store = Store::open(&dir).expect("store");
        store
            .put_receipt("model-002", &json!({"n": 2}))
            .expect("put");
        store
            .put_receipt("model-001", &json!({"n": 1}))
            .expect("put");
        store
            .put_receipt("verify-001", &json!({"n": 9}))
            .expect("put");
        let names: Vec<String> = store
            .receipts("model-")
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["model-001", "model-002"]);
        assert_eq!(store.receipt("verify-001").expect("receipt")["n"], 9);
    }
    #[test]
    fn a_hostile_receipt_name_is_refused_and_writes_nothing_outside_the_run() {
        let dir = dir("receipt-escape");
        let store = Store::open(&dir).expect("store");
        let outside = dir.parent().expect("parent").join("escape-175.json");
        for name in [
            "../../../escape-175",
            "../escape-175",
            "/tmp/ABS-ESCAPE-175",
        ] {
            let error = store.put_receipt(name, &json!({"n": 1})).expect_err(name);
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::InvalidInput,
                "{name}: {error}"
            );
            assert!(
                !dir.join("receipts").join(format!("{name}.json")).exists(),
                "{name} must not be joined as a path"
            );
        }
        assert!(!outside.exists(), "nothing was written beside the run dir");
    }

    #[test]
    fn a_stale_lock_is_taken_in_about_four_seconds_not_ten() {
        let dir = dir("stale-lock");
        // A leftover lock with a current mtime is stale after four seconds, not ten.
        std::fs::write(dir.join("lease.lock"), "leftover\n").expect("lock");
        let started = std::time::Instant::now();
        let (lease, _) = Lease::acquire(&dir, "r", 1_000).expect("took stale lock");
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(7),
            "stale lock took {elapsed:?}, expected well under the old 11s"
        );
        assert!(
            elapsed >= Duration::from_secs(3),
            "stale lock took {elapsed:?}, expected the 4s threshold to be waited out"
        );
        assert_eq!(lease.epoch, 1);
    }

    #[test]
    fn a_truncated_run_json_is_an_error_not_missing() {
        let dir = dir("truncated-run");
        std::fs::write(
            dir.join("run.json"),
            "{\n  \"contract\": \"molly-run-state/1\"",
        )
        .expect("truncate");
        let error = Store::load_state(&dir).expect_err("truncated");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(
            error.to_string().contains("run.json is unreadable"),
            "{error}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("run.json")).expect("left alone"),
            "{\n  \"contract\": \"molly-run-state/1\""
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_checkpoint_log_is_refused() {
        let dir = dir("checkpoint-symlink");
        let store = Store::open(&dir).expect("store");
        let path = store.dir.join("checkpoints.jsonl");
        let outside = store.dir.join("outside.jsonl");
        std::fs::write(&outside, "{}\n").expect("outside");
        std::os::unix::fs::symlink(&outside, &path).expect("symlink");
        let error = Checkpoints::open(&store, 1).expect_err("symlink");
        assert!(error.to_string().contains("symlink"), "{error}");
    }

    #[test]
    fn a_log_over_the_size_cap_is_refused() {
        let dir = dir("checkpoint-cap");
        let path = dir.join("checkpoints.jsonl");
        std::fs::write(&path, vec![b'x'; 64]).expect("write");
        let error = refuse_if_over_size(&path, 32, 0, "checkpoints.jsonl").expect_err("cap");
        assert!(error.to_string().contains("over 32 bytes"), "{error}");
        std::fs::write(&path, vec![b"x"[0]; 32]).expect("exact");
        refuse_if_over_size(&path, 32, 0, "checkpoints.jsonl").expect("exact cap still opens");
        let error = refuse_if_over_size(&path, 32, 1, "checkpoints.jsonl").expect_err("append");
        assert!(error.to_string().contains("over 32 bytes"), "{error}");
        assert_eq!(std::fs::read(&path).expect("untouched").len(), 32);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_receipts_or_work_dir_is_refused() {
        let receipts_dir = dir("symlink-dirs");
        let outside = receipts_dir.join("outside");
        std::fs::create_dir_all(&outside).expect("outside");
        std::os::unix::fs::symlink(&outside, receipts_dir.join("receipts")).expect("symlink");
        let error = Store::open(&receipts_dir).expect_err("receipts");
        assert!(error.to_string().contains("symlink"), "{error}");
        assert!(
            std::fs::read_dir(&outside)
                .expect("outside")
                .next()
                .is_none(),
            "outside must stay empty"
        );
        let work_dir = dir("symlink-work");
        let outside = work_dir.join("outside");
        std::fs::create_dir_all(&outside).expect("outside");
        std::os::unix::fs::symlink(&outside, work_dir.join("work")).expect("symlink");
        let error = Store::open(&work_dir).expect_err("work");
        assert!(error.to_string().contains("symlink"), "{error}");
    }
}
