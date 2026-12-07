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

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use molly_redaction::{EnvPair, Redactor, WorkspaceEnv};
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
        } else if let Some(mode) = refused_mode_line(line) {
            blockers.push(format!("mode_refused: {mode} ({line})"));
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

    blockers.extend(path_blockers(&touched, task));
    blockers.dedup();

    if blockers.is_empty() {
        Ok(touched)
    } else {
        Err(blockers)
    }
}

/// Why each path may not be written, if it may not.
fn path_blockers(paths: &[String], task: &Task) -> Vec<String> {
    let mut blockers = Vec::new();

    for path in paths {
        if escapes(path) {
            blockers.push(format!("path_escape: {path}"));
        } else if task.protected.iter().any(|pattern| matches(pattern, path)) {
            blockers.push(format!("protected_path: {path}"));
        } else if is_build_control(path) {
            blockers.push(format!("build_control_path: {path}"));
        } else if !task.authorized_files.iter().any(|allowed| allowed == path) {
            blockers.push(format!("unauthorized_path: {path}"));
        }
    }

    blockers.dedup();
    blockers
}

/// Files that change how code is built or checked out. Refused even when authorized,
/// because they run code or redirect the build before any test does.
#[must_use]
pub fn is_build_control(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let components: Vec<&str> = lower.split('/').collect();
    let name = components.last().copied().unwrap_or_default();

    components
        .iter()
        .any(|part| *part == ".cargo" || *part == ".git" || part.starts_with(".git"))
        || matches!(
            name,
            "build.rs"
                | "cargo.toml"
                | "cargo.lock"
                | "rust-toolchain"
                | "rust-toolchain.toml"
                | "config.toml"
                | "config"
                | ".gitattributes"
                | ".gitmodules"
                | ".gitignore"
                | ".gitconfig"
                | ".envrc"
                | "makefile"
                | "justfile"
                | "build.zig"
                | "package.json"
                | "composer.json"
                | "go.mod"
        )
}

/// The mode a mode line names when it is not a plain file mode. Git reads modes as
/// octal, so `0120000` and `00120000` are symlinks too.
fn refused_mode_line(line: &str) -> Option<String> {
    let value = [
        "new file mode ",
        "deleted file mode ",
        "new mode ",
        "old mode ",
    ]
    .iter()
    .find_map(|prefix| line.strip_prefix(prefix))
    .or_else(|| {
        line.strip_prefix("index ")
            .and_then(|rest| rest.split(' ').nth(1))
    })?;

    match parse_mode(value.trim()) {
        Some(0o100_644 | 0o100_755 | 0o644 | 0o755) => None,
        Some(mode) => Some(describe_mode(mode)),
        None => Some(format!("unreadable mode {value}")),
    }
}

fn describe_mode(mode: u32) -> String {
    match mode & 0o170_000 {
        0o120_000 => format!("symlink {mode:o}"),
        0o160_000 => format!("gitlink {mode:o}"),
        0o040_000 => format!("directory {mode:o}"),
        _ => format!("{mode:o}"),
    }
}

/// Parse an octal git mode, accepting leading zeros. `None` when it is not octal.
#[must_use]
pub fn parse_mode(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|byte| (b'0'..=b'7').contains(&byte)) {
        return None;
    }

    u32::from_str_radix(value, 8).ok()
}

/// Paths `git apply --numstat -z` says the patch touches. Binary changes are refused.
fn numstat_paths(workspace: &Path, patch: &str) -> Result<Vec<String>, Vec<String>> {
    let output = git_bytes(workspace, &["apply", "--numstat", "-z", patch])
        .map_err(|error| vec![format!("numstat: {error}")])?;
    let mut paths = Vec::new();
    let mut blockers = Vec::new();
    let mut fields = output.split(|byte| *byte == 0).peekable();

    while let Some(record) = fields.next() {
        if record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record).into_owned();
        let mut parts = text.splitn(3, '\t');
        let added = parts.next().unwrap_or_default();
        let _deleted = parts.next();
        let path = parts.next().unwrap_or_default();

        if added == "-" {
            blockers.push("binary_patch".to_owned());
        }

        if path.is_empty() {
            // A rename or copy: the old and new paths follow as their own fields.
            for _ in 0..2 {
                if let Some(next) = fields.next() {
                    paths.push(String::from_utf8_lossy(next).into_owned());
                }
            }
        } else {
            paths.push(path.to_owned());
        }
    }

    if paths.is_empty() {
        blockers.push("no_paths_in_diff".to_owned());
    }

    if blockers.is_empty() {
        Ok(paths)
    } else {
        Err(blockers)
    }
}

/// The scope of the tree as it will run: every changed path and mode from git, and a walk
/// that refuses symlinks, other non-regular files and files git does not report (ignored
/// paths included).
fn tree_scope(request: &Request<'_>, workspace: &Path) -> Result<Vec<String>, Vec<String>> {
    let mut blockers = Vec::new();
    git(workspace, &["add", "-A", "--force"]).map_err(|error| vec![format!("git_add: {error}")])?;
    let raw = git_bytes(
        workspace,
        &[
            "diff",
            "--cached",
            "--raw",
            "--no-renames",
            "-z",
            request.frozen_base,
        ],
    )
    .map_err(|error| vec![format!("diff_raw: {error}")])?;

    let mut changed = Vec::new();
    let mut fields = raw.split(|byte| *byte == 0);
    while let Some(meta) = fields.next() {
        if meta.is_empty() {
            continue;
        }
        let meta = String::from_utf8_lossy(meta).into_owned();
        let Some(path) = fields.next() else { break };
        let path = String::from_utf8_lossy(path).into_owned();
        let new_mode = meta
            .trim_start_matches(':')
            .split(' ')
            .nth(1)
            .unwrap_or_default()
            .to_owned();

        match parse_mode(&new_mode) {
            Some(0o100_644 | 0o100_755 | 0) => {}
            Some(mode) => blockers.push(format!("mode_refused: {} {path}", describe_mode(mode))),
            None => blockers.push(format!("mode_refused: {new_mode} {path}")),
        }
        changed.push(path);
    }
    blockers.extend(path_blockers(&changed, request.task));

    let base_files: Vec<String> = git(
        request.repo,
        &["ls-tree", "-r", "--name-only", request.frozen_base],
    )
    .map_err(|error| vec![format!("ls_tree: {error}")])?
    .lines()
    .map(str::to_owned)
    .collect();
    walk(
        workspace,
        workspace,
        &base_files,
        request.task,
        &mut blockers,
    );

    blockers.dedup();
    if blockers.is_empty() {
        Ok(changed)
    } else {
        Err(blockers)
    }
}

fn walk(root: &Path, dir: &Path, base_files: &[String], task: &Task, blockers: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        blockers.push("tree_unreadable".to_owned());
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();

        if dir == root && relative == ".git" {
            continue;
        }

        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            blockers.push(format!("tree_unreadable: {relative}"));
            continue;
        };
        let kind = meta.file_type();

        if kind.is_symlink() {
            blockers.push(format!("symlink: {relative}"));
        } else if kind.is_dir() {
            walk(root, &path, base_files, task, blockers);
        } else if !kind.is_file() {
            blockers.push(format!("non_regular_file: {relative}"));
        } else if !base_files.contains(&relative) && !task.authorized_files.contains(&relative) {
            blockers.push(format!("unauthorized_path: {relative}"));
        }
    }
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

/// Function names that follow a `#[test]` attribute.
#[must_use]
pub fn test_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut armed = false;

    for line in source.lines().map(str::trim) {
        if line.starts_with("#[test]") {
            armed = true;
        } else if armed && !line.starts_with("#[") {
            let rest = line
                .trim_start_matches("pub ")
                .trim_start_matches("async ")
                .strip_prefix("fn ");
            if let Some(rest) = rest {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    names.push(name);
                }
            }
            armed = false;
        }
    }

    names
}

fn is_cargo_test(cmd: &[String]) -> bool {
    cmd.first()
        .and_then(|program| Path::new(program).file_name())
        .is_some_and(|name| name == "cargo")
        && cmd.iter().skip(1).any(|arg| arg == "test")
}

/// Expected protected tests that libtest did not report as `ok`. A `FAILED` summary or
/// test line also leaves its tests unconfirmed.
#[must_use]
pub fn tests_not_confirmed(stdout: &str, expected: &[String]) -> Vec<String> {
    let summaries: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("test result: "))
        .collect();
    if summaries.is_empty()
        || summaries
            .iter()
            .any(|line| !line.starts_with("test result: ok."))
    {
        return expected.to_vec();
    }

    expected
        .iter()
        .filter(|name| {
            let reports: Vec<&str> = stdout
                .lines()
                .filter_map(|line| line.strip_prefix("test "))
                .filter_map(|rest| rest.rsplit_once(" ... "))
                .filter(|(test, _)| *test == name.as_str() || test.ends_with(&format!("::{name}")))
                .map(|(_, result)| result)
                .collect();
            reports.len() != 1 || reports[0] != "ok"
        })
        .cloned()
        .collect()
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

/// Variables a verification command may see. Everything else is cleared.
const ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
];

/// Replaces local paths in command output so evidence carries no per-user directories.
struct Scrubber {
    pairs: Vec<(String, &'static str)>,
    redactor: Redactor,
}

impl Scrubber {
    fn new(scratch: &Path, workspace: &Path) -> Self {
        let mut pairs: Vec<(String, &'static str)> = Vec::new();
        let mut add = |path: &Path, label: &'static str| {
            let text = path.to_string_lossy().trim_end_matches('/').to_owned();
            if text.len() > 1 {
                pairs.push((text.clone(), label));
                if let Ok(real) = std::fs::canonicalize(path) {
                    pairs.push((real.to_string_lossy().into_owned(), label));
                }
            }
        };
        add(workspace, "<workspace>");
        add(scratch, "<verifier scratch>");
        add(&std::env::temp_dir(), "<tmp>");
        if let Some(home) = std::env::var_os("HOME") {
            add(Path::new(&home), "<home>");
        }
        // Longest first, so a workspace path is not half-replaced by its temp prefix.
        pairs.sort_by_key(|pair| std::cmp::Reverse(pair.0.len()));

        let environment: Vec<EnvPair> = std::env::vars_os()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned().into_bytes(),
                )
            })
            .collect();

        Self {
            pairs,
            redactor: Redactor::new(&environment, &WorkspaceEnv::Absent),
        }
    }

    fn clean(&self, bytes: &[u8]) -> String {
        let mut text = String::from_utf8_lossy(&self.redactor.text(bytes)).into_owned();
        for (path, label) in &self.pairs {
            text = text.replace(path.as_str(), label);
        }
        text
    }
}

/// Kill every process in the group led by `pid`.
fn kill_group(pid: u32) {
    let _ = Command::new("kill")
        .arg("-KILL")
        .arg(format!("-{pid}"))
        .env_clear()
        .env("PATH", "/bin:/usr/bin")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn run_command(
    workspace: &Path,
    target: &Path,
    command: &VerificationCommand,
    scrub: &Scrubber,
) -> (Value, Vec<u8>) {
    let Some((program, args)) = command.cmd.split_first() else {
        return (
            json!({"cmd": command.cmd, "exit_code": null, "timed_out": false, "error": "empty command"}),
            Vec::new(),
        );
    };

    let started = Instant::now();
    let mut builder = Command::new(program);
    builder
        .args(args)
        .current_dir(workspace)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ENV_ALLOWLIST {
        if let Some(value) = std::env::var_os(name) {
            builder.env(name, value);
        }
    }
    builder
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_NET_OFFLINE", "true");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        builder.process_group(0);
    }

    let mut child = match builder.spawn() {
        Ok(child) => child,
        Err(error) => {
            return (
                json!({"cmd": command.cmd, "exit_code": null, "timed_out": false, "error": error.to_string()}),
                Vec::new(),
            );
        }
    };
    let pid = child.id();

    let (sender, receiver) = mpsc::channel::<(bool, Vec<u8>)>();
    if let Some(mut pipe) = child.stdout.take() {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            let _ = sender.send((true, buffer));
        });
    }
    if let Some(mut pipe) = child.stderr.take() {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            let _ = sender.send((false, buffer));
        });
    }
    drop(sender);

    let deadline = Duration::from_secs(command.timeout_s);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() > deadline => {
                timed_out = true;
                kill_group(pid);
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    // Anything the command left running in its group goes too.
    kill_group(pid);

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut open = 2;
    let grace = Instant::now() + Duration::from_secs(3);
    while open > 0 {
        let left = grace.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(left) {
            Ok((true, bytes)) => {
                stdout = bytes;
                open -= 1;
            }
            Ok((false, bytes)) => {
                stderr = bytes;
                open -= 1;
            }
            Err(_) => break,
        }
    }
    let escaped = open > 0;

    let record = json!({
        "cmd": command.cmd,
        "cwd": "<verifier workspace at frozen base + candidate diff>",
        "exit_code": status.and_then(|status| status.code()),
        "timed_out": timed_out,
        "escaped_group": escaped,
        "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "env": "cleared; allowlist PATH HOME USER LOGNAME LANG LC_ALL TMPDIR CARGO_HOME RUSTUP_HOME RUSTUP_TOOLCHAIN, plus CARGO_TARGET_DIR CARGO_TERM_COLOR CARGO_NET_OFFLINE",
        "stdout_sha256": sha256_hex(&stdout),
        "stderr_sha256": sha256_hex(&stderr),
        "stdout_tail": scrub.clean(tail_bytes(&stdout)),
        "stderr_tail": scrub.clean(tail_bytes(&stderr)),
    });

    (record, stdout)
}

fn tail_bytes(bytes: &[u8]) -> &[u8] {
    &bytes[bytes.len().saturating_sub(4000)..]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_are_octal_and_leading_zeros_do_not_hide_a_symlink() {
        assert_eq!(parse_mode("120000"), Some(0o120_000));
        assert_eq!(parse_mode("0120000"), Some(0o120_000));
        assert_eq!(parse_mode("00120000"), Some(0o120_000));
        assert_eq!(parse_mode("12000x"), None);
        assert!(refused_mode_line("new file mode 0120000").is_some());
        assert!(refused_mode_line("new file mode 00120000").is_some());
        assert!(refused_mode_line("new mode 160000").is_some());
        assert!(refused_mode_line("index 0000000..1234567 0120000").is_some());
        assert!(refused_mode_line("new file mode 100644").is_none());
        assert!(refused_mode_line("new file mode 0100755").is_none());
    }

    #[test]
    fn build_control_files_are_recognized_at_any_depth() {
        for path in [
            "build.rs",
            "crates/x/build.rs",
            "Cargo.toml",
            ".cargo/config.toml",
            ".cargo/config",
            "rust-toolchain.toml",
            ".gitattributes",
            ".git/hooks/pre-commit",
            "BUILD.RS",
        ] {
            assert!(is_build_control(path), "{path}");
        }
        assert!(!is_build_control("src/lib.rs"));
    }

    #[test]
    fn test_names_come_from_test_attributes() {
        let source =
            "#[test]\nfn a_b() {}\n#[test]\n#[should_panic]\npub fn c() {}\nfn helper() {}\n";
        assert_eq!(test_names(source), vec!["a_b".to_owned(), "c".to_owned()]);
    }

    #[test]
    fn exit_zero_without_test_lines_is_not_confirmed() {
        let expected = vec!["add_works".to_owned(), "sub_works".to_owned()];
        assert_eq!(tests_not_confirmed("", &expected), expected);
        let half = "running 2 tests\ntest add_works ... ok\n";
        assert_eq!(tests_not_confirmed(half, &expected), expected);
        let ok = "running 2 tests\ntest add_works ... ok\ntest sub_works ... ok\n\ntest result: ok. 2 passed; 0 failed\n";
        assert!(tests_not_confirmed(ok, &expected).is_empty());
        let ignored = "test add_works ... ok\ntest sub_works ... ignored\ntest result: ok. 1 passed; 0 failed; 1 ignored\n";
        assert_eq!(
            tests_not_confirmed(ignored, &expected),
            vec!["sub_works".to_owned()]
        );
        let doubled = "test add_works ... ok\ntest add_works ... ok\ntest sub_works ... ok\ntest result: ok. 3 passed\n";
        assert_eq!(
            tests_not_confirmed(doubled, &expected),
            vec!["add_works".to_owned()]
        );
    }
}
