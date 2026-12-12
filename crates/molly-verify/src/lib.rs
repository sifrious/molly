//! Molly's independent verifier (MME-9523).
//!
//! The verifier decides whether a candidate change succeeded. It is a separate authority
//! from the task loop: it gets frozen inputs (the task, the base revision and the
//! candidate diff), builds its own workspace at the base revision, and never trusts
//! anything the implementing side says about the result. It calls no model.
//!
//! Checks run in order and the first failure decides the verdict: a non-empty diff, the
//! frozen base, the write scope read from the patch text, a clean apply, the write scope
//! again from what `git apply --numstat -z` reports and from the tree after applying
//! (authorized regular files only, no protected or build-control path, no symlink,
//! gitlink or other non-regular file, no path escape, no binary patch), protected-file
//! integrity against the base, and then the project's own test commands. A test command
//! passes only when it exits 0 *and* every protected test is reported as run and `ok`.
//!
//! Nothing here is an OS sandbox. What `isolation: limited` allows is written down in
//! `docs/rust/verifier-isolation.md`.

mod command;
mod finding;
mod outcome;
mod scope;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use command::{Scrubber, run_command};
use finding::{failing_tests, is_cargo_test};
use scope::{
    matches, numstat_paths, path_blockers, protected_changes, scope_violations, tree_scope,
};

pub use finding::{test_names, tests_not_confirmed};
pub use outcome::Outcome;
pub use scope::{is_build_control, parse_mode};

/// One project-native verification command from the task manifest.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationCommand {
    pub cmd: Vec<String>,
    pub timeout_s: u64,
}

/// The frozen task, as the verifier reads it. Fields the verifier does not use are ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct Task {
    pub id: String,
    pub authorized_files: Vec<String>,
    pub protected: Vec<String>,
    pub verification: Vec<VerificationCommand>,
}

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
    let mut run = Run {
        checks: Vec::new(),
        commands: Vec::new(),
        uncertainty: vec![
            "Evidence separation is by process and directory, not enforced by the OS.".to_owned(),
            ISOLATION.to_owned(),
        ],
    };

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

    let touched = match scope_violations(request.diff, request.task) {
        Ok(touched) => touched,
        Err(blockers) => return run.finish(Outcome::Fail, "write_scope", blockers),
    };
    run.pass("write_scope", json!(touched));

    let workspace = request.scratch.join("workspace");
    let added = git(
        request.repo,
        &[
            "worktree",
            "add",
            "--detach",
            &workspace.to_string_lossy(),
            request.frozen_base,
        ],
    );

    if let Err(error) = added {
        return run.finish(
            Outcome::NotRun,
            "fresh_workspace",
            vec![format!("workspace_unavailable: {error}")],
        );
    }
    run.pass("fresh_workspace", json!("<verifier scratch>/workspace"));

    let verdict = verify_in(request, &workspace, run);
    let _ = git(
        request.repo,
        &[
            "worktree",
            "remove",
            "--force",
            &workspace.to_string_lossy(),
        ],
    );

    verdict
}

fn verify_in(request: &Request<'_>, workspace: &Path, mut run: Run) -> Verdict {
    let patch = request.scratch.join("candidate.diff");

    if let Err(error) = std::fs::write(&patch, request.diff) {
        return run.finish(Outcome::NotRun, "apply", vec![format!("io: {error}")]);
    }

    let patch = patch.to_string_lossy().into_owned();

    if let Err(error) = git(workspace, &["apply", "--check", &patch]) {
        return run.finish(
            Outcome::Fail,
            "apply",
            vec![format!("does_not_apply: {error}")],
        );
    }

    // What git itself will touch, read from git rather than from the patch headers.
    match numstat_paths(workspace, &patch) {
        Ok(paths) => {
            let blockers = path_blockers(&paths, request.task);
            if !blockers.is_empty() {
                return run.finish(Outcome::Fail, "write_scope_numstat", blockers);
            }
            run.pass("write_scope_numstat", json!(paths));
        }
        Err(blockers) => return run.finish(Outcome::Fail, "write_scope_numstat", blockers),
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
        Err(blockers) => return run.finish(Outcome::Fail, "write_scope_tree", blockers),
    }

    match protected_changes(request, workspace) {
        Ok(checked) => run.pass("protected_integrity", json!(checked)),
        Err(blockers) => return run.finish(Outcome::Fail, "protected_integrity", blockers),
    }

    let mut blockers = Vec::new();
    let mut unavailable = Vec::new();
    let mut review = Vec::new();
    let expected = protected_test_names(request);
    let scrub = Scrubber::new(request.scratch, workspace);

    for command in &request.task.verification {
        let (record, stdout) =
            run_command(workspace, &request.scratch.join("target"), command, &scrub);
        let exit = record["exit_code"].as_i64();
        let timed_out = record["timed_out"].as_bool() == Some(true);

        if let Some(error) = record["error"].as_str() {
            // The command never ran: that is not evidence about the candidate.
            unavailable.push(format!(
                "command_unavailable: {} ({error})",
                command.cmd.join(" ")
            ));
        } else if timed_out {
            blockers.push(format!("timeout: {}", command.cmd.join(" ")));
        } else if record["escaped_group"].as_bool() == Some(true) {
            blockers.push(format!(
                "process_escaped_group: {} (output was still held open after the group was killed)",
                command.cmd.join(" ")
            ));
        } else if exit != Some(0) {
            let failing = failing_tests(record["stdout_tail"].as_str().unwrap_or_default());
            blockers.push(format!(
                "command_failed: {} (exit {}){}",
                command.cmd.join(" "),
                exit.map_or_else(|| "none".to_owned(), |code| code.to_string()),
                if failing.is_empty() {
                    String::new()
                } else {
                    format!("; failing tests: {}", failing.join(", "))
                }
            ));
        } else if is_cargo_test(&command.cmd) {
            // Exit 0 is not enough: `std::process::exit(0)` in the candidate also exits 0.
            if expected.is_empty() {
                review.push(format!(
                    "no_protected_tests_identified: {}",
                    command.cmd.join(" ")
                ));
            } else {
                let missing = tests_not_confirmed(&String::from_utf8_lossy(&stdout), &expected);
                if !missing.is_empty() {
                    blockers.push(format!(
                        "tests_not_confirmed: {} exited 0 but did not report these protected tests as ok: {}",
                        command.cmd.join(" "),
                        missing.join(", ")
                    ));
                }
            }
        } else {
            review.push(format!(
                "test_run_unconfirmed: {} exited 0; only cargo test output is checked per test so far",
                command.cmd.join(" ")
            ));
        }

        run.commands.push(record);
    }

    if request.task.verification.is_empty() {
        return run.finish(
            Outcome::NotRun,
            "commands",
            vec!["no_verification_commands".to_owned()],
        );
    }

    if !unavailable.is_empty() {
        return run.finish(Outcome::NotRun, "commands", unavailable);
    }

    if !blockers.is_empty() {
        return run.finish(Outcome::Fail, "commands", blockers);
    }

    if !review.is_empty() {
        return run.finish(Outcome::ReviewRequired, "commands", review);
    }

    run.pass(
        "commands",
        json!({"commands": request.task.verification.len(), "protected_tests_confirmed": expected}),
    );
    run.finish(Outcome::Pass, "commands", Vec::new())
}

/// Test names declared with `#[test]` in the protected `.rs` files at the frozen base.
/// They come from the trusted revision, never from the candidate.
fn protected_test_names(request: &Request<'_>) -> Vec<String> {
    let Ok(listing) = git(
        request.repo,
        &["ls-tree", "-r", "--name-only", request.frozen_base],
    ) else {
        return Vec::new();
    };
    let mut names = Vec::new();

    for path in listing.lines().filter(|path| {
        path.ends_with(".rs")
            && request
                .task
                .protected
                .iter()
                .any(|pattern| matches(pattern, path))
    }) {
        let Ok(source) = git(
            request.repo,
            &["show", &format!("{}:{path}", request.frozen_base)],
        ) else {
            continue;
        };
        names.extend(test_names(&source));
    }

    names.sort();
    names.dedup();
    names
}

/// Run git in `dir` and return stdout, or stderr as the error.
///
/// # Errors
///
/// Returns git's stderr when git exits non-zero or cannot start.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// Run git in `dir` and return raw stdout, or stderr as the error.
///
/// # Errors
///
/// Returns git's stderr when git exits non-zero or cannot start.
pub fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;

    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// A fresh directory under the system temp dir, unique to this process and label.
#[must_use]
pub fn scratch_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());

    std::env::temp_dir().join(format!("molly-{label}-{}-{nanos}", std::process::id()))
}
