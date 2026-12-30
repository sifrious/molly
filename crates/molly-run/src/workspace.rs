//! The copy of the repository that a run works on.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use molly_verify::{base_files, git, git_bytes, sha256_hex};
use serde_json::{Value, json};

use crate::command::Command as Step;
use crate::reply::FileEdit;
use crate::{Options, RunError, Task, io, view};

pub(crate) mod scope;

/// The SHA-256 of each protected file by its path, `None` for one that is no regular file.
pub(crate) type Digests = BTreeMap<String, Option<String>>;

/// The answer about a RED that never ran.
fn red_not_run(blocker: &str) -> Value {
    json!({
        "mode": "red",
        "red": {"meaningful": false, "reason": "red_not_run", "failing_tests": []},
        "protected_sha256": {},
        "blockers": [blocker],
    })
}

/// What [`Workspace::apply`] made of a candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Applied {
    /// The candidate holds the edits; this is its diff against the base.
    Diff(String),
    /// Nothing was written, for these reasons.
    Refused(Vec<String>),
}

/// Where one process works on a run.
#[derive(Debug)]
pub(crate) struct Workspace {
    /// The directory of the run.
    pub dir: PathBuf,
    /// The repository copy that the base was frozen in.
    pub trusted: PathBuf,
    /// The repository the task names, which the copy was made from. No tool directory of the
    /// verifier may be in it.
    pub origin: PathBuf,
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

    /// Make the candidate hold exactly these edits on top of the base, and give the diff against
    /// the base. Every authorized file that `edits` does not name goes back to the base, so an
    /// attempt never carries a file of the attempt before it. A file and its directory can be new.
    ///
    /// All or nothing: when one edit may not be written, nothing is, and the answer is
    /// [`Applied::Refused`] with a blocker for each reason. When the disk fails halfway, what was
    /// written is put back before the error returns.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Io`] when the disk or Git fails.
    pub fn apply(&self, task: &Task, edits: &[FileEdit]) -> Result<Applied, RunError> {
        let candidate = self.candidate();
        let mut refused = scope::refusals(task, edits);
        if refused.is_empty() {
            let base =
                molly_verify::base_files(&self.trusted, &self.base).map_err(io("git ls-tree"))?;
            let protected = scope::protected_files(&candidate, task, &base);
            for path in &task.authorized_files {
                refused.extend(scope::on_disk(&candidate, path, &protected));
            }
        }
        if !refused.is_empty() {
            return Ok(Applied::Refused(refused));
        }

        let mut wanted: Vec<(&str, Option<Vec<u8>>)> = Vec::new();
        for path in &task.authorized_files {
            let content = match edits.iter().find(|edit| &edit.path == path) {
                Some(edit) => Some(edit.content.clone().into_bytes()),
                None => self.at_base(path)?,
            };
            wanted.push((path, content));
        }

        // The index of the candidate is put back too when something fails.
        let index_file = self.index_file(&candidate)?;
        let index_before = std::fs::read(&index_file).ok();
        let mut undo = scope::Undo::default();
        let written = (|| {
            for (path, content) in &wanted {
                undo.set(&candidate, path, content.as_deref())?;
            }
            self.index(&candidate, &wanted)?;
            git(&candidate, &["diff", &self.base]).map_err(io("git diff"))
        })();
        match written {
            Ok(diff) => Ok(Applied::Diff(diff)),
            Err(error) => {
                undo.roll_back();
                if let Some(bytes) = index_before {
                    let _ = std::fs::write(&index_file, bytes);
                }
                Err(error)
            }
        }
    }

    /// The index file of the checkout `candidate`.
    fn index_file(&self, candidate: &Path) -> Result<PathBuf, RunError> {
        let path =
            git(candidate, &["rev-parse", "--git-path", "index"]).map_err(io("git rev-parse"))?;
        let path = PathBuf::from(path.trim_end());
        Ok(if path.is_absolute() {
            path
        } else {
            candidate.join(path)
        })
    }

    /// The bytes of `path` in the base, or `None` when the base has no such file.
    pub(crate) fn at_base(&self, path: &str) -> Result<Option<Vec<u8>>, RunError> {
        let listed = git_bytes(
            &self.trusted,
            &["ls-tree", "-z", "--name-only", &self.base, "--", path],
        )
        .map_err(io("git ls-tree"))?;
        if listed.is_empty() {
            return Ok(None);
        }
        git_bytes(&self.trusted, &["show", &format!("{}:{path}", self.base)])
            .map(Some)
            .map_err(io("git show"))
    }

    /// Tell the index of the candidate about the files that are new, and forget the ones that are
    /// gone. Without this, git diff leaves out a file that the index does not have.
    fn index(&self, candidate: &Path, files: &[(&str, Option<Vec<u8>>)]) -> Result<(), RunError> {
        for (path, content) in files {
            if content.is_some() {
                git(
                    candidate,
                    &["add", "--intent-to-add", "--force", "--", path],
                )
                .map_err(io("git add"))?;
            } else {
                git(
                    candidate,
                    &["rm", "--cached", "-q", "--ignore-unmatch", "--", path],
                )
                .map_err(io("git rm"))?;
            }
        }
        Ok(())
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
            &self.origin,
            &self.base,
            &self.dir.join("task.json"),
            &out,
        ))
    }

    /// The verdict of the independent verifier about the unpatched base: the RED of an atomic
    /// task. A verifier that gives no readable answer is a RED that did not run.
    pub fn red(&self, options: &Options) -> Value {
        let out = self.dir.join(view::verify_dir("red", self.epoch));
        if let Err(error) = std::fs::create_dir_all(&out) {
            return red_not_run(&format!("red_output_unavailable: {error}"));
        }
        let output = Command::new(&options.verifier)
            .arg("verify")
            .arg("--red")
            .arg("--repo")
            .arg(&self.trusted)
            .arg("--base")
            .arg(&self.base)
            .arg("--task")
            .arg(self.dir.join("task.json"))
            .arg("--out")
            .arg(&out)
            .arg("--state")
            .arg(&options.state_root)
            .arg("--origin")
            .arg(&self.origin)
            .output();
        match output {
            Ok(output) => serde_json::from_slice(&output.stdout)
                .unwrap_or_else(|_| red_not_run("verifier_output_unreadable")),
            Err(error) => red_not_run(&format!("verifier_unavailable: {error}")),
        }
    }

    /// The SHA-256 of every protected file of the task as the frozen base has it, read from Git.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Io`] when Git cannot list or read the base.
    pub fn protected_at_base(&self, task: &Task) -> Result<Digests, RunError> {
        let mut digests = Digests::new();
        for file in self.protected_files(task)? {
            let bytes = git_bytes(&self.trusted, &["show", &format!("{}:{file}", self.base)])
                .map_err(io("read the base"))?;
            digests.insert(file, Some(sha256_hex(&bytes)));
        }
        Ok(digests)
    }

    /// The SHA-256 of every protected file of the task as the candidate has it now. A file that
    /// is missing, a link or no regular file has none.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Io`] when Git cannot list the base.
    pub fn protected_in_candidate(&self, task: &Task) -> Result<Digests, RunError> {
        let candidate = self.candidate();
        let mut digests = Digests::new();
        for file in self.protected_files(task)? {
            let path = candidate.join(&file);
            let digest = std::fs::symlink_metadata(&path)
                .ok()
                .filter(|meta| meta.file_type().is_file())
                .and_then(|_| std::fs::read(&path).ok())
                .map(|bytes| sha256_hex(&bytes));
            digests.insert(file, digest);
        }
        Ok(digests)
    }

    /// The first link on the way to `file` in the candidate, the file itself included. Writing
    /// through one would change whatever it leads to.
    pub fn link_on_the_way(&self, file: &str) -> Option<String> {
        let mut path = self.candidate();
        let mut inside = PathBuf::new();
        for part in Path::new(file) {
            path.push(part);
            inside.push(part);
            let is_link =
                std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink());
            if is_link {
                return Some(inside.to_string_lossy().into_owned());
            }
        }
        None
    }

    /// The protected files of the task at the frozen base, by their paths.
    fn protected_files(&self, task: &Task) -> Result<Vec<String>, RunError> {
        let files = base_files(&self.trusted, &self.base).map_err(io("list the base"))?;
        Ok(files
            .into_iter()
            .filter(|file| {
                task.protected
                    .iter()
                    .any(|entry| molly_verify::matches_entry(entry, file))
            })
            .collect())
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
    materialize_with_left_out(fixture, repo).map(|(base, _)| base)
}

/// [`materialize`], and the paths of the files that the copy left out, as the journal records them.
/// The paths are relative to `fixture`, and the list is sorted.
///
/// # Errors
///
/// The same as [`materialize`].
pub(crate) fn materialize_with_left_out(
    fixture: &Path,
    repo: &Path,
) -> Result<(String, Vec<String>), RunError> {
    let (missing, files): (Vec<PathBuf>, Vec<PathBuf>) = list(fixture, Path::new(""))?
        .into_iter()
        .partition(|path| stays_out(fixture, path));
    copy(fixture, repo, &files)?;
    let left_out = recorded_paths(&missing);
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

    let base = git(repo, &["rev-parse", "HEAD"])
        .map(|sha| sha.trim().to_owned())
        .map_err(io("git rev-parse"))?;
    Ok((base, left_out))
}

/// The paths of `files` as text, sorted and without repetitions. They are what a journal entry
/// records about the files that a copy left out.
pub(crate) fn recorded_paths(files: &[PathBuf]) -> Vec<String> {
    let mut paths: Vec<String> = files
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    paths.sort();
    paths.dedup();
    paths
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
    origin: &Path,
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
        .arg("--state")
        .arg(&options.state_root)
        .arg("--origin")
        .arg(origin)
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
