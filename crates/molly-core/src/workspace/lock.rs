//! Advisory locks: one on `authority.lock` for the authority of a state directory, and one per
//! worktree under `worktree-locks/`, held while a session works in that worktree.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest as _, Sha256};

use super::pty_posix;

/// The exclusive lock of the one authority of a state directory. Dropping it closes the file,
/// which releases the lock.
pub struct AuthorityLock {
    _file: File,
}

impl AuthorityLock {
    /// `Ok(None)` when another process holds the lock. A client that is checking whether the
    /// authority is alive holds a shared lock for a moment, so a few tries are made.
    pub fn acquire(path: &Path) -> io::Result<Option<Self>> {
        let file = open_private(path)?;
        for _ in 0..10 {
            if pty_posix::try_lock_exclusive(&file)? {
                return Ok(Some(Self { _file: file }));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(None)
    }
}

/// Whether a live authority holds `authority.lock`. A crashed authority holds nothing: the
/// kernel released its lock when the process ended.
pub fn authority_is_held(path: &Path) -> io::Result<bool> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if pty_posix::try_lock_shared(&file)? {
        pty_posix::unlock(&file)?;
        Ok(false)
    } else {
        Ok(true)
    }
}

/// The exclusive lock a session holds on its worktree. The lock file names the holder.
/// Dropping it empties the file and releases the lock.
pub struct WorktreeLock {
    file: File,
}

impl WorktreeLock {
    /// `Ok(None)` when another open file holds the lock.
    pub fn acquire(lock_dir: &Path, worktree: &Path, holder: &str) -> io::Result<Option<Self>> {
        fs::create_dir_all(lock_dir)?;
        let mut file = open_private(&lock_path(lock_dir, worktree))?;
        if !pty_posix::try_lock_exclusive(&file)? {
            return Ok(None);
        }
        file.set_len(0)?;
        file.write_all(holder.as_bytes())?;
        Ok(Some(Self { file }))
    }
}

impl Drop for WorktreeLock {
    fn drop(&mut self) {
        let _ = self.file.set_len(0);
    }
}

/// `<lock_dir>/<sha256 of the canonical worktree path>.lock`.
pub fn lock_path(lock_dir: &Path, worktree: &Path) -> PathBuf {
    let digest = Sha256::digest(worktree.as_os_str().as_encoded_bytes());
    let name: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    lock_dir.join(format!("{name}.lock"))
}

fn open_private(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
}
