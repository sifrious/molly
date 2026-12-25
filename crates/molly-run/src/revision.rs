//! The frozen base that comes from a commit of a real repository. A task names the commit by its
//! full id, so its file says exactly what a run works on.

use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};

use molly_verify::{Base, git, git_bytes, scratch_dir};

use crate::workspace::{MOLLY, left_out, left_out_line, recorded_paths};
use crate::{RunError, Task, io, is_left_out};

/// Why a run cannot work with the `revision` of this task, if it cannot.
pub(crate) fn problem(task: &Task) -> Option<String> {
    let revision = task.revision.as_ref()?;
    if !is_full_id(revision) {
        return Some(format!(
            "revision is {revision}. Give the full id of a commit, 40 or 64 characters of 0-9 and a-f, because a name can mean another commit tomorrow. This prints the id: git rev-parse '{revision}^{{commit}}'"
        ));
    }
    None
}

/// Whether `text` is the full id of a commit: 40 or 64 lowercase hex bytes.
pub(crate) fn is_full_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The sentence that both refusals end with.
const WITHOUT_REVISION: &str =
    "Leave out revision, and give the task a copy of the repository without it.";

/// The paths of a commit that the copy of a run leaves out. `listing` is what
/// `git ls-tree -r -z` says about the commit. The rules are the ones for a directory.
///
/// # Errors
///
/// Returns why no run can work with this commit.
fn paths_left_out(listing: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for entry in listing.split_terminator('\0') {
        let Some((meta, path)) = entry.split_once('\t') else {
            continue;
        };
        let is_link = meta.starts_with("120000 ");
        let is_submodule = meta.starts_with("160000 ");
        if stays_out(path, is_link) {
            out.push(path.to_owned());
        } else if is_link {
            return Err(format!(
                "{path} is a link in this commit, and a run works without links. {WITHOUT_REVISION}"
            ));
        } else if is_submodule {
            return Err(format!(
                "{path} is a submodule in this commit, and its files are in another repository. {WITHOUT_REVISION}"
            ));
        }
    }
    Ok(out)
}

/// Whether the copy of a directory leaves `path` out. `is_link` says whether the entry is a link.
fn stays_out(path: &str, is_link: bool) -> bool {
    let within = Path::new(path);
    if within
        .parent()
        .is_some_and(|parent| parent.starts_with("vendor"))
    {
        is_link || within.file_name().is_some_and(|name| left_out(name, false))
    } else {
        is_left_out(path)
    }
}

/// Freeze the commit `revision` of the repository `repo` in the new repository `trusted`, without
/// the files that a copy leaves out. Gives the id of the base, and those files. Says on stderr
/// which of them a check could need. Writes nothing into `repo`.
///
/// The files do not go through the disk on the way. With `git add` there, a file with the line
/// ends of Windows could get other bytes, and one that Git ignores would be missing.
///
/// # Errors
///
/// Returns [`RunError::Io`] when `repo` does not have this commit, when no run can work with it,
/// and when Git or the disk fails.
pub(crate) fn materialize(
    repo: &Path,
    revision: &str,
    trusted: &Path,
) -> Result<(String, Vec<String>), RunError> {
    let scratch = Scratch::new()?;
    let repo_error = |error: String| RunError::Io(format!("repo {}: {error}", repo.display()));
    let source = copy_commit(repo, revision, scratch.0.join("repository")).map_err(repo_error)?;
    let listing = git_bytes(&source.repository, &["ls-tree", "-r", "-z", revision])
        .map_err(io("git ls-tree"))?;
    let listing = String::from_utf8(listing).map_err(io("a path in the commit"))?;
    let missing = paths_left_out(&listing).map_err(repo_error)?;
    if let Some(line) = left_out_line(worth_a_word(&missing)) {
        eprintln!("{line}");
    }
    let base = commit_without(&missing, &source)?;
    check_out(&source.repository, &base, trusted)?;
    Ok((base, missing))
}

/// The files of `missing` that the journal records, as paths relative to the repository: the `.env`
/// files and the links of `vendor/`. Build output is left out without a list.
pub(crate) fn recorded(missing: &[String]) -> Vec<String> {
    recorded_paths(&worth_a_word(missing))
}

/// Copy exactly the commit with this id into the bare repository `to`. `Base::copy` takes any name
/// of a commit and any directory of a repository, so both are asked here.
fn copy_commit(repo: &Path, id: &str, to: PathBuf) -> Result<Base, String> {
    let below = git(repo, &["rev-parse", "--show-prefix"])?;
    let below = below.trim_end();
    if !below.is_empty() {
        return Err(format!(
            "this is the directory {below} of a repository. With a revision a run works on the whole commit, so name the top of the repository."
        ));
    }
    let base = Base::copy(repo, id, to)?;
    if base.commit != id {
        return Err(format!(
            "revision {id} is the id of a tag. Give the id of its commit, {}.",
            base.commit
        ));
    }
    Ok(base)
}

/// The files in `missing` that a check could need. Nobody expects build output in a copy.
fn worth_a_word(missing: &[String]) -> Vec<PathBuf> {
    missing
        .iter()
        .filter(|path| {
            let path = Path::new(path);
            path.starts_with("vendor") || path.file_name().is_some_and(|name| left_out(name, false))
        })
        .map(PathBuf::from)
        .collect()
}

/// Commit the files of the commit in `source` without the `missing` ones, and without a parent.
/// When none is missing, the new commit has the same tree.
fn commit_without(missing: &[String], source: &Base) -> Result<String, RunError> {
    let directory = &source.repository;
    git(directory, &["read-tree", &source.commit]).map_err(io("git read-tree"))?;
    for chunk in missing.chunks(500) {
        // A command line has room for 1 MB on a Mac, and a path there has at most 1024 bytes.
        let mut args = vec!["--work-tree=.", "update-index", "--force-remove", "--"];
        args.extend(chunk.iter().map(String::as_str));
        git(directory, &args).map_err(io("git update-index"))?;
    }
    let tree = git(directory, &["write-tree"]).map_err(io("git write-tree"))?;
    let args: Vec<&str> = [
        &MOLLY[..],
        &["commit-tree", "-m", "fixture base", tree.trim_end()],
    ]
    .concat();
    let base = git(directory, &args).map_err(io("git commit-tree"))?;
    Ok(base.trim_end().to_owned())
}

/// Make the repository `trusted` with this one commit of `source`, and check it out.
///
/// The files on the disk have to be those of the commit, or the verifier takes them for changes
/// of the candidate. Only the disk knows that: two names can be one file there.
fn check_out(source: &Path, commit: &str, trusted: &Path) -> Result<(), RunError> {
    let repository = trusted.join(".git");
    Base::copy(source, commit, repository.clone()).map_err(RunError::Io)?;
    git(&repository, &["config", "core.bare", "false"]).map_err(io("git config"))?;
    git(trusted, &["checkout", "-q", "-b", "base", commit]).map_err(io("git checkout"))?;
    match changed_file(trusted, commit)? {
        None => Ok(()),
        Some(path) => Err(RunError::Io(format!(
            "{path} is not on this disk as the commit has it, so every patch would seem to change it. Leave out revision, and give the task a copy of the repository."
        ))),
    }
}

/// The first file in the checkout `trusted` that is not what `commit` has.
fn changed_file(trusted: &Path, commit: &str) -> Result<Option<String>, RunError> {
    // Git does not read a file whose time it knows. After this it knows none, and reads them all.
    git(trusted, &["read-tree", commit]).map_err(io("git read-tree"))?;
    let changed = git(trusted, &["diff", "--name-only", "-z"]).map_err(io("git diff"))?;
    Ok(changed.split_terminator('\0').next().map(str::to_owned))
}

/// A directory in the temp directory that only its owner can read, because a commit can have
/// secrets in it that the run must not have. It goes away with this value.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, RunError> {
        // A process that was killed in a run left its copy behind. Removing it now is safe, because
        // the sweep keeps the directory of every process that is still alive.
        molly_verify::remove_stale_scratch();
        // The name carries the clock in nanoseconds, but parallel runs in one process can
        // read the same instant, so a name that is taken gets a counter instead of failing.
        let base = scratch_dir("revision");
        for attempt in 0..1024u32 {
            let path = if attempt == 0 {
                base.clone()
            } else {
                let name = base
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                base.with_file_name(format!("{name}-{attempt}"))
            };
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Scratch(path)),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(io("scratch directory")(err)),
            }
        }
        Err(RunError::Io(
            "scratch directory: every candidate name is taken".to_owned(),
        ))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;
