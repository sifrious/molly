//! `molly-core workspace`: a local workspace of named terminals, tasks and services that keep
//! running while no client is attached.
//!
//! One authority process (`workspace daemon`) owns a state directory and every process started
//! in it. Each session runs on its own POSIX pseudo-terminal, in its own session and process
//! group. Clients talk to the authority over a Unix socket in the state directory, with the token
//! in `auth.token`. Nothing listens on a network port. See `docs/rust/native-workspace.md`.

mod client;
mod daemon;
mod graph;
mod journal;
mod lock;
mod model;
mod protocol;
mod pty_posix;
mod scrollback;
mod session;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// Run `molly-core workspace <command> ...`. `Err` is a usage error.
pub fn run(args: &[&str]) -> Result<(String, u8), String> {
    client::run(args)
}

/// The files of a state directory.
pub struct Paths {
    pub state: PathBuf,
    pub socket: PathBuf,
    pub token: PathBuf,
    pub authority: PathBuf,
    pub lock: PathBuf,
    pub journal: PathBuf,
    pub sessions: PathBuf,
    pub worktree_locks: PathBuf,
}

impl Paths {
    pub fn new(state: &Path) -> Self {
        Self {
            state: state.to_path_buf(),
            socket: state.join("workspace.sock"),
            token: state.join("auth.token"),
            authority: state.join("authority.json"),
            lock: state.join("authority.lock"),
            journal: journal::journal_path(state),
            sessions: state.join("sessions.json"),
            worktree_locks: state.join("worktree-locks"),
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// `bytes` random bytes from the kernel, in lowercase hex.
pub fn random_hex(bytes: usize) -> io::Result<String> {
    let mut buffer = vec![0_u8; bytes];
    File::open("/dev/urandom")?.read_exact(&mut buffer)?;
    Ok(buffer.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Replace `path` with `bytes`, readable and writable by the owner only. The bytes go to a
/// temporary file first, so a reader never sees half a file.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temporary, path)
}

/// The JSON in `path`, or `None` when it is missing or not JSON.
pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}
