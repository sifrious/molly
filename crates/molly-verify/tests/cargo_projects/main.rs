//! Candidates for small Rust projects, verified with the real Cargo. The verifier reads three
//! outputs that Cargo and the compiler do not promise to keep: the list of test programs, the
//! source files beside each program, and the lines about each test. When one of them changes,
//! these tests fail.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use molly_verify::{
    Kind, Outcome, Request, Task, Verdict, VerificationCommand, git, scratch_dir, verify,
};

const MANIFEST: &str = "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
const WRONG: &str = "pub fn add(a: u32, b: u32) -> u32 {\n    a * b\n}\n";
const RIGHT: &str = "pub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n";
const FIRST: &str = "#[test]\nfn adds() {\n    assert_eq!(calc::add(2, 3), 5);\n}\n";
const LIB: &str = "src/lib.rs";
const SECOND: &str = "tests/second.rs";
const TEST: &str = "cargo test --offline -j 2";

/// A project in a directory that is removed at the end of a test. The directory has a space and
/// an umlaut in its name, and so has every path that Cargo prints.
struct Project {
    root: PathBuf,
    base: String,
    task: Task,
    verdicts: Cell<usize>,
}

impl Project {
    /// A crate with the file that the candidate writes, a test of it, and these files.
    fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let root = scratch_dir(label).join("gr\u{fc}n (1) x");
        let mut project = Self {
            root,
            base: String::new(),
            task: Task {
                id: "t".to_owned(),
                authorized_files: vec![LIB.to_owned()],
                protected: ["tests/**", "Cargo.toml"].map(str::to_owned).into(),
                required_tests: None,
                verification: vec![command(TEST)],
            },
            verdicts: Cell::new(0),
        };
        if files.iter().any(|(path, _)| *path == "src/tests.rs") {
            project.task.protected.push("src/tests.rs".to_owned());
        }
        let repo = project.repo();
        write(
            &repo,
            &[
                ("Cargo.toml", MANIFEST),
                (LIB, WRONG),
                ("tests/first.rs", FIRST),
            ],
        );
        write(&repo, files);
        let name = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        let commit = ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "base"];
        for step in [
            &["init", "-q"][..],
            &["add", "-A"],
            &[&name[..], &commit].concat(),
        ] {
            git(&repo, step).expect("git");
        }
        let base = git(&repo, &["rev-parse", "HEAD"]).expect("git rev-parse");
        project.base = base.trim().to_owned();
        project
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    /// The verdict about a candidate that writes these files.
    fn verdict(&self, files: &[(&str, &str)]) -> Verdict {
        self.verdicts.set(self.verdicts.get() + 1);
        let scratch = self.root.join(format!("scratch-{}", self.verdicts.get()));
        std::fs::create_dir_all(&scratch).expect("create the scratch directory");
        write(&self.repo(), files);
        git(&self.repo(), &["add", "-A"]).expect("git add");
        let diff = git(&self.repo(), &["diff", "--cached"]).expect("git diff");
        git(&self.repo(), &["reset", "-q", "--hard"]).expect("git reset");
        verify(&Request {
            repo: &self.repo(),
            frozen_base: &self.base,
            candidate_base: &self.base,
            diff: diff.as_bytes(),
            task: &self.task,
            scratch: &scratch,
            tools: &molly_verify::NO_TOOLS,
        })
    }

    /// The outcome for the right patch, with the blockers.
    fn says(&self) -> (Outcome, String) {
        says(&self.verdict(&[(LIB, RIGHT)]))
    }

    /// The same project with another command.
    fn with(mut self, words: &str) -> Self {
        self.task.verification = vec![command(words)];
        self
    }

    /// The same project with these commands, in this order.
    fn with_commands(mut self, words: &[&str]) -> Self {
        self.task.verification = words.iter().map(|words| command(words)).collect();
        self
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.root.parent().expect("a parent"));
    }
}

fn says(verdict: &Verdict) -> (Outcome, String) {
    (verdict.outcome, verdict.blockers.join("\n"))
}

fn command(words: &str) -> VerificationCommand {
    VerificationCommand {
        cmd: words.split(' ').map(str::to_owned).collect(),
        timeout_s: 120,
        kind: Kind::Test,
    }
}

fn write(directory: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
        std::fs::write(path, text).expect("write a file");
    }
}

/// What a PASS confirmed: its files and its tests.
fn confirmed(verdict: &Verdict) -> (Vec<&str>, Vec<&str>) {
    assert_eq!(says(verdict), (Outcome::Pass, String::new()));
    assert!(
        verdict
            .uncertainty
            .iter()
            .any(|line| line.starts_with("pass_means:")),
        "{:?}",
        verdict.uncertainty
    );
    let detail = &verdict.checks.last().expect("a check")["detail"];
    let texts = |name: &str| {
        let list = detail[name].as_array().expect("a list");
        list.iter()
            .map(|text| text.as_str().expect("a text"))
            .collect()
    };
    (texts("files"), texts("protected_tests_confirmed"))
}

fn passes(label: &str, files: &[(&str, &str)]) {
    let project = Project::new(label, files);
    assert_eq!(project.says(), (Outcome::Pass, String::new()), "{files:?}");
}

/// The right patch gets no PASS, because this test did not run.
fn not_confirmed(label: &str, files: &[(&str, &str)], test: &str) {
    let (outcome, says) = Project::new(label, files).says();
    let blocker = format!(
        "tests_not_confirmed: {TEST} exited 0 but did not report these protected tests as ok: {test}"
    );
    assert_eq!((outcome, says), (Outcome::Fail, blocker), "{files:?}");
}

fn needs_a_review(project: &Project, reason: &str) {
    let (outcome, says) = project.says();
    assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
    assert!(
        says.starts_with("tests_unknown: ") && says.ends_with(reason),
        "{says}"
    );
}

const MODULE: &str = "use super::*;\n#[test]\nfn adds_one() {\n    assert_eq!(add(2, 1), 3);\n}\n#[test]\nfn adds_two() {\n    assert_eq!(add(2, 2), 4);\n}\n";

fn with_module(code: &str) -> String {
    format!("{code}#[cfg(test)]\nmod tests;\n")
}

fn passes_with(project: &Project, code: &str) {
    assert_eq!(
        says(&project.verdict(&[(LIB, code)])),
        (Outcome::Pass, String::new())
    );
}

/// A crate whose `build.rs` takes in `build_support.rs` with `mod`, and a task that lets the
/// candidate write that module and `src/lib.rs`.
fn with_a_build_module(label: &str) -> Project {
    let manifest = format!("{MANIFEST}build = \"build.rs\"\n");
    let script = "mod build_support;\nfn main() {\n    build_support::run();\n}\n";
    let files = [
        ("Cargo.toml", &*manifest),
        ("build.rs", script),
        (MODULE_OF_BUILD, "pub fn run() {}\n"),
    ];
    let mut project = Project::new(label, &files);
    project.task.authorized_files = vec![LIB.to_owned(), MODULE_OF_BUILD.to_owned()];
    project
}

const MODULE_OF_BUILD: &str = "build_support.rs";

mod attacks;
mod choice;
mod forms;
mod places;
mod split;
