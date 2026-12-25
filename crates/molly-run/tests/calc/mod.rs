//! The Milestone 1 fixture `calc` in a repository of its own, and candidates for it that are
//! written by hand.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use molly_run::materialize;
use molly_verify::{Request, Task, Verdict, git, scratch_dir, verify};

pub fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1")
}

pub fn task() -> Task {
    serde_json::from_slice(&std::fs::read(fixture().join("task.json")).expect("task"))
        .expect("task parses")
}

pub struct Repo {
    pub root: PathBuf,
    pub trusted: PathBuf,
    pub base: String,
}

impl Repo {
    pub fn new(label: &str) -> Self {
        let root = scratch_dir(label);
        let trusted = root.join("trusted");
        let base = materialize(&fixture().join("calc"), &trusted).expect("fixture repo");

        Self {
            root,
            trusted,
            base,
        }
    }

    /// Make a candidate diff by editing a fresh worktree at base.
    pub fn candidate(&self, edit: impl FnOnce(&Path)) -> Vec<u8> {
        let work = self.root.join(format!("cand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        git(
            &self.trusted,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                &work.to_string_lossy(),
                &self.base,
            ],
        )
        .expect("worktree");
        edit(&work);
        git(&work, &["add", "-A"]).expect("add");
        let diff = git(&work, &["diff", "--cached", &self.base]).expect("diff");
        git(
            &self.trusted,
            &["worktree", "remove", "--force", &work.to_string_lossy()],
        )
        .expect("remove");

        diff.into_bytes()
    }

    pub fn verify_with(&self, diff: &[u8], candidate_base: &str) -> Verdict {
        let task = task();
        let scratch = self.root.join(format!("verify-{}", diff.len()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).expect("scratch");

        verify(&Request {
            repo: &self.trusted,
            frozen_base: &self.base,
            candidate_base,
            diff,
            task: &task,
            scratch: &scratch,
            tools: &molly_verify::NO_TOOLS,
        })
    }

    pub fn verify(&self, diff: &[u8]) -> Verdict {
        self.verify_with(diff, &self.base.clone())
    }

    pub fn verify_task(&self, diff: &[u8], task: &Task) -> Verdict {
        let scratch = self.root.join(format!("verify-task-{}", diff.len()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).expect("scratch");

        verify(&Request {
            repo: &self.trusted,
            frozen_base: &self.base,
            candidate_base: &self.base,
            diff,
            task,
            scratch: &scratch,
            tools: &molly_verify::NO_TOOLS,
        })
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn set_add(work: &Path, body: &str) {
    let path = work.join("src/lib.rs");
    let source = std::fs::read_to_string(&path).expect("lib.rs");
    let fixed = source.replacen(
        "pub fn add(a: i64, b: i64) -> i64 {\n    a - b\n}",
        &format!("pub fn add(a: i64, b: i64) -> i64 {{\n    {body}\n}}"),
        1,
    );
    assert_ne!(source, fixed, "the fixture changed shape");
    std::fs::write(path, fixed).expect("write");
}

pub fn blockers(verdict: &Verdict) -> String {
    verdict.blockers.join(" | ")
}
