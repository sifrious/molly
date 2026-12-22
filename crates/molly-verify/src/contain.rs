//! What keeps the commands of a verification in (MME-9798 and MME-9801). On macOS each command starts under
//! `sandbox-exec` with a profile of its own verification, after a self-test has shown that the
//! profile holds. Elsewhere, and when a developer opts out, the commands run as before: with a
//! cleared environment, in a process group of their own, and with nothing else around them.
//! `docs/rust/verifier-isolation.md` says what each way stops and what it does not.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

#[cfg(target_os = "macos")]
mod darwin;
#[cfg(target_os = "macos")]
mod seatbelt;

/// With the value `1`, commands run without a sandbox on macOS too. Only for development: the
/// verdict says `limited` then.
pub const ALLOW_UNISOLATED: &str = "MOLLY_VERIFY_ALLOW_UNISOLATED";

/// Another `sandbox-exec`, for tests. The self-test decides about it as about the real one, and a
/// verdict whose commands ran under it names it.
pub const SANDBOX_EXEC: &str = "MOLLY_VERIFY_SANDBOX_EXEC";

pub const MAX_PROCESSES: &str = "MOLLY_VERIFY_MAX_PROCESSES";
pub const MAX_MEMORY_MB: &str = "MOLLY_VERIFY_MAX_MEMORY_MB";
pub const MAX_CPU_SECONDS: &str = "MOLLY_VERIFY_MAX_CPU_SECONDS";
pub const MAX_FILE_MB: &str = "MOLLY_VERIFY_MAX_FILE_MB";

const DEFAULT_MAX_PROCESSES: u64 = 256;
const DEFAULT_MAX_MEMORY_MB: u64 = 8 * 1024;
const DEFAULT_MAX_CPU_SECONDS: u64 = 600;
const DEFAULT_MAX_FILE_MB: u64 = 1024;
pub(crate) const RESOURCE_POLL_MS: u64 = 250;

/// Why the commands run without a sandbox.
const OPTED_OUT: &str = "MOLLY_VERIFY_ALLOW_UNISOLATED=1";
const NO_SANDBOX: &str = "the verifier has no OS sandbox on this OS";

/// How the commands of one verification start.
pub(crate) enum Containment {
    /// As before: a cleared environment and a process group of their own. The text says why.
    Limited(&'static str),
    /// Under `sandbox-exec`, with a profile that passed its self-test.
    #[cfg(target_os = "macos")]
    Seatbelt(Box<seatbelt::Seatbelt>),
}

/// What the sweep after a command found: the processes of the sandbox that it killed, and those
/// that it could not.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Swept {
    /// Processes in another process group than the command, such as one after `setsid`.
    pub outside_group: usize,
    /// Processes in the group of the command, which the kill of the group had not ended yet.
    pub in_group: usize,
    /// Processes that were still there after the last round.
    pub left: usize,
    /// Why the processes could not be listed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResourceLimits {
    pub processes: u64,
    pub memory_bytes: u64,
    pub cpu_seconds: u64,
    pub file_bytes: u64,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            processes: DEFAULT_MAX_PROCESSES,
            memory_bytes: DEFAULT_MAX_MEMORY_MB * 1024 * 1024,
            cpu_seconds: DEFAULT_MAX_CPU_SECONDS,
            file_bytes: DEFAULT_MAX_FILE_MB * 1024 * 1024,
        }
    }
}

impl ResourceLimits {
    fn from_environment() -> Result<Self, String> {
        let positive = |name: &str, default: u64| -> Result<u64, String> {
            let Some(value) = std::env::var_os(name) else {
                return Ok(default);
            };
            let shown = value.to_string_lossy();
            shown
                .parse::<u64>()
                .ok()
                .filter(|number| *number > 0)
                .ok_or_else(|| format!("{name} must be a positive integer, got {shown:?}"))
        };
        let megabytes = |name: &str, default: u64| {
            positive(name, default)?
                .checked_mul(1024 * 1024)
                .ok_or_else(|| format!("{name} is too large to express as a number of bytes"))
        };
        Ok(Self {
            processes: positive(MAX_PROCESSES, DEFAULT_MAX_PROCESSES)?,
            memory_bytes: megabytes(MAX_MEMORY_MB, DEFAULT_MAX_MEMORY_MB)?,
            cpu_seconds: positive(MAX_CPU_SECONDS, DEFAULT_MAX_CPU_SECONDS)?,
            file_bytes: megabytes(MAX_FILE_MB, DEFAULT_MAX_FILE_MB)?,
        })
    }

    fn to_json(self) -> Value {
        json!({
            "enforced": {
                "processes": {"maximum": self.processes, "method": "sandbox-membership watchdog", "poll_ms": RESOURCE_POLL_MS},
                "memory_mb": {"maximum": self.memory_bytes / (1024 * 1024), "method": "resident-memory watchdog", "poll_ms": RESOURCE_POLL_MS},
                "cpu_seconds_per_process": {"maximum": self.cpu_seconds, "method": "RLIMIT_CPU"},
                "file_mb_per_process": {"maximum": self.file_bytes / (1024 * 1024), "method": "RLIMIT_FSIZE"},
                "verdict_output_tail_bytes": 4000,
            },
            "open": SEATBELT_LIMITS,
        })
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResourceUsage {
    pub processes: u64,
    pub memory_bytes: u64,
}

impl Swept {
    /// What the record of a command says about the sweep.
    pub(crate) fn to_json(&self) -> Value {
        let mut value = json!({
            "killed_outside_group": self.outside_group,
            "killed_in_group": self.in_group,
            "left_running": self.left,
        });
        if let Some(error) = &self.error {
            value["error"] = json!(error);
        }
        value
    }
}

impl Containment {
    /// The containment for the commands of a verification in `scratch`, about a candidate for the
    /// repository `given`. On macOS this is a Seatbelt profile, and an error when its self-test
    /// fails. No command may run then.
    pub(crate) fn start(
        scratch: &Path,
        given: &Path,
        workspace: &Path,
        protected: &[PathBuf],
        tool_dirs: &[PathBuf],
    ) -> Result<Self, String> {
        if opted_out() {
            return Ok(Self::Limited(OPTED_OUT));
        }
        #[cfg(target_os = "macos")]
        {
            let program = std::env::var_os(SANDBOX_EXEC)
                .map_or_else(|| seatbelt::SANDBOX_EXEC.into(), std::path::PathBuf::from);
            let limits = ResourceLimits::from_environment()?;
            seatbelt::Seatbelt::start(
                &program, scratch, given, workspace, protected, tool_dirs, limits,
            )
            .map(Box::new)
            .map(Self::Seatbelt)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (scratch, given, workspace, protected, tool_dirs);
            Ok(Self::Limited(NO_SANDBOX))
        }
    }

    /// Commands that run without a sandbox, for the tests of the parts that read their output.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self::Limited("a unit test")
    }

    /// The process of `program`, not started yet. Its arguments come after this.
    pub(crate) fn command(&self, program: &str) -> Command {
        match self {
            Self::Limited(_) => Command::new(program),
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => seatbelt.command(program),
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn apply_resource_limits(&self, command: &mut Command) {
        if let Self::Seatbelt(seatbelt) = self {
            seatbelt.apply_resource_limits(command);
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn apply_resource_limits(&self, _command: &mut Command) {}

    pub(crate) fn resource_usage(&self) -> Option<Result<ResourceUsage, String>> {
        match self {
            Self::Limited(_) => None,
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some(seatbelt.resource_usage()),
        }
    }

    pub(crate) fn limits(&self) -> Option<ResourceLimits> {
        match self {
            Self::Limited(_) => None,
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some(seatbelt.limits()),
        }
    }

    pub(crate) fn stop(&self) -> Option<Swept> {
        match self {
            Self::Limited(_) => None,
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some(seatbelt.sweep(None)),
        }
    }

    /// The variables that the sandbox sets on top of the cleared environment, and how the record
    /// of a command names them. `None` without a sandbox.
    pub(crate) fn environment(&self) -> Option<(Vec<(&'static str, OsString)>, &'static str)> {
        match self {
            Self::Limited(_) => None,
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some((seatbelt.environment(), seatbelt::ENVIRONMENT)),
        }
    }

    /// Kill every process that is left in the sandbox, after the command whose process group is
    /// `group` has ended. `None` without a sandbox.
    pub(crate) fn sweep(&self, group: u32) -> Option<Swept> {
        match self {
            Self::Limited(_) => {
                let _ = group;
                None
            }
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some(seatbelt.sweep(i32::try_from(group).ok())),
        }
    }

    /// What the verdict says about this containment.
    pub(crate) fn isolation(&self) -> Isolation {
        match self {
            Self::Limited(reason) => Isolation::Limited(reason),
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => {
                Isolation::Contained(seatbelt.other_program(), seatbelt.limits())
            }
        }
    }
}

fn opted_out() -> bool {
    std::env::var_os(ALLOW_UNISOLATED).is_some_and(|value| value == "1")
}

/// How the commands of a verification ran, as the verdict says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Isolation {
    /// No command has run, and on this Mac they would start in the sandbox.
    Waiting,
    /// Every command ran in the sandbox, which passed its self-test first. The text is the program
    /// that applied it, when that is not `/usr/bin/sandbox-exec`.
    Contained(Option<String>, ResourceLimits),
    /// The commands run without a sandbox. The text says why.
    Limited(&'static str),
    /// The sandbox was needed and failed its self-test, so no command ran. The text says why.
    Unavailable(String),
}

/// Printed in every verdict whose commands run without a sandbox.
pub const ISOLATION: &str = "isolation: limited (MME-9798, MME-9801). Commands run as the invoking user with no OS sandbox, a cleared environment and a killed process group; see docs/rust/verifier-isolation.md for what that does and does not stop.";

/// Printed in every verdict on macOS whose commands run in the sandbox.
pub const ISOLATION_CONTAINED: &str = "isolation: macos-seatbelt (MME-9798, MME-9801). Commands run under sandbox-exec: no network, no reads of the home directory, Cargo credentials, /Users, /Volumes, the given repository or temp directories outside the verifier scratch directory, no writes outside it or to protected files and their parent entries, resource ceilings, and a sandbox-membership sweep after each command; see docs/rust/verifier-isolation.md for what stays open.";

/// Printed in a verdict that ended before a command ran, on a Mac where commands run in the
/// sandbox.
const ISOLATION_WAITING: &str = "isolation: macos-seatbelt (MME-9798, MME-9801). The verification ended before any command ran, so nothing ran in the sandbox; see docs/rust/verifier-isolation.md.";

/// Printed in a verdict whose sandbox failed its self-test.
const ISOLATION_UNAVAILABLE: &str = "isolation: unavailable (MME-9798, MME-9801). The sandbox or its resource settings were unavailable, so no command ran; see docs/rust/verifier-isolation.md.";

const SEPARATION: &str = "Evidence separation is by process and directory, not enforced by the OS.";
const SEPARATION_CONTAINED: &str = "Evidence separation is enforced by the sandbox only where the evidence is in an area that it does not let the commands read or write, such as the home directory or a temp directory.";

/// What stays open in the sandbox. The documentation has the details.
const SEATBELT_LIMITS: [&str; 6] = [
    "sandbox-exec is an interface that Apple marks as deprecated",
    "reads of system paths, CARGO_HOME except its credentials files, RUSTUP_HOME, and directories outside the denied areas stay allowed",
    "process information remains visible",
    "the process and memory watchdog polls every 250 ms, so a fast spike can briefly exceed a ceiling",
    "RLIMIT_CPU is per process and RLIMIT_FSIZE is per process and file, not a total scratch-directory quota",
    "forged test output is caught only by the checks of the verifier",
];

/// Added to the limits when `MOLLY_VERIFY_SANDBOX_EXEC` names another program.
const OTHER_PROGRAM: &str = "the sandbox was applied by another program than /usr/bin/sandbox-exec, and the self-test cannot tell one that puts only the probe in it";

const LIMITED_LIMITS: [&str; 3] = [
    "commands can read and write every file of the user",
    "commands can use the network",
    "a process that leaves the process group and closes its output can outlive the command",
];

impl Isolation {
    /// How commands would run on this machine, before any has.
    pub(crate) fn planned() -> Self {
        if opted_out() {
            Self::Limited(OPTED_OUT)
        } else if cfg!(target_os = "macos") {
            Self::Waiting
        } else {
            Self::Limited(NO_SANDBOX)
        }
    }

    /// The object `isolation` of the verdict.
    pub(crate) fn to_json(&self) -> Value {
        let (mode, controls, descendants, self_test) = match self {
            Self::Waiting => ("macos-seatbelt", "not_applied", "not_applied", "not_run"),
            Self::Contained(_, _) => (
                "macos-seatbelt",
                "enforced",
                "sandbox-membership-sweep",
                "passed",
            ),
            Self::Limited(_) => ("limited", "not_enforced", "process-group-only", "not_run"),
            Self::Unavailable(_) => ("macos-seatbelt", "not_enforced", "not_enforced", "failed"),
        };
        let mut limits = match self {
            Self::Contained(_, limits) => limits.to_json(),
            Self::Limited(_) => json!({"enforced": {}, "open": LIMITED_LIMITS}),
            _ => json!({"enforced": {}, "open": SEATBELT_LIMITS}),
        };
        if let Self::Contained(Some(_), _) = self {
            if let Some(open) = limits["open"].as_array_mut() {
                open.push(json!(OTHER_PROGRAM));
            }
        }
        let mut value = json!({
            "mode": mode,
            "filesystem_read": controls,
            "filesystem_write": controls,
            "network": controls,
            "descendants": descendants,
            "self_test": self_test,
            "limits": limits,
        });
        match self {
            Self::Waiting => value["reason"] = json!("no command ran"),
            Self::Limited(reason) => value["reason"] = json!(reason),
            Self::Unavailable(reason) => value["reason"] = json!(reason),
            Self::Contained(Some(program), _) => value["sandbox_exec"] = json!(program),
            Self::Contained(None, _) => {}
        }
        value
    }

    /// The lines of `uncertainty` about it.
    pub(crate) fn uncertainty(&self) -> [&'static str; 2] {
        match self {
            Self::Waiting => [SEPARATION, ISOLATION_WAITING],
            Self::Contained(_, _) => [SEPARATION_CONTAINED, ISOLATION_CONTAINED],
            Self::Limited(_) => [SEPARATION, ISOLATION],
            Self::Unavailable(_) => [SEPARATION, ISOLATION_UNAVAILABLE],
        }
    }
}

#[cfg(test)]
mod tests;
