//! Candidates for small Go modules, verified with the real Go. The verifier reads two outputs: the
//! packages of `go list -json` and the events of `go test -json`. When one of them changes, these
//! tests fail. Without `go` on this machine each test says so and ends.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::Command;

use molly_verify::{
    Kind, NO_TOOLS, Outcome, Request, Task, Verdict, VerificationCommand, git, scratch_dir, verify,
};

const CODE: &str = "calc/calc.go";
const WRONG: &str = "package calc\n\nfunc Add(a, b int) int {\n\treturn a * b\n}\n";
const RIGHT: &str = "package calc\n\nfunc Add(a, b int) int {\n\treturn a + b\n}\n";
const FIRST: &str = "package calc\n\nimport \"testing\"\n\nfunc TestAdds(t *testing.T) {\n\tif got := Add(2, 3); got != 5 {\n\t\tt.Fatalf(\"got %d, want 5\", got)\n\t}\n}\n";
const TEST: &str = "go test ./...";

/// A module in a directory with a space and an umlaut in its name, which is removed at the end.
struct Project {
    root: PathBuf,
    base: String,
    task: Task,
    verdicts: Cell<usize>,
}

impl Project {
    /// A module with the file that the candidate writes, a test of it, and these files. `None` when
    /// this machine has no Go.
    fn new(label: &str, files: &[(&str, &str)], commands: &[&str]) -> Option<Self> {
        if Command::new("go").arg("version").output().is_err() {
            eprintln!("skipped: go is not on this machine");
            return None;
        }
        let root = scratch_dir(label).join("gr\u{fc}n x");
        let mut project = Self {
            root,
            base: String::new(),
            task: Task {
                id: "t".to_owned(),
                authorized_files: vec![CODE.to_owned()],
                protected: vec!["calc/calc_test.go".to_owned()],
                required_tests: None,
                verification: commands.iter().map(|words| command(words)).collect(),
            },
            verdicts: Cell::new(0),
        };
        let test_files = files.iter().map(|(path, _)| *path);
        for path in test_files.filter(|path| path.ends_with("_test.go")) {
            project.task.protected.push(path.to_owned());
        }
        let repo = project.repo();
        write(
            &repo,
            &[
                ("go.mod", "module example.com/calc\n\ngo 1.21\n"),
                (CODE, WRONG),
                ("calc/calc_test.go", FIRST),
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
        Some(project)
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
            tools: &NO_TOOLS,
        })
    }

    /// The outcome for a candidate that writes `code`, with the blockers.
    fn says(&self, code: &str) -> (Outcome, String) {
        let verdict = self.verdict(&[(CODE, code)]);
        // Shown when the test fails.
        for record in &verdict.commands {
            println!("{record:#}");
        }
        (verdict.outcome, verdict.blockers.join("\n"))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.root.parent().expect("a parent"));
    }
}

/// `go test` tests, and the other commands are gates.
fn command(words: &str) -> VerificationCommand {
    VerificationCommand {
        cmd: words.split(' ').map(str::to_owned).collect(),
        timeout_s: 300,
        kind: if words.starts_with("go test") {
            Kind::Test
        } else {
            Kind::Gate
        },
    }
}

fn write(directory: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
        std::fs::write(path, text).expect("write a file");
    }
}

/// The code of a candidate whose `Add` begins with `line`.
fn with(imports: &str, line: &str) -> String {
    format!(
        "package calc\n\n{imports}\n\nfunc Add(a, b int) int {{\n\t{line}\n\treturn a * b\n}}\n"
    )
}

mod attacks;
mod modules;
mod results;
