//! One verification command: how it is run, stopped and recorded.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use molly_redaction::Redactor;
use serde_json::{Value, json};

use crate::contain::Containment;
use crate::contain::{RESOURCE_POLL_MS, ResourceLimits, ResourceUsage, Swept};
use crate::{VerificationCommand, sha256_hex};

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

/// `PATH` without its relative entries. An empty entry or one like `.` or `bin` is looked up
/// from the command's own directory, the workspace, where the candidate could put a `cargo` or
/// a `php` of its own.
pub(crate) fn absolute_entries(path: &std::ffi::OsStr) -> std::ffi::OsString {
    std::env::join_paths(std::env::split_paths(path).filter(|entry| entry.is_absolute()))
        .unwrap_or_default()
}

/// Replaces local paths in command output so evidence carries no per-user directories.
pub(crate) struct Scrubber {
    pairs: Vec<(String, &'static str)>,
    redactor: Redactor,
}

impl Scrubber {
    pub(crate) fn new(scratch: &Path, workspace: &Path) -> Self {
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

        Self {
            pairs,
            redactor: Redactor::of_process(),
        }
    }

    /// The text of these bytes without the directories and the secrets of this machine.
    pub(crate) fn clean(&self, bytes: &[u8]) -> String {
        let mut text = String::from_utf8_lossy(&self.redactor.text(bytes)).into_owned();
        for (path, label) in &self.pairs {
            text = text.replace(path.as_str(), label);
        }
        text
    }
}

/// What a command gave.
pub(crate) struct Output {
    /// What the verdict says about it, with the end of its output.
    pub record: Value,
    /// The whole output, as it was printed.
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// When it started and finished, in RFC 3339 UTC. `None` for a command that never started.
    pub times: Option<(String, String)>,
}

/// The arguments of `kill(1)` for the group led by `pid`. The `--` matters: without it, `kill` of
/// procps 4.0.4 (Linux) reads `-1234` as process -1 and kills everything this user may signal.
fn kill_group_args(pid: u32) -> [String; 3] {
    ["-KILL".to_owned(), "--".to_owned(), format!("-{pid}")]
}

/// Kill every process in the group led by `pid`.
pub(crate) fn kill_group(pid: u32) {
    let _ = Command::new("kill")
        .args(kill_group_args(pid))
        .env_clear()
        .env("PATH", "/bin:/usr/bin")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The process of a command, with a cleared environment, in `contain`. It is not started yet.
fn process(
    contain: &Containment,
    workspace: &Path,
    scratch: &Path,
    program: &str,
    home: Option<&Path>,
) -> Command {
    let mut builder = contain.command(program);
    builder
        .current_dir(workspace)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ENV_ALLOWLIST {
        if let Some(value) = std::env::var_os(name) {
            if *name == "PATH" {
                builder.env(name, absolute_entries(&value));
            } else {
                builder.env(name, value);
            }
        }
    }
    if let Some(home) = home {
        builder.env("HOME", home);
    }
    builder
        .env("CARGO_TARGET_DIR", scratch.join("target"))
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_NET_OFFLINE", "true");
    if let Some((variables, _)) = contain.environment() {
        builder.envs(variables);
    }
    if crate::runner::go::is_go(&[program.to_owned()]) {
        builder.envs(crate::runner::go::environment(workspace, scratch));
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        builder.process_group(0);
    }
    contain.apply_resource_limits(&mut builder);
    builder
}

/// Run a command in `workspace` and in `contain`, with `added` between the program and the words
/// of the task. What it needs besides the workspace is in `scratch`. Every process that the
/// command leaves behind is killed before this returns.
pub(crate) fn run_command(
    workspace: &Path,
    scratch: &Path,
    command: &VerificationCommand,
    added: &[String],
    scrub: &Scrubber,
    contain: &Containment,
) -> Output {
    let empty = |error: &str| Output {
        record: json!({"cmd": command.cmd, "exit_code": null, "timed_out": false, "error": error}),
        stdout: Vec::new(),
        stderr: Vec::new(),
        times: None,
    };

    let Some((program, args)) = command.cmd.split_first() else {
        return empty("empty command");
    };

    let is_vendor = crate::runner::needs_vendor(&command.cmd);
    let home_dir = is_vendor.then_some(scratch.join("home"));

    let started = Instant::now();
    let started_at = SystemTime::now();
    let mut builder = process(contain, workspace, scratch, program, home_dir.as_deref());
    builder.args(added.iter().chain(args.iter()).map(|word| word.as_str()));

    let mut child = match builder.spawn() {
        Ok(child) => child,
        Err(error) => return empty(&error.to_string()),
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
    let limits = contain.limits();
    let mut next_resource_check = Instant::now();
    let mut resource_limit_exceeded = None;
    let mut resource_watchdog_error = None;
    let mut stopped = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() > deadline => {
                timed_out = true;
                kill_group(pid);
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => {
                if Instant::now() >= next_resource_check {
                    next_resource_check = Instant::now() + Duration::from_millis(RESOURCE_POLL_MS);
                    match contain.resource_usage() {
                        Some(Ok(usage)) => {
                            if let Some(configured) = limits {
                                resource_limit_exceeded = exceeded(configured, usage);
                            }
                        }
                        Some(Err(error)) => resource_watchdog_error = Some(error),
                        None => {}
                    }
                    if resource_limit_exceeded.is_some() || resource_watchdog_error.is_some() {
                        stopped = contain.stop();
                        kill_group(pid);
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => break None,
        }
    };
    // Anything the command left running in its group goes too, and in the sandbox everything
    // else that it started.
    kill_group(pid);
    let swept = merge_sweeps(stopped, contain.sweep(pid));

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
    let escaped = open > 0 || swept.as_ref().is_some_and(|swept| swept.outside_group > 0);

    let code = status.and_then(|status| status.code());
    let refused = match &swept {
        Some(_) => not_started(code, &stderr),
        None => None,
    };
    if let Some(error) = refused {
        let mut output = empty(&error);
        output.record["sweep"] = swept.map(|swept| swept.to_json()).unwrap_or_default();
        return output;
    }

    let env = if let Some((_, text)) = contain.environment() {
        text
    } else if is_vendor {
        "cleared; allowlist PATH USER LOGNAME LANG LC_ALL TMPDIR CARGO_HOME RUSTUP_HOME RUSTUP_TOOLCHAIN, plus HOME (an empty directory) CARGO_TARGET_DIR CARGO_TERM_COLOR CARGO_NET_OFFLINE"
    } else {
        "cleared; allowlist PATH HOME USER LOGNAME LANG LC_ALL TMPDIR CARGO_HOME RUSTUP_HOME RUSTUP_TOOLCHAIN, plus CARGO_TARGET_DIR CARGO_TERM_COLOR CARGO_NET_OFFLINE"
    };

    let go = if crate::runner::go::is_go(&command.cmd) {
        crate::runner::go::ENVIRONMENT
    } else {
        ""
    };

    let (printed, complained) = (scrub.clean(&stdout), scrub.clean(&stderr));
    let elapsed = started.elapsed();
    let mut record = json!({
        "cmd": command.cmd,
        "cwd": "<verifier workspace at frozen base + candidate diff>",
        "exit_code": code,
        "timed_out": timed_out,
        "escaped_group": escaped,
        "duration_ms": u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        "env": format!("{env}{go}"),
        "stdout_sha256": sha256_hex(&stdout),
        "stderr_sha256": sha256_hex(&stderr),
        "stdout_tail": tail(&printed),
        "stderr_tail": tail(&complained),
    });
    // The whole output, because the line can be far from its end.
    if let Some(line) = crate::network::denied(&contain.isolation(), code, [&printed, &complained])
    {
        record["network_denied"] = json!(line);
    }

    if let Some(configured) = limits {
        if resource_limit_exceeded.is_none() {
            resource_limit_exceeded = kernel_limit(status.as_ref(), code, configured);
        }
    }
    if let Some(exceeded) = resource_limit_exceeded {
        record["resource_limit_exceeded"] = exceeded;
    }
    if let Some(error) = resource_watchdog_error {
        record["resource_watchdog_error"] = json!(error);
    }

    if let Some(swept) = &swept {
        record["sweep"] = swept.to_json();
    }

    if !added.is_empty() {
        record["added"] = json!(
            added
                .iter()
                .map(|word| scrub.clean(word.as_bytes()))
                .collect::<Vec<_>>()
        );
    }

    Output {
        record,
        stdout,
        stderr,
        times: Some((rfc3339_utc(started_at), rfc3339_utc(started_at + elapsed))),
    }
}

fn exceeded(limits: ResourceLimits, usage: ResourceUsage) -> Option<Value> {
    if usage.processes > limits.processes {
        return Some(json!({
            "limit": "processes",
            "maximum": limits.processes,
            "observed": usage.processes,
            "unit": "processes",
        }));
    }
    (usage.memory_bytes > limits.memory_bytes).then(|| {
        json!({
            "limit": "memory",
            "maximum": limits.memory_bytes,
            "observed": usage.memory_bytes,
            "unit": "bytes",
        })
    })
}

fn kernel_limit(
    status: Option<&std::process::ExitStatus>,
    code: Option<i32>,
    limits: ResourceLimits,
) -> Option<Value> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;

        let signal = status.and_then(std::process::ExitStatus::signal);
        if signal == Some(24) || code == Some(152) {
            return Some(json!({
                "limit": "cpu_seconds_per_process",
                "maximum": limits.cpu_seconds,
                "observed": limits.cpu_seconds,
                "unit": "seconds",
            }));
        }
        if signal == Some(25) || code == Some(153) {
            return Some(json!({
                "limit": "file_bytes_per_process",
                "maximum": limits.file_bytes,
                "observed": limits.file_bytes,
                "unit": "bytes",
            }));
        }
    }
    None
}

fn merge_sweeps(first: Option<Swept>, second: Option<Swept>) -> Option<Swept> {
    match (first, second) {
        (Some(mut first), Some(second)) => {
            first.outside_group += second.outside_group;
            first.in_group += second.in_group;
            first.left = second.left;
            if first.error.is_none() {
                first.error = second.error;
            }
            Some(first)
        }
        (first, second) => first.or(second),
    }
}

/// Why `sandbox-exec` did not start the command, when it says so itself: it exits 71 when the
/// program cannot be started and 65 when the profile cannot be applied, and its message begins
/// with its name. A command that prints the same text and exits so gets `NOT_RUN`, never a PASS.
fn not_started(code: Option<i32>, stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    let message = text.strip_prefix("sandbox-exec: ")?;
    matches!(code, Some(65 | 71)).then(|| message.lines().next().unwrap_or_default().to_owned())
}

/// The end of an output, at most 4,000 bytes. The text has to be clean already: half of a
/// secret that lies across the cut looks like nothing that anybody would replace.
/// A moment as RFC 3339 in UTC with milliseconds, such as `2026-12-24T10:00:00.003Z`.
pub(crate) fn rfc3339_utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs();
    let (year, month, day) = civil_from_days(seconds / 86_400);
    let rest = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60,
        since.subsec_millis()
    )
}

/// The date of a day counted from 1970-01-01, by Howard Hinnant's `civil_from_days`.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

pub(crate) fn tail(text: &str) -> &str {
    let mut start = text.len().saturating_sub(4000);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

#[cfg(test)]
mod tests;
