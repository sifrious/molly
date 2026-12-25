//! Run ids and the directories made from them.
//!
//! A run id names a directory under the state root and one under the evidence root, so it
//! is a path component and must never be able to leave its root. The task file is an
//! input to the loop, so a task `id` is untrusted too: it is turned into a run id here,
//! not joined into a path as it is.
//!
//! Three layers, so one mistake does not open a hole:
//! 1. An explicit or derived run id must be 1 to 100 characters of `a-z`, `0-9` and `-`.
//! 2. A task id that looks like a path (a separator, a leading dot, a NUL) is refused,
//!    rather than quietly rewritten into something that names a different directory.
//! 3. The directory is created directly under the canonical root, a symlink is refused,
//!    and its canonical parent is checked to be that root.

use std::path::{Path, PathBuf};

use molly_verify::sha256_hex;

use crate::RunError;

const MAX_RUN_ID: usize = 100;
/// Room for `-` and a 12 character hash after the task id part.
const MAX_TASK_PART: usize = 60;

fn refuse(message: impl Into<String>) -> RunError {
    RunError::Task(message.into())
}

/// Check a run id (explicit or derived). Returns it unchanged when it is acceptable.
///
/// # Errors
///
/// Returns [`RunError::Task`] when it is empty, longer than 100 characters, or has a
/// character outside `a-z`, `0-9` and `-`.
pub fn valid(id: &str) -> Result<String, RunError> {
    let ok = !id.is_empty()
        && id.len() <= MAX_RUN_ID
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');

    if ok {
        Ok(id.to_owned())
    } else {
        Err(refuse(
            "A run id is 1 to 100 characters of a-z, 0-9 and '-'.",
        ))
    }
}

/// Derive a run id from a task id and a nonce. The result always passes [`valid`].
///
/// # Errors
///
/// Returns [`RunError::Task`] when the task id looks like a path: it contains `/`, `\`
/// or a NUL byte, or starts with a dot. Those are refused, not rewritten, because a
/// rewritten `../victim/` would still be an attempt to name another directory.
pub fn derive(task_id: &str, nonce: &str) -> Result<String, RunError> {
    if task_id.contains(['/', '\\', '\0']) || task_id.starts_with('.') {
        return Err(refuse(
            "A task id must not contain a path separator or start with a dot.",
        ));
    }

    let mut part = String::new();
    for character in task_id.chars() {
        let mapped = if character.is_ascii_alphanumeric() {
            character.to_ascii_lowercase()
        } else {
            '-'
        };
        if mapped == '-' && (part.is_empty() || part.ends_with('-')) {
            continue;
        }
        part.push(mapped);
    }
    part.truncate(MAX_TASK_PART);
    let part = part.trim_end_matches('-');
    let part = if part.is_empty() { "task" } else { part };
    let hash = sha256_hex(nonce.as_bytes());

    valid(&format!("{part}-{}", hash.get(..12).unwrap_or("run")))
}

/// The run id of a single dispatch without `--run-id`: `wf-` and 32 hex characters of the digest of
/// its canonical workflow id and contract digest. The same dispatch always gets the same run.
#[must_use]
pub fn of_workflow(workflow_id: &str, contract_sha256: &str) -> String {
    let hash = sha256_hex(format!("{workflow_id}|{contract_sha256}").as_bytes());
    format!("wf-{}", hash.get(..32).unwrap_or_default())
}

/// What is at `<root>/<id>` before anything is made there.
fn inspect(dir: &Path, allow_existing: bool) -> Result<bool, RunError> {
    match std::fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(refuse("A run directory must not be a symlink."))
        }
        Ok(metadata) if !metadata.is_dir() => {
            Err(refuse("A run directory path is taken by a file."))
        }
        Ok(_) if !allow_existing => Err(refuse(
            "That run directory already exists; refusing to write into it.",
        )),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(RunError::Io(format!("run directory: {error}"))),
    }
}

/// Check that `<root>/<id>` could be used, without making anything. Run this before any
/// work that costs something, so a refusal does not come after a model request.
///
/// # Errors
///
/// Returns [`RunError::Task`] for an invalid id, a symlink, a file, or an existing
/// directory when `allow_existing` is false.
pub fn check_contained(root: &Path, id: &str, allow_existing: bool) -> Result<(), RunError> {
    let id = valid(id)?;
    match root.canonicalize() {
        Ok(real_root) => inspect(&real_root.join(id), allow_existing).map(|_| ()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RunError::Io(format!("root: {error}"))),
    }
}

/// Make `<root>/<id>` and prove it is directly under `root`.
///
/// `allow_existing` is for an intended resume only. Without it, a directory that already
/// exists is refused, so a derived id can never write into somebody else's directory.
///
/// # Errors
///
/// Returns [`RunError::Task`] for an invalid id, a symlink, an existing directory when
/// `allow_existing` is false, or a result that is not directly under the root, and
/// [`RunError::Io`] when the directory cannot be made.
pub fn create_contained(root: &Path, id: &str, allow_existing: bool) -> Result<PathBuf, RunError> {
    let id = valid(id)?;
    std::fs::create_dir_all(root).map_err(|error| RunError::Io(format!("mkdir root: {error}")))?;
    let real_root = root
        .canonicalize()
        .map_err(|error| RunError::Io(format!("root: {error}")))?;
    let dir = real_root.join(&id);

    if !inspect(&dir, allow_existing)? {
        match std::fs::create_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // Another process created it between inspect and mkdir. A resume may
                // share it; a new derived id must still be refused.
                inspect(&dir, allow_existing)?;
            }
            Err(error) => {
                return Err(RunError::Io(format!("mkdir run directory: {error}")));
            }
        }
    }

    let real = dir
        .canonicalize()
        .map_err(|error| RunError::Io(format!("run directory: {error}")))?;
    if real.parent() != Some(real_root.as_path()) {
        return Err(refuse("A run directory must be directly under its root."));
    }

    Ok(root.join(id))
}

/// A leftover from [`durable::write_atomic`]: `.{name}.{pid}.tmp`.
fn is_write_atomic_tmp(name: &str) -> bool {
    name.starts_with('.')
        && name.ends_with(".tmp")
        && !name
            .as_bytes()
            .iter()
            .any(|byte| *byte == b'/' || *byte == 0x5c)
}

/// A directory may be used with `--run-id` only if it is a run, not a coincidence
/// of run-file names. A run directory holds `journal.jsonl`, `lease.json`,
/// `lease.lock`, `work`, `task.json` and `workflow.yaml`, the files of a run from a
/// hand-off, and nothing else. It is a run, or one that is just starting, when one of the
/// first four is there. Leftover
/// `write_atomic` `.*.tmp` files are ignored.
///
/// Allowed:
/// - empty (or only leftover temp files), for a new named start;
/// - one of `journal.jsonl`, `lease.json`, `lease.lock` or `work` (with only the
///   other kept files), for resume or a start in flight.
///
/// Refused: a directory that holds only `task.json` and/or `workflow.yaml`, so
/// those files are not overwritten.
pub(crate) fn is_a_run_directory(dir: &Path) -> bool {
    const KEPT: [&str; 11] = [
        "journal.jsonl",
        "prompts.jsonl",
        "lease.json",
        "lease.lock",
        "work",
        "task.json",
        "workflow.yaml",
        // A run from a hand-off, and a question asked about a run in the dashboard.
        "handoff.json",
        "routing.json",
        "tarpit-baseline.json",
        "step-qa.json",
    ];
    // One of these is there as soon as a process has begun to take the lease.
    const IN_FLIGHT: [&str; 4] = ["lease.json", "lease.lock", "work", "journal.jsonl"];
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !is_write_atomic_tmp(name))
        .collect();
    if names.is_empty() {
        return true;
    }
    if !names
        .iter()
        .all(|name| KEPT.contains(&name.as_str()) || is_attempt_file(name))
    {
        return false;
    }
    names.iter().any(|name| IN_FLIGHT.contains(&name.as_str()))
}

/// `route-<attempt>.json` or `tarpit-delta-<attempt>.json`, which a routed run writes.
fn is_attempt_file(name: &str) -> bool {
    ["route-", "tarpit-delta-"].iter().any(|prefix| {
        name.strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(".json"))
            .is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        std::env::temp_dir().join(format!(
            "molly-runid-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn a_derived_id_is_always_valid() {
        for task_id in [
            "m1-fix-add",
            "Fix Add!",
            "UPPER_case",
            "  ",
            "é",
            &"x".repeat(500),
        ] {
            let id = derive(task_id, "nonce").expect("derives");
            assert_eq!(valid(&id).expect("valid"), id, "{task_id:?}");
            assert!(id.len() <= MAX_RUN_ID);
        }
        assert!(derive("Fix Add!", "n").expect("ok").starts_with("fix-add-"));
        assert!(derive("  ", "n").expect("ok").starts_with("task-"));
    }

    #[test]
    fn path_like_task_ids_are_refused() {
        for task_id in [
            "../x",
            "a/b",
            "trailing/",
            "../victim/",
            "..",
            ".hidden",
            "/abs",
            "a\\b",
            "a\0b",
        ] {
            assert!(derive(task_id, "nonce").is_err(), "{task_id:?}");
        }
    }

    #[test]
    fn explicit_ids_follow_the_same_rule() {
        for id in [
            "",
            "..",
            "../x",
            "a/b",
            "UPPER",
            "x y",
            "a\nb",
            &"a".repeat(101),
        ] {
            assert!(valid(id).is_err(), "{id:?}");
        }
        assert!(valid("run-1").is_ok());
    }

    #[test]
    fn a_directory_is_made_directly_under_the_root_and_not_reused() {
        let root = temp("make");
        let dir = create_contained(&root, "run-1", false).expect("created");
        assert!(dir.is_dir());
        assert_eq!(dir.parent(), Some(root.as_path()));
        assert!(create_contained(&root, "run-1", false).is_err(), "no reuse");
        assert!(
            create_contained(&root, "run-1", true).is_ok(),
            "resume is allowed"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_run_directory_is_refused_even_when_resuming() {
        let root = temp("link");
        let elsewhere = temp("link-target");
        std::fs::create_dir_all(&root).expect("root");
        std::fs::create_dir_all(&elsewhere).expect("target");
        std::os::unix::fs::symlink(&elsewhere, root.join("run-1")).expect("symlink");
        assert!(create_contained(&root, "run-1", true).is_err());
        assert!(create_contained(&root, "run-1", false).is_err());
        assert_eq!(std::fs::read_dir(&elsewhere).expect("dir").count(), 0);
    }

    #[test]
    fn a_check_makes_nothing_and_applies_the_same_rules() {
        let root = temp("check");
        assert!(check_contained(&root, "run-1", false).is_ok());
        assert!(!root.exists(), "a check creates nothing");
        assert!(check_contained(&root, "../x", false).is_err());
        create_contained(&root, "run-1", false).expect("created");
        assert!(check_contained(&root, "run-1", false).is_err());
        assert!(check_contained(&root, "run-1", true).is_ok());
    }

    #[test]
    fn an_invalid_id_creates_nothing() {
        let root = temp("invalid");
        assert!(create_contained(&root, "../x", false).is_err());
        assert!(!root.exists() || std::fs::read_dir(&root).expect("dir").count() == 0);
    }
}
