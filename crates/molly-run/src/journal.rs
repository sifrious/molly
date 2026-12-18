//! The journal of a run: `journal.jsonl`, the only record of what the run did.
//!
//! - It is append-only. Every line is fsynced before the step after it begins, and every
//!   line names the digest of the line before it (see [`crate::entry`]).
//! - A process appends only while it holds the run's lease. Every append checks that
//!   again under the lease lock, so a process that lost the run cannot write to it.
//! - A last line without a newline is a write that a crash cut off. The next process
//!   discards it and says so. Any other damage is `journal_corrupt`: the run stops and
//!   the file is left as it is.
//! - The journal is a regular file in the run directory. A `journal.jsonl` that is a
//!   symlink is refused, never followed, so a run cannot read or write a file outside
//!   its directory.
//! - The journal is capped at 32 MiB. A larger journal is refused when it is read or
//!   opened, and an append is refused when it would put the journal over the cap. A
//!   journal of exactly 32 MiB can still be read and replayed.

use crate::durable::{Lease, LeaseError, LeaseFence, assert_live_holder, now_ms, with_lock_result};
use crate::entry;
use molly_verify::sha256_hex;
use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

const JOURNAL: &str = "journal.jsonl";

/// The largest journal that is read, opened or appended to.
pub const JOURNAL_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// `O_NOFOLLOW`: opening a symlink fails instead of following it, so a journal swapped
/// for a symlink after the check below is still refused.
#[cfg(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
const NOFOLLOW: i32 = 0x0100;
#[cfg(any(target_os = "linux", target_os = "android"))]
const NOFOLLOW: i32 = 0o400000;

fn invalid(message: String) -> std::io::Error {
    std::io::Error::new(ErrorKind::InvalidInput, message)
}

fn too_large() -> std::io::Error {
    std::io::Error::new(
        ErrorKind::InvalidData,
        format!(
            "{JOURNAL} is over {JOURNAL_MAX_BYTES} bytes; refusing to read, open or append to it"
        ),
    )
}

/// Refuse a `journal.jsonl` that is a symlink or not a regular file, or that is over
/// the size cap. A journal that is not there is fine.
fn check_journal_file(dir: &Path) -> std::io::Result<()> {
    let meta = match std::fs::symlink_metadata(dir.join(JOURNAL)) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if meta.file_type().is_symlink() {
        return Err(invalid(format!(
            "{JOURNAL} is a symlink; refusing to follow it"
        )));
    }
    if !meta.is_file() {
        return Err(invalid(format!("{JOURNAL} is not a regular file")));
    }
    if meta.len() > JOURNAL_MAX_BYTES {
        return Err(too_large());
    }
    Ok(())
}

/// Open the journal without following a symlink in its place.
fn open_journal(dir: &Path, options: &mut OpenOptions) -> std::io::Result<File> {
    check_journal_file(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(NOFOLLOW);
    }
    options.open(dir.join(JOURNAL))
}

/// An append failed, or the process no longer holds the lease.
#[derive(Debug)]
pub enum JournalWriteError {
    Io(std::io::Error),
    Lease(LeaseError),
}

impl std::fmt::Display for JournalWriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => err.fmt(f),
            Self::Lease(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for JournalWriteError {}

impl From<std::io::Error> for JournalWriteError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<LeaseError> for JournalWriteError {
    fn from(err: LeaseError) -> Self {
        Self::Lease(err)
    }
}

/// The entries of the run in `dir`, read without the lease and without changing the
/// file. A cut-off last line is left out. A run without a journal has no entries.
///
/// # Errors
///
/// Returns an `InvalidData` error when the journal is damaged.
pub fn read(dir: &Path, run_id: &str) -> std::io::Result<Vec<Value>> {
    Ok(parse(&text(dir)?, run_id)?.entries)
}

/// The journal as the process that holds the lease sees it.
#[derive(Debug)]
pub struct Journal {
    file: File,
    fence: LeaseFence,
    entries: Vec<Value>,
    last_sha256: String,
}

impl Journal {
    /// Opens the journal of `run_id` in `dir` while the caller holds the lease. A line
    /// that a crash cut off is cut in place under the lease lock, so a process that lost
    /// the lease changes nothing, and the journal says so in a new entry before the first
    /// append.
    ///
    /// # Errors
    ///
    /// Returns an error when the journal file cannot be read or opened, when the journal
    /// is damaged, or when the process no longer holds the lease.
    pub fn open(dir: &Path, run_id: &str, lease: &Lease) -> Result<Journal, JournalWriteError> {
        let fence = lease.fence();
        with_lock_result(&fence.dir.clone(), || {
            assert_live_holder(&fence)?;
            let text = text(dir)?;
            let read = parse(&text, run_id)?;
            let torn = read.torn_bytes;
            let file = open_journal(dir, OpenOptions::new().create(true).append(true))?;
            let mut journal = Journal {
                file,
                fence,
                entries: read.entries,
                last_sha256: read.last_sha256,
            };
            if torn > 0 {
                journal.file.set_len((text.len() - torn) as u64)?;
                journal.write_line(json!({"phase": "torn_tail_discarded", "bytes": torn}))?;
            }
            Ok(journal)
        })
    }

    /// Every entry in order, with the ones this process appended.
    #[must_use]
    pub fn entries(&self) -> &[Value] {
        &self.entries
    }

    /// Appends `body` as a sealed journal line. The line is on disk when this returns,
    /// and a process that lost the lease writes nothing.
    ///
    /// # Errors
    ///
    /// Returns an error when the write or sync fails, or when the process no longer
    /// holds the lease.
    pub fn append(&mut self, body: Value) -> Result<(), JournalWriteError> {
        let fence = self.fence.clone();
        with_lock_result(&fence.dir, || {
            assert_live_holder(&fence)?;
            self.write_line(body)
        })
    }

    fn write_line(&mut self, body: Value) -> Result<(), JournalWriteError> {
        let entry = entry::seal(
            body,
            self.entries.len(),
            self.fence.epoch,
            now_ms(),
            &self.last_sha256,
        );
        let line = entry.to_string();
        let mut bytes = line.as_bytes().to_vec();
        bytes.push(b'\n');
        // The size is read again for every line, so the cap holds however the file grew.
        let size = self.file.metadata()?.len();
        if size.saturating_add(bytes.len() as u64) > JOURNAL_MAX_BYTES {
            return Err(too_large().into());
        }
        self.file.write_all(&bytes)?;
        self.file.sync_data()?;
        self.last_sha256 = sha256_hex(line.as_bytes());
        self.entries.push(entry);
        Ok(())
    }
}

/// The text of `journal.jsonl` in `dir`. A journal that is not there has no text. Any
/// other error is returned, because a journal that cannot be read must never look like
/// a run that did nothing.
fn text(dir: &Path) -> std::io::Result<String> {
    match open_journal(dir, OpenOptions::new().read(true)) {
        Ok(mut file) => {
            if file.metadata()?.len() > JOURNAL_MAX_BYTES {
                return Err(too_large());
            }
            let mut text = String::new();
            file.read_to_string(&mut text)?;
            Ok(text)
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(err),
    }
}

fn parse(text: &str, run_id: &str) -> std::io::Result<entry::Read> {
    entry::read(text, run_id)
        .map_err(|message| std::io::Error::new(ErrorKind::InvalidData, message))
}
