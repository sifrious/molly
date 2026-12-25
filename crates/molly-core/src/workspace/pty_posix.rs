//! The POSIX calls the workspace authority needs and std does not wrap: a pseudo-terminal pair,
//! a new session with that terminal as its controlling terminal, window sizes, signals to a
//! process group, advisory file locks, `poll`, and the list of processes in a session.
//!
//! Every other workspace module is safe code. The request numbers of `ioctl` and the type of
//! `poll`'s count differ between macOS and Linux; the rest of the constants are the same on both.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_int, c_short, c_ulong, c_ushort, c_void};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};

#[cfg(target_os = "macos")]
const TIOCSWINSZ: c_ulong = 0x8008_7467;
#[cfg(target_os = "macos")]
const TIOCGWINSZ: c_ulong = 0x4008_7468;
#[cfg(target_os = "macos")]
const TIOCSCTTY: c_ulong = 0x2000_7461;
#[cfg(target_os = "macos")]
type PollCount = std::ffi::c_uint;

#[cfg(target_os = "linux")]
const TIOCSWINSZ: c_ulong = 0x5414;
#[cfg(target_os = "linux")]
const TIOCGWINSZ: c_ulong = 0x5413;
#[cfg(target_os = "linux")]
const TIOCSCTTY: c_ulong = 0x540E;
#[cfg(target_os = "linux")]
type PollCount = c_ulong;

const F_SETFD: c_int = 2;
const FD_CLOEXEC: c_int = 1;
const LOCK_SH: c_int = 1;
const LOCK_EX: c_int = 2;
const LOCK_NB: c_int = 4;
const LOCK_UN: c_int = 8;
const POLLIN: c_short = 0x1;
const POLLERR: c_short = 0x8;
const POLLHUP: c_short = 0x10;
const POLLNVAL: c_short = 0x20;
const EPERM: i32 = 1;
const ESRCH: i32 = 3;

pub const SIGINT: c_int = 2;
pub const SIGKILL: c_int = 9;
pub const SIGTERM: c_int = 15;
pub const SIGWINCH: c_int = 28;

#[repr(C)]
#[derive(Default)]
struct WindowSize {
    rows: c_ushort,
    cols: c_ushort,
    x_pixels: c_ushort,
    y_pixels: c_ushort,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    returned: c_short,
}

unsafe extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
    fn setsid() -> c_int;
    fn getsid(pid: c_int) -> c_int;
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn flock(fd: c_int, operation: c_int) -> c_int;
    fn poll(fds: *mut PollFd, count: PollCount, timeout_ms: c_int) -> c_int;
    #[cfg(target_os = "macos")]
    fn proc_listallpids(buffer: *mut c_void, buffersize: c_int) -> c_int;
}

// glibc before 2.34 keeps openpty in libutil. Newer glibc keeps a libutil stub for this link.
#[cfg_attr(target_os = "linux", link(name = "util"))]
unsafe extern "C" {
    fn openpty(
        master: *mut c_int,
        slave: *mut c_int,
        name: *mut c_char,
        termios: *const c_void,
        size: *const WindowSize,
    ) -> c_int;
}

/// Held while a terminal pair is open and not yet close-on-exec, so that no other thread of the
/// authority forks a child that inherits the descriptors in that gap.
static SPAWNING: Mutex<()> = Mutex::new(());

/// A child running in its own session, with a pseudo-terminal as its controlling terminal.
pub struct Spawned {
    pub child: Child,
    /// The authority's side. Output is read here and input is written here.
    pub master: File,
    /// A copy of the child's side, kept open by the authority until the session's output has
    /// been read to the end. Without it, the last exit in the session hangs the terminal up.
    pub slave: OwnedFd,
}

/// Open a terminal pair of `cols` by `rows` and start `command` on it. The child calls `setsid`
/// and takes the terminal as its controlling terminal, so its process id is also its process
/// group id and session id. Standard input, output and error are the terminal.
pub fn spawn_in_pty(mut command: Command, cols: u16, rows: u16) -> io::Result<Spawned> {
    let _spawning = SPAWNING.lock().unwrap_or_else(PoisonError::into_inner);
    let size = WindowSize {
        rows,
        cols,
        ..WindowSize::default()
    };
    let mut master: c_int = -1;
    let mut slave: c_int = -1;
    // SAFETY: both out-pointers are valid for one c_int each. A null name and a null termios ask
    // openpty to write neither, and `size` lives until the call returns.
    let opened = unsafe {
        openpty(
            &raw mut master,
            &raw mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            &raw const size,
        )
    };
    if opened != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openpty succeeded, so both descriptors are open, and nothing else owns them.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    close_on_exec(&master)?;
    close_on_exec(&slave)?;

    command
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave.try_clone()?));
    let no_argument: c_int = 0;
    // SAFETY: the closure runs in the child between fork and exec, after Command has put the
    // terminal on descriptors 0, 1 and 2. It calls only setsid and ioctl, which are
    // async-signal-safe and allocate nothing. TIOCSCTTY reads one int argument.
    unsafe {
        command.pre_exec(move || {
            if setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            if ioctl(0, TIOCSCTTY, no_argument) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    // The command, and with it the three copies of the child's side, is dropped here.
    drop(command);

    Ok(Spawned {
        child,
        master: File::from(master),
        slave,
    })
}

fn close_on_exec(fd: &impl AsRawFd) -> io::Result<()> {
    // SAFETY: F_SETFD reads one int argument and changes only the flags of this descriptor.
    if unsafe { fcntl(fd.as_raw_fd(), F_SETFD, FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Set the window size of the terminal whose authority side is `master`. The kernel then sends
/// SIGWINCH to the terminal's foreground process group.
pub fn set_window_size(master: &impl AsRawFd, cols: u16, rows: u16) -> io::Result<()> {
    let size = WindowSize {
        rows,
        cols,
        ..WindowSize::default()
    };
    // SAFETY: TIOCSWINSZ reads one struct winsize through the pointer, and `size` is one.
    if unsafe { ioctl(master.as_raw_fd(), TIOCSWINSZ, &raw const size) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The window size the kernel holds for the terminal, as `(cols, rows)`.
pub fn window_size(master: &impl AsRawFd) -> io::Result<(u16, u16)> {
    let mut size = WindowSize::default();
    // SAFETY: TIOCGWINSZ writes one struct winsize through the pointer, and `size` is one.
    if unsafe { ioctl(master.as_raw_fd(), TIOCGWINSZ, &raw mut size) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((size.cols, size.rows))
}

/// Send `signal` to every process in group `pgid`. Group ids of 0 and 1 are refused: `kill`
/// would read them as this process's own group, or as every process of the user.
pub fn signal_group(pgid: i32, signal: c_int) -> io::Result<()> {
    if pgid <= 1 {
        return Err(io::Error::other("refusing to signal process group 0 or 1"));
    }
    // SAFETY: kill takes two numbers and touches no memory of this process.
    if unsafe { kill(-pgid, signal) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Send `signal` to the one process `pid`.
pub fn signal_process(pid: i32, signal: c_int) -> io::Result<()> {
    if pid <= 1 {
        return Err(io::Error::other("refusing to signal process 0 or 1"));
    }
    // SAFETY: kill takes two numbers and touches no memory of this process.
    if unsafe { kill(pid, signal) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Whether group `pgid` has a process in it. `kill(-pgid, 0)` delivers nothing; ESRCH means the
/// group is empty. EPERM means a process of another user is in it.
pub fn group_exists(pgid: i32) -> bool {
    match signal_group(pgid, 0) {
        Ok(()) => true,
        Err(error) => error.raw_os_error() == Some(EPERM),
    }
}

/// Whether a process with id `pid` exists, a zombie included.
pub fn process_exists(pid: i32) -> bool {
    match signal_process(pid, 0) {
        Ok(()) => true,
        Err(error) => error.raw_os_error() == Some(EPERM),
    }
}

/// Whether `error` says no such process or group exists.
pub fn is_no_such_process(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ESRCH)
}

/// Every process whose session id is `sid`. A process that left the group of the session's
/// leader, such as a background job of an interactive shell, is still in its session.
pub fn session_members(sid: i32) -> Vec<i32> {
    if sid <= 1 {
        return Vec::new();
    }
    all_pids()
        .into_iter()
        // SAFETY: getsid takes a number and only reads the table of processes.
        .filter(|&pid| pid > 1 && unsafe { getsid(pid) } == sid)
        .collect()
}

#[cfg(target_os = "macos")]
fn all_pids() -> Vec<i32> {
    // SAFETY: with a null buffer and a size of 0, proc_listallpids writes nothing and gives the
    // number of processes.
    let count = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    // Room for the processes that start meanwhile. When they are more, the list is full, and
    // the question is asked again.
    let mut room = count + 256;
    loop {
        let mut pids: Vec<c_int> = vec![0; room];
        let Ok(bytes) = c_int::try_from(room * size_of::<c_int>()) else {
            return Vec::new();
        };
        // SAFETY: the buffer is `bytes` bytes long, and proc_listallpids writes no more than that.
        let found = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        let Ok(found) = usize::try_from(found) else {
            return Vec::new();
        };
        if found < room {
            pids.truncate(found);
            return pids;
        }
        room *= 2;
    }
}

#[cfg(target_os = "linux")]
fn all_pids() -> Vec<i32> {
    std::fs::read_dir("/proc")
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// What `poll` saw on a descriptor.
pub enum Readiness {
    Readable,
    Closed,
    Timeout,
}

/// Wait up to `timeout_ms` for `fd` to have something to read.
pub fn wait_readable(fd: &impl AsRawFd, timeout_ms: i32) -> io::Result<Readiness> {
    let mut entry = PollFd {
        fd: fd.as_raw_fd(),
        events: POLLIN,
        returned: 0,
    };
    // SAFETY: the pointer is to one pollfd, and the count is 1.
    let ready = unsafe { poll(&raw mut entry, 1, timeout_ms) };
    if ready < 0 {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::Interrupted {
            Ok(Readiness::Timeout)
        } else {
            Err(error)
        };
    }
    if ready == 0 {
        return Ok(Readiness::Timeout);
    }
    if entry.returned & POLLIN != 0 {
        Ok(Readiness::Readable)
    } else if entry.returned & (POLLHUP | POLLERR | POLLNVAL) != 0 {
        Ok(Readiness::Closed)
    } else {
        Ok(Readiness::Timeout)
    }
}

/// Take an exclusive `flock` on `file` without waiting. `Ok(false)` when another open file
/// holds a lock on it.
pub fn try_lock_exclusive(file: &File) -> io::Result<bool> {
    try_flock(file, LOCK_EX | LOCK_NB)
}

/// Take a shared `flock` on `file` without waiting. `Ok(false)` when an exclusive lock is held.
pub fn try_lock_shared(file: &File) -> io::Result<bool> {
    try_flock(file, LOCK_SH | LOCK_NB)
}

/// Release a `flock` on `file`. Closing the file releases it too.
pub fn unlock(file: &File) -> io::Result<()> {
    try_flock(file, LOCK_UN).map(|_| ())
}

fn try_flock(file: &File, operation: c_int) -> io::Result<bool> {
    loop {
        // SAFETY: flock takes a descriptor this File owns and a number.
        if unsafe { flock(file.as_raw_fd(), operation) } == 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            io::ErrorKind::Interrupted => {}
            io::ErrorKind::WouldBlock => return Ok(false),
            _ => return Err(error),
        }
    }
}
