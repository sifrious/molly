//! The scratch directories that Molly makes in the temp directory. A process removes its own when it
//! ends. A process that was killed cannot, so the next process removes the ones of the processes
//! that are gone.

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A fresh directory under the system temp dir, unique to this process and label.
#[must_use]
pub fn scratch_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());

    std::env::temp_dir().join(format!("molly-{label}-{}-{nanos}", std::process::id()))
}

/// The labels of [`scratch_dir`] whose directories a killed process can leave behind.
const LABELS: [&str; 3] = ["revision", "verify", "red"];

/// Remove the scratch directories of the labels above in the temp directory when the process that
/// made them is gone. A directory of a living process stays, and so does everything else in the
/// temp directory. When the process list cannot be read, nothing is removed.
pub fn remove_stale_scratch() {
    sweep(&std::env::temp_dir());
}

/// The sweep of the directory `temp`. It reads the directory before it takes the process list. A
/// directory in the reading was made by a process that existed then. If that process still lives,
/// it is in the list, which is taken after the reading. So only a process that is gone loses its
/// directory, even when its process id has been given to another process since.
fn sweep(temp: &Path) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    let candidates: Vec<(u32, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| Some((owner_pid(entry.file_name().to_str()?)?, entry.path())))
        .collect();
    if candidates.is_empty() {
        return;
    }
    let Some(processes) = processes() else {
        return;
    };
    let Some(&me) = processes.get(&std::process::id()) else {
        return;
    };
    for (pid, path) in candidates {
        if processes.contains_key(&pid) {
            continue;
        }
        // A link is neither followed nor removed, and neither is a file. Only a directory of this
        // user goes.
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() && i64::from(meta.uid()) == me {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// The process id in the name of a directory of [`scratch_dir`]: `molly-<label>-<pid>-<nanos>`, with
/// an optional `-<attempt>` after the nanoseconds. Any other name gives nothing.
fn owner_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("molly-")?;
    let (label, rest) = rest.split_once('-')?;
    if !LABELS.contains(&label) {
        return None;
    }
    let fields: Vec<&str> = rest.split('-').collect();
    let [pid, nanos, attempt @ ..] = fields.as_slice() else {
        return None;
    };
    let well_formed =
        all_digits(nanos) && attempt.len() <= 1 && attempt.iter().all(|a| all_digits(a));
    if !all_digits(pid) || !well_formed {
        return None;
    }
    pid.parse::<u32>().ok().filter(|pid| *pid != 0)
}

/// Whether `text` is one or more ASCII digits.
fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The user id of every process of the system, by its process id. `None` when `ps` fails or its
/// output is not what it should be, so that nothing counts as gone. A user id is signed here,
/// because macOS lists some system processes with -2.
fn processes() -> Option<BTreeMap<u32, i64>> {
    let output = Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,uid="])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut table = BTreeMap::new();
    for line in String::from_utf8(output.stdout).ok()?.lines() {
        let mut fields = line.split_whitespace();
        let pid: u32 = fields.next()?.parse().ok()?;
        let uid: i64 = fields.next()?.parse().ok()?;
        if fields.next().is_some() {
            return None;
        }
        table.insert(pid, uid);
    }
    Some(table)
}

#[cfg(test)]
mod tests;
