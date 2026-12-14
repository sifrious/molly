//! Runs of a task that names a commit of a real repository.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use molly_verify::git;
use serde_json::{Value, json};

use super::files::with_own_files;
use super::{FakeOllama, Run};

/// Every file below a directory, with what is in it.
pub fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(path).expect("file"));
        }
    }
    found
}

/// Commit all files of a repository, and give the id of the commit.
pub fn commit(repo: &Path) -> String {
    let person = "-c user.name=p -c user.email=p@localhost commit -q -m work";
    for step in ["init -q", "add -A", person] {
        git(repo, &step.split(' ').collect::<Vec<_>>()).expect("git");
    }
    ask(repo, &["rev-parse", "HEAD"])
}

pub fn ask(repo: &Path, question: &[&str]) -> String {
    git(repo, question).expect("git").trim().to_owned()
}

/// Change the task file of a run that has its own files.
pub fn edit_task(run: &Run, edit: impl FnOnce(&mut Value)) {
    let text = std::fs::read(&run.task).expect("task.json");
    let mut task = serde_json::from_slice(&text).expect("json");
    edit(&mut task);
    std::fs::write(&run.task, task.to_string()).expect("task.json");
}

/// A run of a task that names a commit of the repository beside it, with that repository and the
/// commit. The person who works there has changed a file since. The temp directory is one that
/// only this run uses.
pub fn of_a_commit(label: &'static str, model: &FakeOllama) -> (Run, PathBuf, String) {
    let mut run = with_own_files(Run::new(label, &model.url));
    let repo = run.task.with_file_name("calc");
    let id = commit(&repo);
    std::fs::write(repo.join("src/lib.rs"), "// not committed yet\n").expect("write");
    edit_task(&run, |task| task["revision"] = json!(id));
    let temp = run.root.join("temp");
    std::fs::create_dir_all(&temp).expect("mkdir");
    run.env
        .push(("TMPDIR".to_owned(), temp.display().to_string()));
    (run, repo, id)
}

/// What is left in the temp directory of the run.
pub fn left_in_temp(run: &Run) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(run.root.join("temp")).expect("temp");
    entries.flatten().map(|entry| entry.path()).collect()
}
