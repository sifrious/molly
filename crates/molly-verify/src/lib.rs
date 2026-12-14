//! Molly's independent verifier (MME-9523).
//!
//! The verifier decides whether a candidate change succeeded. It is a separate authority
//! from the task loop: it gets frozen inputs (the task, the base revision and the
//! candidate diff), builds its own workspace at the base revision, and never trusts
//! anything the implementing side says about the result. It calls no model.
//!
//! Checks run in order and the first failure decides the verdict: a non-empty diff, the
//! frozen base, no mode and no binary content in the patch text that a plain file does not
//! have, the write scope from what `git apply --numstat -z` reports, a clean apply, the write
//! scope again from the tree after applying (authorized regular files only, no protected or
//! build-control path, no symlink, gitlink or other non-regular file, no path escape),
//! protected-file integrity against the base, and then the project's own test commands. A test
//! command passes only when it exits 0 *and* every protected test is reported as run and `ok`.
//! For `cargo test` the output says so. For Pest and PHPUnit it is the report that the
//! verifier asks them for, compared with the number of tests that they find in the frozen
//! base.
//! A gate, such as `cargo fmt --check`, passes when it exits 0. It is never a reason for a PASS.
//!
//! Nothing here is an OS sandbox. What `isolation: limited` allows is written down in
//! `docs/rust/verifier-isolation.md`.

mod base;
mod cases;
mod checkout;
mod command;
mod commands;
mod finding;
mod git;
mod listing;
mod outcome;
mod packages;
mod php;
mod protected;
mod required;
mod runner;
mod scope;
mod task;
#[cfg(test)]
mod testing;
mod xml;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use scope::{numstat_paths, path_blockers, protected_changes, refused_lines, tree_scope};

pub use finding::{test_names, tests_not_confirmed};
pub use git::{git, git_bytes};
pub use outcome::Outcome;
pub use packages::is_dotenv;
pub use protected::base_files;
pub use required::{Required, has_to_run, required, uncovered};
pub use runner::verification_problems;
pub use scope::{escapes, is_build_control, parse_mode};
pub use task::{Kind, Task, VerificationCommand};

/// What the verifier was asked to check.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    /// The trusted repository holding the base revision.
    pub repo: &'a Path,
    /// The base revision frozen when the task started.
    pub frozen_base: &'a str,
    /// The base revision the candidate diff was made against.
    pub candidate_base: &'a str,
    pub diff: &'a [u8],
    pub task: &'a Task,
    /// A directory the verifier owns for its workspace. It must not exist yet.
    pub scratch: &'a Path,
}

/// The verdict and the evidence behind it.
#[derive(Debug, Clone)]
pub struct Verdict {
    pub outcome: Outcome,
    pub blockers: Vec<String>,
    pub uncertainty: Vec<String>,
    pub checks: Vec<Value>,
    pub commands: Vec<Value>,
}

impl Verdict {
    #[must_use]
    pub fn to_json(&self, request: &Request<'_>) -> Value {
        json!({
            "verifier": "molly-verify",
            "version": env!("CARGO_PKG_VERSION"),
            "task": request.task.id,
            "frozen_base": request.frozen_base,
            "candidate_base": request.candidate_base,
            "diff_sha256": sha256_hex(request.diff),
            "outcome": self.outcome.as_str(),
            "blockers": self.blockers,
            "uncertainty": self.uncertainty,
            "checks": self.checks,
            "commands": self.commands,
        })
    }
}

#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct Run {
    checks: Vec<Value>,
    commands: Vec<Value>,
    uncertainty: Vec<String>,
}

impl Run {
    fn pass(&mut self, name: &str, detail: Value) {
        self.checks
            .push(json!({"check": name, "result": "pass", "detail": detail}));
    }

    fn finish(mut self, outcome: Outcome, name: &str, blockers: Vec<String>) -> Verdict {
        if outcome != Outcome::Pass {
            self.checks
                .push(json!({"check": name, "result": outcome.as_str(), "detail": blockers}));
        }

        Verdict {
            outcome,
            blockers,
            uncertainty: self.uncertainty,
            checks: self.checks,
            commands: self.commands,
        }
    }
}

/// Printed in every verdict, on every OS: no OS sandbox is applied anywhere yet.
pub const ISOLATION: &str = "isolation: limited (MME-7375). Commands run as the invoking user with no OS sandbox, a cleared environment and a killed process group; see docs/rust/verifier-isolation.md for what that does and does not stop.";

/// Verify one candidate diff. Never panics on bad input; every problem becomes a verdict.
#[must_use]
pub fn verify(request: &Request<'_>) -> Verdict {
    let run = Run {
        checks: Vec::new(),
        commands: Vec::new(),
        uncertainty: vec![
            "Evidence separation is by process and directory, not enforced by the OS.".to_owned(),
            ISOLATION.to_owned(),
        ],
    };

    let problems = verification_problems(&request.task.verification);
    if !problems.is_empty() {
        return run.finish(Outcome::NotRun, "verification", problems);
    }
    verify_candidate(request, run)
}

/// Check the diff and the frozen base, and verify the candidate in a workspace of its own.
fn verify_candidate(request: &Request<'_>, mut run: Run) -> Verdict {
    if request.diff.iter().all(u8::is_ascii_whitespace) {
        return run.finish(
            Outcome::Fail,
            "non_empty_diff",
            vec!["empty_diff".to_owned()],
        );
    }
    run.pass("non_empty_diff", json!(request.diff.len()));

    if request.frozen_base != request.candidate_base {
        return run.finish(
            Outcome::Fail,
            "frozen_base",
            vec![format!(
                "stale_base: candidate made against {}, task frozen at {}",
                request.candidate_base, request.frozen_base
            )],
        );
    }
    run.pass("frozen_base", json!(request.frozen_base));

    let blockers = refused_lines(request.diff);
    if !blockers.is_empty() {
        return run.finish(Outcome::Fail, "write_scope", blockers);
    }
    run.pass("write_scope", Value::Null);

    let workspace = match crate::checkout::Checkout::new(request, "workspace") {
        Ok(workspace) => workspace,
        Err(error) => {
            return run.finish(
                Outcome::NotRun,
                "fresh_workspace",
                vec![format!("workspace_unavailable: {error}")],
            );
        }
    };
    run.pass("fresh_workspace", json!("<verifier scratch>/workspace"));

    verify_in(request, workspace.path(), run)
}

fn verify_in(request: &Request<'_>, workspace: &Path, mut run: Run) -> Verdict {
    let patch = request.scratch.join("candidate.diff");

    if let Err(error) = std::fs::write(&patch, request.diff) {
        return run.finish(Outcome::NotRun, "apply", vec![format!("io: {error}")]);
    }

    let patch = patch.to_string_lossy().into_owned();

    // Which paths Git finds in the patch. It comes first, so that a path that leaves the
    // repository is named, and the text of the patch is no source, because it can name others.
    match numstat_paths(workspace, &patch) {
        Ok(paths) => {
            let blockers = path_blockers(&paths, request.task);
            if !blockers.is_empty() {
                return run.finish(Outcome::Fail, "write_scope_numstat", blockers);
            }
            run.pass("write_scope_numstat", json!(paths));
        }
        Err(stop) => return run.finish(stop.outcome, "write_scope_numstat", stop.blockers),
    }

    if let Err(error) = git(workspace, &["apply", "--check", &patch]) {
        return run.finish(
            Outcome::Fail,
            "apply",
            vec![format!("does_not_apply: {error}")],
        );
    }

    if let Err(error) = git(workspace, &["apply", &patch]) {
        return run.finish(
            Outcome::Fail,
            "apply",
            vec![format!("does_not_apply: {error}")],
        );
    }
    run.pass("apply", Value::Null);

    // The tree after applying is what will run, so it decides the scope. Nothing has run yet.
    match tree_scope(request, workspace) {
        Ok(changed) => run.pass("write_scope_tree", json!(changed)),
        Err(stop) => return run.finish(stop.outcome, "write_scope_tree", stop.blockers),
    }

    match protected_changes(request, workspace) {
        Ok(checked) => run.pass("protected_integrity", json!(checked)),
        Err(stop) => return run.finish(stop.outcome, "protected_integrity", stop.blockers),
    }

    commands::verify_commands(request, &request.repo.join("vendor"), workspace, run)
}

/// A fresh directory under the system temp dir, unique to this process and label.
#[must_use]
pub fn scratch_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());

    std::env::temp_dir().join(format!("molly-{label}-{}-{nanos}", std::process::id()))
}

#[cfg(test)]
mod tests;
