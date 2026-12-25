//! What a candidate may write in its checkout, asked before anything is written, and how a
//! write that fails halfway is taken back.
//!
//! The verifier asks the same about the diff afterwards, from what Git says the diff touches.
//! This side asks first, because the run writes to a disk before the verifier sees anything:
//! a path through a link, or out of the checkout, must never be opened. When in doubt it
//! refuses. The authorized files of the task are the only paths it writes, matched exactly.

use std::collections::HashSet;
use std::io::Write as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

use molly_verify::{escapes, is_build_control};

use crate::reply::FileEdit;
use crate::{RunError, Task, io, is_left_out};

/// At most this many characters of a path go into a blocker. The journal and the repair prompt
/// get the blocker, and a model can write a path of any length.
const SHOWN_CHARS: usize = 200;

/// A path as a blocker shows it: whole when it is short, else its first characters and its size.
pub(crate) fn shown(path: &str) -> String {
    match path.char_indices().nth(SHOWN_CHARS) {
        None => path.to_owned(),
        Some((end, _)) => format!("{}... ({} bytes)", &path[..end], path.len()),
    }
}

/// The blockers of these edits for this task that the text of the paths alone decides, in the
/// order of the edits. Empty when every edit may be written.
pub(crate) fn refusals(task: &Task, edits: &[FileEdit]) -> Vec<String> {
    let mut blockers = Vec::new();
    if edits.is_empty() {
        blockers.push("reply_names_no_file".to_owned());
    }
    let mut seen: HashSet<String> = HashSet::new();
    for edit in edits {
        let path = edit.path.as_str();
        // A Mac does not look at the case of letters, so two names in other cases are one file.
        if !seen.insert(path.to_lowercase()) {
            blockers.push(format!("duplicate_path: {}", shown(path)));
            continue;
        }
        if let Some(blocker) = path_blocker(task, path) {
            blockers.push(blocker);
        }
    }
    blockers.dedup();
    blockers
}

/// Why one path may not be written, if it may not. The first reason that holds is the one given,
/// in the order of the verifier's own scope check.
fn path_blocker(task: &Task, path: &str) -> Option<String> {
    let reason = path_reason(task, path)?;
    Some(format!("{reason}: {}", shown(path)))
}

/// The name of the reason why one path may not be written, if it may not.
fn path_reason(task: &Task, path: &str) -> Option<&'static str> {
    if path.is_empty() || path.contains('\0') || escapes(path) || has_odd_parts(path) {
        return Some("path_escape");
    }
    if Path::new(path).iter().any(super::is_repository) {
        return Some("repository_path");
    }
    if task.protected.iter().any(|pattern| protects(pattern, path)) {
        return Some("protected_path");
    }
    if is_build_control(path) {
        return Some("build_control_path");
    }
    // The disk of a Mac finds `.ENV` and `Target/` by those names too.
    if is_left_out(path) || is_left_out(&path.to_lowercase()) {
        return Some("left_out_path");
    }
    if !task.authorized_files.iter().any(|allowed| allowed == path) {
        return Some("unauthorized_path");
    }
    None
}

/// A path whose text is not one plain name after another: `a//b`, `a/`, `a/./b`. `Path` reads
/// them as plain, but they are not how a task names a file.
fn has_odd_parts(path: &str) -> bool {
    path.split('/').any(|part| part.is_empty() || part == ".") || path.contains('\\')
}

/// Whether the protected entry `pattern` covers `path`: `dir/**` covers everything below `dir`,
/// and anything else the one path. Letters in another case count as the same, because they name
/// the same file on a Mac. Other spellings that the disk takes for the same file, such as another
/// Unicode normalisation, are caught on the disk itself, by [`protected_files`].
pub(crate) fn protects(pattern: &str, path: &str) -> bool {
    let path = path.to_lowercase();
    let pattern = pattern.to_lowercase();
    match pattern.strip_suffix("/**") {
        Some(dir) => path.starts_with(&format!("{dir}/")),
        None => pattern == path,
    }
}

/// Why `path` may not be written in the checkout `root`, as the disk has it now: a directory on
/// the way is a link or not a directory, the disk finds a part under another spelling, or the file
/// is a link, not a file, or has another name elsewhere. Empty when every part either is what it
/// should be or is not there yet. `protected` holds the files that no path may lead to.
pub(crate) fn on_disk(root: &Path, path: &str, protected: &HashSet<(u64, u64)>) -> Vec<String> {
    on_disk_reason(root, path, protected)
        .map(|reason| vec![format!("{reason}: {}", shown(path))])
        .unwrap_or_default()
}

fn on_disk_reason(
    root: &Path,
    path: &str,
    protected: &HashSet<(u64, u64)>,
) -> Option<&'static str> {
    let parts: Vec<Component<'_>> = Path::new(path).components().collect();
    let mut at = root.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        let Component::Normal(name) = part else {
            return Some("path_escape");
        };
        let parent = at.clone();
        at.push(name);
        let last = index + 1 == parts.len();
        let meta = match std::fs::symlink_metadata(&at) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => return Some("path_unreadable"),
        };
        // The disk of a Mac finds `Foo.rs` when `foo.rs` is there, and a name in one Unicode
        // normalisation when the other is there. The directory says which name it has.
        match has_entry(&parent, name) {
            Ok(true) => {}
            Ok(false) => return Some("case_alias"),
            Err(_) => return Some("path_unreadable"),
        }
        let kind = meta.file_type();
        if kind.is_symlink() {
            return Some("symlink_in_path");
        }
        if !last && !kind.is_dir() {
            return Some("not_a_directory_on_the_way");
        }
        if last {
            if !kind.is_file() {
                return Some("not_a_regular_file");
            }
            if protected.contains(&(meta.dev(), meta.ino())) {
                return Some("protected_path");
            }
            if meta.nlink() > 1 {
                return Some("hard_link");
            }
        }
    }
    None
}

/// Whether the directory `parent` has an entry of exactly this name.
fn has_entry(parent: &Path, name: &std::ffi::OsStr) -> std::io::Result<bool> {
    for entry in std::fs::read_dir(parent)? {
        if entry?.file_name() == name {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The files of the checkout `root` that a protected entry of the task covers, among the files of
/// the base, by device and inode. A path that the disk resolves to one of them writes it, whatever
/// its text.
pub(crate) fn protected_files(root: &Path, task: &Task, base: &[String]) -> HashSet<(u64, u64)> {
    base.iter()
        .filter(|file| task.protected.iter().any(|pattern| protects(pattern, file)))
        .filter_map(|file| std::fs::symlink_metadata(root.join(file)).ok())
        .map(|meta| (meta.dev(), meta.ino()))
        .collect()
}

/// What the checkout held before a write, so that a write that fails halfway can be taken back.
#[derive(Debug, Default)]
pub(crate) struct Undo {
    /// Each file that was changed, with its bytes before, `None` when it was not there.
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    /// The directories that were made, the deepest last.
    made: Vec<PathBuf>,
}

impl Undo {
    /// Make `path` in `root` hold `content`, or remove it for `None`. A file that already holds
    /// it is left alone. The bytes go to a new file next to it first, which then takes its name:
    /// a rename replaces a link and never writes through it.
    pub(crate) fn set(
        &mut self,
        root: &Path,
        path: &str,
        content: Option<&[u8]>,
    ) -> Result<(), RunError> {
        let target = root.join(path);
        let before = read_file(&target)?;
        if before.as_deref() == content {
            return Ok(());
        }
        self.files.push((target.clone(), before));
        match content {
            Some(bytes) => {
                self.make_parents(root, &target)?;
                replace(&target, bytes)
            }
            None => {
                std::fs::remove_file(&target).map_err(io("write candidate"))?;
                remove_empty_parents(root, &target);
                Ok(())
            }
        }
    }

    /// Make the directories of `target` below `root` that are not there, and check that the
    /// directory it ends up in is inside `root`.
    fn make_parents(&mut self, root: &Path, target: &Path) -> Result<(), RunError> {
        let Some(parent) = target.parent() else {
            return Err(RunError::Io("write candidate: no directory".to_owned()));
        };
        let mut missing = Vec::new();
        let mut at = parent;
        while !at.exists() && at != root {
            missing.push(at.to_path_buf());
            match at.parent() {
                Some(up) => at = up,
                None => break,
            }
        }
        for directory in missing.into_iter().rev() {
            std::fs::create_dir(&directory).map_err(io("write candidate"))?;
            self.made.push(directory);
        }
        let real_root = root.canonicalize().map_err(io("write candidate"))?;
        let real_parent = parent.canonicalize().map_err(io("write candidate"))?;
        if !real_parent.starts_with(&real_root) {
            return Err(RunError::Io(format!(
                "write candidate: {} is not inside the checkout",
                parent.display()
            )));
        }
        Ok(())
    }

    /// Put back every file and remove every directory that was made. The run stops with an error
    /// anyway, so what cannot be put back is left as it is.
    pub(crate) fn roll_back(self) {
        for (target, before) in self.files.into_iter().rev() {
            let _ = match before {
                Some(bytes) => target
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .map_err(io("write candidate"))
                    .and_then(|()| replace(&target, &bytes)),
                None => std::fs::remove_file(&target).map_err(io("write candidate")),
            };
        }
        for directory in self.made.into_iter().rev() {
            let _ = std::fs::remove_dir(directory);
        }
    }
}

/// Remove the directories of `target` below `root` that are empty now, the deepest first. A file
/// that went back to the base leaves no directory that only it had.
fn remove_empty_parents(root: &Path, target: &Path) {
    let mut at = target.parent();
    while let Some(directory) = at {
        if directory == root || !directory.starts_with(root) {
            break;
        }
        if std::fs::remove_dir(directory).is_err() {
            break;
        }
        at = directory.parent();
    }
}

/// The bytes of a regular file, `None` when nothing is there. Anything else there is an error:
/// the checks before have refused it, so it came later.
fn read_file(target: &Path) -> Result<Option<Vec<u8>>, RunError> {
    match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_file() => std::fs::read(target)
            .map(Some)
            .map_err(io("read candidate")),
        Ok(_) => Err(RunError::Io(format!(
            "write candidate: {} is not a regular file",
            target.display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io("read candidate")(error)),
    }
}

/// Write `bytes` to a new file next to `target`, then rename it to `target`.
fn replace(target: &Path, bytes: &[u8]) -> Result<(), RunError> {
    // A short name, so that a file whose own name is near the limit of 255 bytes can be written.
    let mut temporary = target.with_file_name(format!(".molly-{}", std::process::id()));
    let mut counter = 0u32;
    let mut file = loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && counter < 64 => {
                counter += 1;
                temporary =
                    target.with_file_name(format!(".molly-{}-{counter}", std::process::id()));
            }
            Err(error) => return Err(io("write candidate")(error)),
        }
    };
    // A file that is there keeps its mode, as a write in place would keep it.
    let mode = std::fs::symlink_metadata(target)
        .ok()
        .filter(|meta| meta.file_type().is_file())
        .map(|meta| meta.permissions());
    let written = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| match mode {
            Some(mode) => file.set_permissions(mode),
            None => Ok(()),
        });
    drop(file);
    if let Err(error) = written.and_then(|()| std::fs::rename(&temporary, target)) {
        let _ = std::fs::remove_file(&temporary);
        return Err(io("write candidate")(error));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
