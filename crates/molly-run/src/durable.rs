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
//!   never copied into the journal or the evidence.
//! - Lease changes take a lock file, so they are atomic across processes on one host.
//!
//! What a run did is in its journal, see `crate::journal`. `lease.json` only says
//! which process may write it.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::view;

/// Milliseconds since the Unix epoch, from the local clock.
#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Milliseconds since `since`, from the monotonic clock.
pub(crate) fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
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

/// A short critical section across processes: a lock file created exclusively.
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
            Ok(_) => break,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // A holder killed inside this few-millisecond section leaves the lock
                // behind. A lock older than ten seconds is that, not a live holder.
                let stale = std::fs::metadata(&lock)
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age > Duration::from_secs(10));
                if stale {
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

/// Whether `dir/lease.json` is a live lease, and if `run_id` is given, one held for that run.
/// A lease file that cannot be read counts as live: it may belong to a working holder.
#[must_use]
pub fn held(dir: &Path, run_id: Option<&str>) -> bool {
    match read_lease(&dir.join("lease.json")) {
        Ok(None) => false,
        Ok(Some(lease)) => {
            live(&lease, now_ms())
                && run_id.is_none_or(|run_id| {
                    lease["lease_id"]
                        .as_str()
                        .and_then(|id| id.strip_prefix("lease:"))
                        .and_then(|rest| rest.rsplit_once(':'))
                        .is_some_and(|(id, _)| id == run_id)
                })
        }
        Err(_) => true,
    }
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

/// How this process names itself as the holder of a lease.
#[must_use]
pub fn holder() -> Value {
    json!({"pid": std::process::id(), "node": "local"})
}

/// The lease this process holds. A heartbeat thread renews it at a third of its TTL.
#[derive(Debug)]
pub struct Lease {
    dir: PathBuf,
    token: String,
    pub epoch: u64,
    pub ttl_ms: u64,
    lost: Arc<AtomicBool>,
    /// Stop flag and the condvar the heartbeat waits on, so stopping wakes it at once.
    stop: Arc<(Mutex<bool>, Condvar)>,
    heartbeat: Option<JoinHandle<()>>,
}

impl Lease {
    /// Acquire the run's lease, or report who holds it.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::AlreadyLeased`] while another holder's lease is live.
    pub fn acquire(dir: &Path, run_id: &str, ttl_ms: u64) -> Result<(Self, Previous), LeaseError> {
        Self::acquire_as(dir, run_id, ttl_ms, false)
    }

    /// Acquire a task's lease for the run `run_id`, which already holds its own run lease.
    /// A live lease of another run is refused as in [`Lease::acquire`]; a live lease of this same
    /// run is taken over, because its holder cannot still be running: the run lease the caller
    /// holds would have refused the caller. A resumed run then waits for one lease, not two.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError::AlreadyLeased`] while another run's lease is live.
    pub fn acquire_for_task(
        dir: &Path,
        run_id: &str,
        ttl_ms: u64,
    ) -> Result<(Self, Previous), LeaseError> {
        Self::acquire_as(dir, run_id, ttl_ms, true)
    }

    fn acquire_as(
        dir: &Path,
        run_id: &str,
        ttl_ms: u64,
        same_run_takes_over: bool,
    ) -> Result<(Self, Previous), LeaseError> {
        let path = dir.join("lease.json");
        let token = unpredictable_token();
        let (epoch, previous) = with_lock(dir, || {
            let now = now_ms();
            let previous = read_lease(&path)?;

            if let Some(previous) = &previous {
                let same_run = same_run_takes_over
                    && previous["lease_id"]
                        .as_str()
                        .and_then(|id| id.strip_prefix("lease:"))
                        .and_then(|rest| rest.rsplit_once(':'))
                        .is_some_and(|(id, _)| id == run_id);
                if live(previous, now) && !same_run {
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
                    "lease_id": view::lease_id(run_id, epoch),
                    "token": token,
                    "holder": holder(),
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
            token,
            epoch,
            ttl_ms,
            lost: Arc::new(AtomicBool::new(false)),
            stop: Arc::new((Mutex::new(false), Condvar::new())),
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
            let (flag, wake) = &*stop;
            loop {
                // One timed wait for the whole interval. It returns early when the stop
                // flag is set, so stopping does not wait out a sleep.
                let stopped = flag.lock().unwrap_or_else(PoisonError::into_inner);
                let (stopped, _) = wake
                    .wait_timeout_while(stopped, interval, |stopped| !*stopped)
                    .unwrap_or_else(PoisonError::into_inner);
                if *stopped {
                    break;
                }
                drop(stopped);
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
        let (flag, wake) = &*self.stop;
        *flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
        wake.notify_all();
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
mod tests;
