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
//! A gate, such as `cargo fmt --check`, passes when it exits 0. It is never a reason for a PASS.
//!
//! Nothing here is an OS sandbox. What `isolation: limited` allows is written down in
//! `docs/rust/verifier-isolation.md`.

mod cases;
mod checkout;
mod command;
#[cfg(test)]
mod commands;
mod finding;
mod outcome;
mod packages;
#[cfg(test)]
mod php;
#[cfg(test)]
mod protected;
mod runner;
mod scope;
mod task;
#[cfg(test)]
mod testing;
mod xml;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use command::{Scrubber, run_command};
use finding::{Expected, Finding, classify, decide};
use scope::{numstat_paths, path_blockers, protected_changes, scope_violations, tree_scope};

pub use finding::{test_names, tests_not_confirmed};
pub use outcome::Outcome;
pub use packages::{copy_vendor, is_dotenv};
pub use runner::verification_problems;
pub use scope::{escapes, is_build_control, matches, parse_mode};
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

    let expected = protected_test_names(request);
    let findings = run_commands(request, workspace, &expected, &mut run);

    let (outcome, blockers) = decide(&findings);

    if outcome == Outcome::Pass {
        run.pass(
            "commands",
            json!({"commands": request.task.verification.len(), "protected_tests_confirmed": expected}),
        );
    }

    run.finish(outcome, "commands", blockers)
}

/// Run every command of the task, also after one that failed, and say what each result means.
fn run_commands(
    request: &Request<'_>,
    workspace: &Path,
    expected: &[String],
    run: &mut Run,
) -> Vec<Finding> {
    let scrub = Scrubber::new(request.scratch, workspace);

    let mut findings = Vec::new();

    for command in &request.task.verification {
        let (mut record, stdout) = run_command(workspace, request.scratch, command, &[], &scrub);
        if command.kind == Kind::Gate {
            record["kind"] = json!("gate");
        }
        findings.push(classify(
            command,
            &record,
            &stdout,
            &Expected::Names(expected),
        ));
        run.commands.push(record);
    }

    findings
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

/// What keeps git from reading a file outside the repository: the settings of the person and of
/// the computer, and their lists of ignored files and attributes. The last one keeps it from
/// reading another object than the one that a name stands for.
const OWN_SETTINGS_ONLY: [(&str, &str); 5] = [
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    // Apple's git has a settings file of its own, and reads it whatever GIT_CONFIG_SYSTEM names.
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("XDG_CONFIG_HOME", "/dev/null"),
    // `git replace` can put another commit, tree or file in the place of one of the base.
    ("GIT_NO_REPLACE_OBJECTS", "1"),
];

/// Whether git gets this variable. The ones that begin with `GIT_` can lead a command away from
/// its own directory, to another repository, index, hook or author, and git gets new ones. So
/// none of them passes, except the dates of a commit, which name nothing.
fn git_may_see(variable: &str) -> bool {
    !variable.starts_with("GIT_") || variable.ends_with("_DATE")
}

/// Run git in `dir` as [`git_bytes`] does, and return stdout as text, or stderr as the error.
///
/// # Errors
///
/// Returns git's stderr when git exits non-zero or cannot start.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_bytes(dir, args).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Run git in `dir`, with the settings of the repository alone and without hooks, whatever the
/// environment names, and return raw stdout, or stderr as the error.
///
/// # Errors
///
/// Returns git's stderr when git exits non-zero or cannot start.
pub fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if !git_may_see(&name.to_string_lossy()) {
            command.env_remove(&name);
        }
    }
    let output = command
        .envs(OWN_SETTINGS_ONLY)
        // A hook of the repository itself is in no settings file. It would run outside the sandbox.
        .args(["-c", "core.hooksPath=/dev/null"])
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

#[cfg(test)]
mod tests;
