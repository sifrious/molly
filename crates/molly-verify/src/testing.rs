//! A small repository for the tests in this crate.

use std::path::{Path, PathBuf};

use crate::{Kind, Request, Task, VerificationCommand, git, scratch_dir};

/// A repository with one commit, next to an empty scratch directory. Both are removed at the
/// end of a test.
pub(crate) struct Repository {
    root: PathBuf,
    pub base: String,
    pub task: Task,
}

impl Repository {
    pub(crate) fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let mut repository = Self {
            root: scratch_dir(label),
            base: String::new(),
            task: Task {
                id: "t".to_owned(),
                authorized_files: Vec::new(),
                protected: Vec::new(),
                verification: Vec::new(),
            },
        };
        std::fs::create_dir_all(repository.scratch()).expect("create the scratch directory");
        std::fs::create_dir_all(repository.path()).expect("create the repository");
        git(&repository.path(), &["init", "-q", "-b", "main"]).expect("git init");
        repository.base = repository.commit(files);
        repository
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.root.join("repo")
    }

    pub(crate) fn scratch(&self) -> PathBuf {
        self.root.join("scratch")
    }

    /// Write files into the working tree.
    pub(crate) fn write(&self, files: &[(&str, &str)]) {
        for (path, text) in files {
            write(&self.path().join(path), text);
        }
    }

    /// Write files and commit everything that Git does not ignore. Gives the revision.
    pub(crate) fn commit(&self, files: &[(&str, &str)]) -> String {
        self.write(files);
        let name = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        git(&self.path(), &["add", "-A"]).expect("git add");
        let commit = ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "files"];
        git(&self.path(), &[&name[..], &commit[..]].concat()).expect("git commit");
        let revision = git(&self.path(), &["rev-parse", "HEAD"]).expect("git rev-parse");
        revision.trim().to_owned()
    }

    /// Add a test command to the task.
    pub(crate) fn command(&mut self, words: &str) {
        self.task.verification.push(VerificationCommand {
            cmd: words.split_whitespace().map(str::to_owned).collect(),
            timeout_s: 60,
            kind: Kind::Test,
        });
    }

    /// Call `check` with a request about this repository and its task.
    pub(crate) fn request<T>(&self, check: impl FnOnce(&Request<'_>) -> T) -> T {
        check(&Request {
            repo: &self.path(),
            frozen_base: &self.base,
            candidate_base: &self.base,
            diff: b"",
            task: &self.task,
            scratch: &self.scratch(),
        })
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(crate) fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
    std::fs::write(path, text).expect("write a file");
}
