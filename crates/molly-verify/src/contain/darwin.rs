//! The four calls into libSystem that the sweep needs: list every process, ask whether one is in
//! the sandbox of a verification, find its process group, and send it a signal.
//!
//! `sandbox_check` is not in a header of the SDK. Its declaration and the two values below come
//! from `sandbox.h` of the open source of WebKit and Chromium, and were checked on macOS 27: a
//! path that does not exist is denied for every process, so both canaries are real files.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::io;

/// `SANDBOX_FILTER_PATH`: the argument after the operation is a path.
const FILTER_PATH: c_int = 1;
/// `SANDBOX_CHECK_NO_REPORT`: the question is not written to the log as a denial.
const NO_REPORT: c_int = 0x4000_0000;

pub(crate) const SIGKILL: c_int = 9;
/// 17 on macOS, unlike Linux.
pub(crate) const SIGSTOP: c_int = 17;

unsafe extern "C" {
    fn proc_listallpids(buffer: *mut c_void, buffersize: c_int) -> c_int;
    fn sandbox_check(pid: c_int, operation: *const c_char, filter: c_int, ...) -> c_int;
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn getpgid(pid: c_int) -> c_int;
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
