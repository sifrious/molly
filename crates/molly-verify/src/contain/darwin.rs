//! The calls into libSystem that containment needs. They list and inspect sandbox processes, send
//! signals, and set the two per-process resource limits inherited by a command.
//!
//! `sandbox_check` is not in a header of the SDK. Its declaration and the two values below come
//! from `sandbox.h` of the open source of WebKit and Chromium, and were checked on macOS 27: a
//! path that does not exist is denied for every process, so both canaries are real files.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::io;
use std::os::unix::process::CommandExt as _;
use std::process::Command;

/// `SANDBOX_FILTER_PATH`: the argument after the operation is a path.
const FILTER_PATH: c_int = 1;
/// `SANDBOX_CHECK_NO_REPORT`: the question is not written to the log as a denial.
const NO_REPORT: c_int = 0x4000_0000;

pub(crate) const SIGKILL: c_int = 9;
/// 19 on macOS, unlike Linux.
pub(crate) const SIGCONT: c_int = 19;
/// 17 on macOS, unlike Linux.
pub(crate) const SIGSTOP: c_int = 17;
const PROC_PIDTASKINFO: c_int = 4;
/// `PROC_PIDPATHINFO_MAXSIZE` in `sys/proc_info.h`.
const PATH_ROOM: u32 = 4096;
const RLIMIT_CPU: c_int = 0;
const RLIMIT_FSIZE: c_int = 1;

#[repr(C)]
#[derive(Default)]
struct ProcessTaskInfo {
    virtual_size: u64,
    resident_size: u64,
    total_user: u64,
    total_system: u64,
    threads_user: u64,
    threads_system: u64,
    policy: i32,
    faults: i32,
    pageins: i32,
    copy_on_write_faults: i32,
    messages_sent: i32,
    messages_received: i32,
    mach_system_calls: i32,
    unix_system_calls: i32,
    context_switches: i32,
    thread_count: i32,
    running_threads: i32,
    priority: i32,
}

#[repr(C)]
struct ResourceLimit {
    current: u64,
    maximum: u64,
}

unsafe extern "C" {
    fn proc_listallpids(buffer: *mut c_void, buffersize: c_int) -> c_int;
    fn sandbox_check(pid: c_int, operation: *const c_char, filter: c_int, ...) -> c_int;
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn getpgid(pid: c_int) -> c_int;
    fn proc_pidinfo(
        pid: c_int,
        flavor: c_int,
        argument: u64,
        buffer: *mut c_void,
        buffersize: c_int,
    ) -> c_int;
    fn proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
    fn setrlimit(resource: c_int, limit: *const ResourceLimit) -> c_int;
}

/// The id of every process on this Mac, of every user.
pub(crate) fn all_pids() -> io::Result<Vec<c_int>> {
    // SAFETY: with a null buffer and a size of 0, proc_listallpids writes nothing and gives the
    // number of processes.
    let count = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    let count = usize::try_from(count).map_err(|_| io::Error::last_os_error())?;
    // Room for the processes that start meanwhile. When they are more, the list is full, and the
    // question is asked again.
    let mut room = count + 256;
    loop {
        let mut pids: Vec<c_int> = vec![0; room];
        let bytes = c_int::try_from(room * size_of::<c_int>())
            .map_err(|_| io::Error::other("too many processes"))?;
        // SAFETY: the buffer is `bytes` bytes long, and proc_listallpids writes no more than that.
        let found = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        let found = usize::try_from(found).map_err(|_| io::Error::last_os_error())?;
        if found < room {
            pids.truncate(found);
            return Ok(pids);
        }
        room *= 2;
    }
}

/// Whether the sandbox of `pid` denies reading `path`. `None` when macOS gives no answer, for
/// example because the process has ended.
pub(crate) fn denies_reading(pid: c_int, path: &CStr) -> Option<bool> {
    // SAFETY: both texts end with a null byte and live until the call returns. The filter
    // `SANDBOX_FILTER_PATH` takes exactly one more argument, a path.
    let answer = unsafe {
        sandbox_check(
            pid,
            c"file-read-data".as_ptr(),
            FILTER_PATH | NO_REPORT,
            path.as_ptr(),
        )
    };
    match answer {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// The process group of `pid`, or `None` when the process has ended.
pub(crate) fn group(pid: c_int) -> Option<c_int> {
    // SAFETY: getpgid only reads the table of processes.
    let group = unsafe { getpgid(pid) };
    (group >= 0).then_some(group)
}

/// The file `pid` runs, as the kernel knows it, for a process of any user. It does not depend on
/// `argv[0]`, which the program that starts a process can set to anything.
pub(crate) fn executable_path(pid: c_int) -> io::Result<String> {
    let mut path = vec![0_u8; PATH_ROOM as usize];
    // SAFETY: the buffer is `PATH_ROOM` bytes long, and proc_pidpath writes no more than that.
    let length = unsafe { proc_pidpath(pid, path.as_mut_ptr().cast(), PATH_ROOM) };
    match usize::try_from(length) {
        Ok(length) if length > 0 => {
            path.truncate(length);
            String::from_utf8(path).map_err(io::Error::other)
        }
        _ => Err(io::Error::last_os_error()),
    }
}

/// Resident bytes of `pid`, or `None` when it ended while it was being inspected.
pub(crate) fn resident_size(pid: c_int) -> Option<u64> {
    let mut info = ProcessTaskInfo::default();
    let size = c_int::try_from(size_of::<ProcessTaskInfo>()).ok()?;
    // SAFETY: `info` is `size` writable bytes, and PROC_PIDTASKINFO writes that structure.
    let written = unsafe { proc_pidinfo(pid, PROC_PIDTASKINFO, 0, (&raw mut info).cast(), size) };
    (written == size).then_some(info.resident_size)
}

/// Set limits after `fork` and before `exec`. The closure calls only `setrlimit`, which does not
/// allocate. Every process started by the command inherits the limits.
pub(crate) fn apply_resource_limits(command: &mut Command, cpu_seconds: u64, file_bytes: u64) {
    // SAFETY: the closure calls only the async-signal-safe setrlimit function after fork.
    unsafe {
        command.pre_exec(move || {
            let cpu = ResourceLimit {
                current: cpu_seconds,
                maximum: cpu_seconds.saturating_add(1),
            };
            let file = ResourceLimit {
                current: file_bytes,
                maximum: file_bytes,
            };
            if setrlimit(RLIMIT_CPU, &raw const cpu) != 0 {
                return Err(io::Error::last_os_error());
            }
            if setrlimit(RLIMIT_FSIZE, &raw const file) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// Send `signal` to the one process `pid`.
pub(crate) fn signal(pid: c_int, signal: c_int) -> io::Result<()> {
    // 0 and a negative number name a group of processes.
    if pid <= 0 {
        return Err(io::Error::other("no single process has this id"));
    }
    // SAFETY: kill takes two numbers and touches no memory of this process.
    if unsafe { kill(pid, signal) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
