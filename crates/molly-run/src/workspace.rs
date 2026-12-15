//! The copy of the repository that a run works on.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use molly_verify::git;
use serde_json::{Value, json};

use crate::command::Command as Step;
use crate::{Options, RunError, io, view};

/// Where one process works on a run.
#[derive(Debug)]
pub(crate) struct Workspace {
    /// The directory of the run.
    pub dir: PathBuf,
    /// The repository copy that the base was frozen in.
    pub trusted: PathBuf,
    /// The frozen revision.
    pub base: String,
    /// Which process this is.
    pub epoch: u64,
}

impl Workspace {
    /// `<dir>/work/candidate-e<epoch>`. Every process has its own checkout, so one
    /// that was killed in the middle of a write leaves nothing for the next one.
    pub fn candidate(&self) -> PathBuf {
        self.dir.join(format!("work/candidate-e{}", self.epoch))
    }

    /// Check out the base into the candidate directory, unless it is there already.
    pub fn check_out(&self) -> Result<(), RunError> {
        let candidate = self.candidate();
        if !candidate.is_dir() {
            git(
                &self.trusted,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "--detach",
                    &candidate.to_string_lossy(),
                    &self.base,
                ],
            )
            .map_err(io("worktree"))?;
        }
        Ok(())
    }

    /// Write `code` to `file` in the candidate, and give the diff against the base.
    /// The file and its directory can be new.
    pub fn apply(&self, file: &str, code: &str) -> Result<String, RunError> {
        let candidate = self.candidate();
        if let Some(parent) = Path::new(file).parent() {
            std::fs::create_dir_all(candidate.join(parent)).map_err(io("write candidate"))?;
        }
        std::fs::write(candidate.join(file), code).map_err(io("write candidate"))?;
        // Without this, git diff leaves out a file that the index does not have.
        git(
            &candidate,
            &["add", "--intent-to-add", "--force", "--", file],
        )
        .map_err(io("git add"))?;
        git(&candidate, &["diff", &self.base]).map_err(io("git diff"))
    }

    /// The verdict of the independent verifier about `diff`.
    pub fn verify(&self, options: &Options, command: &Step, diff: &str) -> Result<Value, RunError> {
        // Each epoch's verifier writes its own directory, so a verifier orphaned by a killed holder
        // cannot overwrite the live one's output.
        let out = self
            .dir
            .join(view::verify_dir(&command.receipt_name(), self.epoch));
        std::fs::create_dir_all(&out).map_err(io("mkdir"))?;
        std::fs::write(out.join("candidate.diff"), diff).map_err(io("write"))?;
        Ok(call_verifier(
            options,
            &self.trusted,
            &self.base,
            &self.dir.join("task.json"),
            &out,
        ))
    }

    /// Remove the candidate checkout. The run is over, so a failure changes nothing.
    pub fn remove(&self) {
        let _ = git(
            &self.trusted,
            &[
                "worktree",
                "remove",
                "--force",
                &self.candidate().to_string_lossy(),
            ],
        );
    }
}

/// Who makes the commits of a run. Nothing here comes from the person who starts it.
pub(crate) const MOLLY: [&str; 6] = [
    "-c",
    "user.name=molly",
    "-c",
    "user.email=molly@localhost",
    "-c",
    "commit.gpgsign=false",
];

/// Copy the fixture into a new repository and commit it. Returns the base revision. Says on
/// stderr which files the copy left out. Copies nothing when it refuses the fixture.
///
/// # Errors
///
/// Returns [`RunError::Io`] when the fixture has a `.git` entry or a link outside of `vendor/`,
/// and when copying or git fails.
pub fn materialize(fixture: &Path, repo: &Path) -> Result<String, RunError> {
    let (missing, files): (Vec<PathBuf>, Vec<PathBuf>) = list(fixture, Path::new(""))?
        .into_iter()
        .partition(|path| stays_out(fixture, path));
    copy(fixture, repo, &files)?;
    if let Some(line) = left_out_line(missing) {
        eprintln!("{line}");
    }

    let steps: [&[&str]; 3] = [
        &["init", "-q", "-b", "base"],
        &["add", "-A"],
        &[&MOLLY[..], &["commit", "-q", "-m", "fixture base"]].concat(),
    ];

    for step in steps {
        git(repo, step).map_err(io("git"))?;
    }

    git(repo, &["rev-parse", "HEAD"])
        .map(|sha| sha.trim().to_owned())
        .map_err(io("git rev-parse"))
}

/// Whether the copy leaves out an entry with this name: the directory of build output,
/// or a file with the secrets of one machine. The name decides it, nothing is read.
pub(crate) fn left_out(name: &OsStr, is_dir: bool) -> bool {
    if is_dir {
        name == "target"
    } else {
        molly_verify::is_dotenv(name)
    }
}

/// The first test that has to run and that the copy left out, by its path. The entries are those
/// of `required_tests`. An entry `dir/**` selects what the base has, so without this nobody would
/// notice the test. One that a `.gitignore` of the copy names is no part of the repository.
///
/// # Errors
///
/// Returns [`RunError::Io`] when a directory of the given repository cannot be read.
pub(crate) fn test_left_out(
    fixture: &Path,
    copy: &Path,
    entries: &[String],
) -> Result<Option<String>, RunError> {
    for entry in entries {
        let Some(directory) = entry.strip_suffix("/**") else {
            continue;
        };
        if fixture.join(directory).is_dir() {
            if let Some(found) = first_left_out(fixture, copy, Path::new(directory), entries)? {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

/// The first test below `inside` that the copy left out. The names of each directory come in
/// their order.
fn first_left_out(
    fixture: &Path,
    copy: &Path,
    inside: &Path,
    entries: &[String],
) -> Result<Option<String>, RunError> {
    let mut found: Vec<std::fs::DirEntry> = std::fs::read_dir(fixture.join(inside))
        .map_err(io("read fixture"))?
        .map(|result| result.map_err(io("read fixture")))
        .collect::<Result<Vec<_>, _>>()?;
    found.sort_by_key(|entry| entry.file_name());
    for entry in found {
        let kind = entry.file_type().map_err(io("read fixture"))?;
        if kind.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let path = inside.join(&name);
        let absent = !copy.join(&path).exists();
        if kind.is_dir() {
            if absent && is_ignored(copy, &path, true) {
                continue;
            }
            if let Some(result) = first_left_out(fixture, copy, &path, entries)? {
                return Ok(Some(result));
            }
            continue;
        }
        if absent
            && molly_verify::has_to_run(&[], Some(entries), path.to_str().unwrap_or(""))
            && !is_ignored(copy, &path, false)
        {
            return Ok(Some(path.to_string_lossy().to_string()));
        }
    }
    Ok(None)
}

/// Whether a `.gitignore` of the copy names this path. The path does not have to exist there.
fn is_ignored(copy: &Path, path: &Path, is_dir: bool) -> bool {
    let mut text = path.to_string_lossy().into_owned();
    if is_dir {
        text.push('/');
    }
    git(copy, &["check-ignore", "-q", "--no-index", "--", &text]).is_ok()
}

/// Whether an entry with this name refuses the repository, because it is a repository that
/// somebody works in, or leads to one. The disk of a Mac does not look at the case of letters.
pub(crate) fn is_repository(name: &OsStr) -> bool {
    name.eq_ignore_ascii_case(".git")
}

/// The line about the files that the copy left out, if there are any.
pub(crate) fn left_out_line(mut files: Vec<PathBuf>) -> Option<String> {
    files.sort();
    if files.is_empty() {
        return None;
    }
    let listed = files
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "repo.warn: left out {listed}. A run works without the .env files of its repository, so that no value in them reaches the model or the evidence, and without the links in its vendor/. A check that needs one of them fails."
    ))
}

/// The files below `dir`, by their paths inside the repository, with the `.env` files and the
/// links in `vendor/`. `inside` is the path of `dir` itself. Refuses a repository that a run
/// must not copy.
fn list(dir: &Path, inside: &Path) -> Result<Vec<PathBuf>, RunError> {
    let in_vendor = inside.starts_with("vendor");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(io("read fixture"))? {
        let entry = entry.map_err(io("read fixture"))?;
        let kind = entry.file_type().map_err(io("read fixture"))?;
        let name = entry.file_name();

        if is_repository(&name) {
            return Err(RunError::Io(format!(
                "repo has a .git entry: {}. A run commits in its copy of the repository, so the copy must not lead to a real one. Give the task a copy without it, for example made with rsync -a --exclude .git. If repo is a repository of yours, you can also name a commit of it in revision. The run then works on that commit, without what is not committed yet.",
                entry.path().display()
            )));
        }

        if kind.is_dir() {
            if in_vendor || !left_out(&name, true) {
                files.extend(list(&entry.path(), &inside.join(&name))?);
            }
        } else if kind.is_symlink() && !in_vendor && !left_out(&name, false) {
            return Err(RunError::Io(format!(
                "fixture contains a symlink: {}",
                entry.path().display()
            )));
        } else {
            files.push(inside.join(&name));
        }
    }
    Ok(files)
}

/// Whether the copy leaves out a path that `list` gives: a file with the name `.env`, or a
/// link. `list` gives links of `vendor/` only, where Composer makes them.
fn stays_out(fixture: &Path, file: &Path) -> bool {
    file.file_name().is_some_and(|name| left_out(name, false)) || fixture.join(file).is_symlink()
}

/// Copy these files of `from` to the same paths in `to`.
fn copy(from: &Path, to: &Path, files: &[PathBuf]) -> Result<(), RunError> {
    std::fs::create_dir_all(to).map_err(io("mkdir"))?;
    for file in files {
        let target = to.join(file);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io("mkdir"))?;
        }
        std::fs::copy(from.join(file), &target).map_err(io("copy"))?;
    }
    Ok(())
}

fn call_verifier(
    options: &Options,
    repo: &Path,
    base: &str,
    task: &Path,
    attempt_dir: &Path,
) -> Value {
    let output = Command::new(&options.verifier)
        .arg("verify")
        .arg("--repo")
        .arg(repo)
        .arg("--base")
        .arg(base)
        .arg("--candidate-base")
        .arg(base)
        .arg("--task")
        .arg(task)
        .arg("--diff")
        .arg(attempt_dir.join("candidate.diff"))
        .arg("--out")
        .arg(attempt_dir)
        .output();

    match output {
        Ok(output) => serde_json::from_slice(&output.stdout).unwrap_or_else(
            |_| json!({"outcome": "NOT_RUN", "blockers": ["verifier_output_unreadable"]}),
        ),
        Err(error) => {
            json!({"outcome": "NOT_RUN", "blockers": [format!("verifier_unavailable: {error}")]})
        }
    }
}

#[cfg(test)]
mod tests;
