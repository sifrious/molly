//! Molly's independent verifier (MME-9523).
//!
//! The verifier decides whether a candidate change succeeded. It is a separate authority
//! from the task loop: it gets frozen inputs (the task, the base revision and the
//! candidate diff), builds its own workspace at the base revision, and never trusts
//! anything the implementing side says about the result. It calls no model.
//!
//! Checks run in order and the first failure decides the verdict: a non-empty diff, the
//! frozen base, the write scope (authorized files only, no protected path, no symlink,
//! no path escape, no binary patch), a clean apply, protected-file integrity against the
//! base, and then the project's own test commands.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The verdict values from MME-5240.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail,
    ReviewRequired,
    NotRun,
}

impl Outcome {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Pass => "PASS",
            Outcome::Fail => "FAIL",
            Outcome::ReviewRequired => "REVIEW_REQUIRED",
            Outcome::NotRun => "NOT_RUN",
        }
    }
}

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

/// Verify one candidate diff. Never panics on bad input; every problem becomes a verdict.
#[must_use]
pub fn verify(request: &Request<'_>) -> Verdict {
    let mut run = Run {
        checks: Vec::new(),
        commands: Vec::new(),
        uncertainty: vec![
            "Evidence separation is by process and directory, not enforced by the OS.".to_owned(),
        ],
    };

    if cfg!(target_os = "macos") {
        run.uncertainty.push(
            "isolation: limited (MME-7375). Commands run as the same user with no OS sandbox."
                .to_owned(),
        );
    }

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
    run.pass("fresh_workspace", json!(workspace.to_string_lossy()));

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

    if let Err(error) = git(workspace, &["apply", &patch]) {
        return run.finish(
            Outcome::Fail,
            "apply",
            vec![format!("does_not_apply: {error}")],
        );
    }
    run.pass("apply", Value::Null);

    match protected_changes(request, workspace) {
        Ok(checked) => run.pass("protected_integrity", json!(checked)),
        Err(blockers) => return run.finish(Outcome::Fail, "protected_integrity", blockers),
    }

    let mut blockers = Vec::new();
    let mut unavailable = Vec::new();

    for command in &request.task.verification {
        let record = run_command(workspace, &request.scratch.join("target"), command);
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

    if blockers.is_empty() {
        run.pass("commands", json!(request.task.verification.len()));
        run.finish(Outcome::Pass, "commands", Vec::new())
    } else {
        run.finish(Outcome::Fail, "commands", blockers)
    }
}

/// Paths the diff touches, or the reasons it breaks the write scope.
fn scope_violations(diff: &[u8], task: &Task) -> Result<Vec<String>, Vec<String>> {
    let text = String::from_utf8_lossy(diff);
    let mut touched: Vec<String> = Vec::new();
    let mut blockers = Vec::new();

    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            for path in rest.split(' ') {
                let path = path
                    .strip_prefix("a/")
                    .or_else(|| path.strip_prefix("b/"))
                    .unwrap_or(path);

                if !touched.iter().any(|known| known == path) {
                    touched.push(path.to_owned());
                }
            }
        } else if is_symlink_mode(line) {
            blockers.push(format!("symlink: {line}"));
        } else if line.starts_with("GIT binary patch") || line.starts_with("Binary files") {
            blockers.push("binary_patch".to_owned());
        } else if let Some(path) = line
            .strip_prefix("rename to ")
            .or_else(|| line.strip_prefix("copy to "))
        {
            touched.push(path.to_owned());
        }
    }

    if touched.is_empty() {
        blockers.push("no_paths_in_diff".to_owned());
    }

    for path in &touched {
        if escapes(path) {
            blockers.push(format!("path_escape: {path}"));
        } else if task.protected.iter().any(|pattern| matches(pattern, path)) {
            blockers.push(format!("protected_path: {path}"));
        } else if !task.authorized_files.iter().any(|allowed| allowed == path) {
            blockers.push(format!("unauthorized_path: {path}"));
        }
    }

    blockers.dedup();

    if blockers.is_empty() {
        Ok(touched)
    } else {
        Err(blockers)
    }
}

/// A mode line or index line that names mode 120000 (a symlink).
fn is_symlink_mode(line: &str) -> bool {
    let mode_line = [
        "new file mode ",
        "deleted file mode ",
        "new mode ",
        "old mode ",
    ]
    .iter()
    .any(|prefix| line.strip_prefix(prefix) == Some("120000"));

    mode_line || (line.starts_with("index ") && line.ends_with(" 120000"))
}

fn escapes(path: &str) -> bool {
    let path = Path::new(path);

    path.is_absolute()
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
}

/// `dir/**` matches anything under `dir/`; anything else matches exactly.
fn matches(pattern: &str, path: &str) -> bool {
    match pattern.strip_suffix("/**") {
        Some(dir) => path.starts_with(&format!("{dir}/")),
        None => pattern == path,
    }
}

/// Every protected file at the base must be byte-identical after the diff is applied.
fn protected_changes(request: &Request<'_>, workspace: &Path) -> Result<usize, Vec<String>> {
    let listing = git(
        request.repo,
        &["ls-tree", "-r", "--name-only", request.frozen_base],
    )
    .map_err(|error| vec![format!("ls_tree: {error}")])?;
    let mut blockers = Vec::new();
    let mut checked = 0;

    for path in listing.lines() {
        if !request
            .task
            .protected
            .iter()
            .any(|pattern| matches(pattern, path))
        {
            continue;
        }

        checked += 1;
        let base = Command::new("git")
            .arg("-C")
            .arg(request.repo)
            .args(["show", &format!("{}:{path}", request.frozen_base)])
            .output();
        let current = std::fs::symlink_metadata(workspace.join(path))
            .ok()
            .filter(|meta| meta.file_type().is_file())
            .and_then(|_| std::fs::read(workspace.join(path)).ok());

        match (base, current) {
            (Ok(base), Some(current)) if base.status.success() && base.stdout == current => {}
            _ => blockers.push(format!("protected_changed: {path}")),
        }
    }

    if blockers.is_empty() {
        Ok(checked)
    } else {
        Err(blockers)
    }
}

fn run_command(workspace: &Path, target: &Path, command: &VerificationCommand) -> Value {
    let Some((program, args)) = command.cmd.split_first() else {
        return json!({"cmd": command.cmd, "exit_code": null, "timed_out": false, "error": "empty command"});
    };

    let started = Instant::now();
    let child = Command::new(program)
        .args(args)
        .current_dir(workspace)
        .env("CARGO_TARGET_DIR", target)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            return json!({"cmd": command.cmd, "exit_code": null, "timed_out": false, "error": error.to_string()});
        }
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let read = |pipe: Option<std::process::ChildStdout>| {
        std::thread::spawn(move || {
            let mut buffer = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut buffer);
            }
            buffer
        })
    };
    let out = read(stdout);
    let err = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(mut pipe) = stderr {
            let _ = pipe.read_to_end(&mut buffer);
        }
        buffer
    });

    let deadline = Duration::from_secs(command.timeout_s);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() > deadline => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };

    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();

    json!({
        "cmd": command.cmd,
        "cwd": "<verifier workspace at frozen base + candidate diff>",
        "exit_code": status.and_then(|status| status.code()),
        "timed_out": timed_out,
        "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "stdout_sha256": sha256_hex(&stdout),
        "stderr_sha256": sha256_hex(&stderr),
        "stdout_tail": tail(&stdout),
        "stderr_tail": tail(&stderr),
    })
}

fn tail(bytes: &[u8]) -> String {
    let start = bytes.len().saturating_sub(4000);

    String::from_utf8_lossy(&bytes[start..]).into_owned()
}

/// Test names from cargo's `test <name> ... FAILED` lines.
fn failing_tests(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|line| {
            line.strip_prefix("test ")
                .and_then(|rest| rest.strip_suffix(" ... FAILED"))
                .map(str::to_owned)
        })
        .collect()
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

/// A fresh directory under the system temp dir, unique to this process and label.
#[must_use]
pub fn scratch_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());

    std::env::temp_dir().join(format!("molly-{label}-{}-{nanos}", std::process::id()))
}
