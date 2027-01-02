//! What keeps the commands of a verification in (MME-9798, MME-9801 and MME-9313). On macOS each
//! command starts under `sandbox-exec` with a profile of its own verification, and on Linux under
//! `bwrap` with namespaces of its own, after a self-test has shown that the sandbox holds. Without
//! a sandbox that holds, and on any other system, no command runs. Only when a developer opts out
//! do the commands run without one: with a cleared environment, in a process group of their own,
//! and with nothing else around them. `docs/rust/verifier-isolation.md` says what each way stops
//! and what it does not.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

#[cfg(target_os = "macos")]
mod darwin;
// Tests on every system compile it, because most of it can be tested without Linux.
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux;
#[cfg(target_os = "macos")]
mod seatbelt;

/// With the value `1`, commands run without a sandbox. Only for development: the verdict says
/// `limited` then.
pub const ALLOW_UNISOLATED: &str = "MOLLY_VERIFY_ALLOW_UNISOLATED";

/// Another program in place of `/usr/bin/sandbox-exec`, or of `/usr/bin/bwrap` on Linux. The
/// self-test decides about it as about the real one, and a verdict whose commands ran under it
/// names it.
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
/// Why no command runs on a system that is neither macOS nor Linux.
#[cfg_attr(any(target_os = "macos", target_os = "linux"), allow(dead_code))]
const NO_SANDBOX: &str = "the verifier has no OS sandbox on this OS; MOLLY_VERIFY_ALLOW_UNISOLATED=1 runs the commands without one";

/// The file that process `pid` runs, as the kernel knows it. It works for a process of any user,
/// and `argv[0]` does not change it.
#[cfg(target_os = "macos")]
pub fn executable_path(pid: u32) -> std::io::Result<String> {
    darwin::executable_path(i32::try_from(pid).map_err(std::io::Error::other)?)
}

/// How the commands of one verification start.
pub(crate) enum Containment {
    /// Without a sandbox: a cleared environment and a process group of their own. The text says why.
    Limited(&'static str),
    /// Under `sandbox-exec`, with a profile that passed its self-test.
    #[cfg(target_os = "macos")]
    Seatbelt(Box<seatbelt::Seatbelt>),
    /// Under `bwrap`, with namespaces that passed their self-test.
    #[cfg(any(target_os = "linux", test))]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Bubblewrap(Box<linux::Bubblewrap>),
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

    fn to_json(self, sandbox: &Sandbox) -> Value {
        json!({
            "enforced": {
                "processes": {"maximum": self.processes, "method": sandbox.process_method, "poll_ms": RESOURCE_POLL_MS},
                "memory_mb": {"maximum": self.memory_bytes / (1024 * 1024), "method": "resident-memory watchdog", "poll_ms": RESOURCE_POLL_MS},
                "cpu_seconds_per_process": {"maximum": self.cpu_seconds, "method": "RLIMIT_CPU"},
                "file_mb_per_process": {"maximum": self.file_bytes / (1024 * 1024), "method": "RLIMIT_FSIZE"},
                "verdict_output_tail_bytes": 4000,
            },
            "open": sandbox.open,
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
    /// repository `given`. An error when this system has no sandbox, or when the self-test of the
    /// sandbox fails. No command may run then.
    pub(crate) fn start(
        scratch: &Path,
        given: &Path,
        workspace: &Path,
        protected: &[PathBuf],
        tools: &crate::Tools,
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
                &program, scratch, given, workspace, protected, tools, limits,
            )
            .map(Box::new)
            .map(Self::Seatbelt)
        }
        #[cfg(target_os = "linux")]
        {
            let program = std::env::var_os(SANDBOX_EXEC)
                .map_or_else(|| linux::BWRAP.into(), std::path::PathBuf::from);
            let limits = ResourceLimits::from_environment()?;
            linux::Bubblewrap::start(
                &program,
                Path::new("/proc"),
                scratch,
                given,
                workspace,
                protected,
                tools,
                limits,
            )
            .map(Box::new)
            .map(Self::Bubblewrap)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = (scratch, given, workspace, protected, tools);
            Err(NO_SANDBOX.to_owned())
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
            #[cfg(any(target_os = "linux", test))]
            Self::Bubblewrap(bubblewrap) => bubblewrap.command(program),
        }
    }

    pub(crate) fn apply_resource_limits(&self, command: &mut Command) {
        match self {
            Self::Limited(_) => {
                let _ = command;
            }
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => seatbelt.apply_resource_limits(command),
            #[cfg(any(target_os = "linux", test))]
            Self::Bubblewrap(bubblewrap) => bubblewrap.apply_resource_limits(command),
        }
    }

    pub(crate) fn resource_usage(&self) -> Option<Result<ResourceUsage, String>> {
        match self {
            Self::Limited(_) => None,
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some(seatbelt.resource_usage()),
            #[cfg(any(target_os = "linux", test))]
            Self::Bubblewrap(bubblewrap) => Some(bubblewrap.resource_usage()),
        }
    }

    pub(crate) fn limits(&self) -> Option<ResourceLimits> {
        match self {
            Self::Limited(_) => None,
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some(seatbelt.limits()),
            #[cfg(any(target_os = "linux", test))]
            Self::Bubblewrap(bubblewrap) => Some(bubblewrap.limits()),
        }
    }

    pub(crate) fn stop(&self) -> Option<Swept> {
        match self {
            Self::Limited(_) => None,
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some(seatbelt.sweep(None)),
            #[cfg(any(target_os = "linux", test))]
            Self::Bubblewrap(bubblewrap) => Some(bubblewrap.sweep()),
        }
    }

    /// The variables that the sandbox sets on top of the cleared environment, and how the record
    /// of a command names them. `None` without a sandbox.
    pub(crate) fn environment(&self) -> Option<(Vec<(&'static str, OsString)>, &'static str)> {
        match self {
            Self::Limited(_) => None,
            #[cfg(target_os = "macos")]
            Self::Seatbelt(seatbelt) => Some((seatbelt.environment(), seatbelt::ENVIRONMENT)),
            #[cfg(any(target_os = "linux", test))]
            Self::Bubblewrap(bubblewrap) => Some((bubblewrap.environment(), linux::ENVIRONMENT)),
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
            #[cfg(any(target_os = "linux", test))]
            Self::Bubblewrap(bubblewrap) => Some(bubblewrap.sweep()),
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
            #[cfg(any(target_os = "linux", test))]
            Self::Bubblewrap(bubblewrap) => {
                Isolation::Contained(bubblewrap.other_program(), bubblewrap.limits())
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
    /// No command has run, and none would run without the sandbox of this system.
    Waiting,
    /// Every command ran in the sandbox, which passed its self-test first. The text is the program
    /// that applied it, when that is not the one of the system.
    Contained(Option<String>, ResourceLimits),
    /// The commands run without a sandbox. The text says why.
    Limited(&'static str),
    /// The sandbox was needed and failed its self-test, so no command ran. The text says why.
    Unavailable(String),
}

/// Printed in every verdict whose commands run without a sandbox.
pub const ISOLATION: &str = "isolation: limited (MME-9798, MME-9801). Commands run as the invoking user with no OS sandbox, a cleared environment and a killed process group; see docs/rust/verifier-isolation.md for what that does and does not stop.";

/// What a verdict says about the sandbox of one system.
struct Sandbox {
    mode: &'static str,
    /// What ends the processes that a command leaves behind.
    descendants: &'static str,
    /// How the processes of the sandbox are counted.
    process_method: &'static str,
    /// What stays open in the sandbox. The documentation has the details.
    open: &'static [&'static str],
    /// Added to `open` when `MOLLY_VERIFY_SANDBOX_EXEC` names another program.
    other_program: &'static str,
    /// The line of `uncertainty` when every command ran in the sandbox.
    contained: &'static str,
    /// The line of `uncertainty` when the verification ended before a command ran.
    waiting: &'static str,
    /// The line of `uncertainty` when the sandbox failed its self-test, or there is none.
    unavailable: &'static str,
}

const SEATBELT: Sandbox = Sandbox {
    mode: "macos-seatbelt",
    descendants: "sandbox-membership-sweep",
    process_method: "sandbox-membership watchdog",
    open: &[
        "sandbox-exec is an interface that Apple marks as deprecated",
        "reads of system paths, CARGO_HOME except its credentials files, RUSTUP_HOME, and directories outside the denied areas stay allowed",
        "process information remains visible",
        "the process and memory watchdog polls every 250 ms, so a fast spike can briefly exceed a ceiling",
        "RLIMIT_CPU is per process and RLIMIT_FSIZE is per process and file, not a total scratch-directory quota",
        "forged test output is caught only by the checks of the verifier",
    ],
    other_program: "the sandbox was applied by another program than /usr/bin/sandbox-exec, and the self-test cannot tell one that puts only the probe in it",
    contained: "isolation: macos-seatbelt (MME-9798, MME-9801). Commands run under sandbox-exec: no network, no reads of the home directory, Cargo credentials, /Users, /Volumes, the given repository or temp directories outside the verifier scratch directory, no writes outside it or to protected files and their parent entries, resource ceilings, and a sandbox-membership sweep after each command; see docs/rust/verifier-isolation.md for what stays open.",
    waiting: "isolation: macos-seatbelt (MME-9798, MME-9801). The verification ended before any command ran, so nothing ran in the sandbox; see docs/rust/verifier-isolation.md.",
    unavailable: "isolation: unavailable (MME-9798, MME-9801). The sandbox or its resource settings were unavailable, so no command ran; see docs/rust/verifier-isolation.md.",
};

const BUBBLEWRAP: Sandbox = Sandbox {
    mode: "linux-bubblewrap",
    descendants: "pid-namespace",
    process_method: "mount-namespace watchdog",
    open: &[
        "commands share the kernel with the machine, and no seccomp filter narrows their system calls",
        "reads of /usr, /bin, /sbin, /lib, /lib32, /lib64, /libx32, /etc, /opt, /nix/store, /gnu/store, CARGO_HOME except the credentials files that it had at the start, RUSTUP_HOME and the tool directories stay allowed",
        "bwrap takes at most 9000 arguments, so a task with more than about 2600 protected files and directories above them gets NOT_RUN, and a command of more than 1000 words can fail to start",
        "when bwrap itself fails after the self-test, that counts as a failed command, so the verdict can be FAIL",
        "a process that a command leaves behind is killed and not reported",
        "a connection is refused as by a closed port, so a test that needs the network fails and the verdict is FAIL",
        "the process and memory watchdog polls every 250 ms, so a fast spike can briefly exceed a ceiling",
        "RLIMIT_CPU is per process and RLIMIT_FSIZE is per process and file, not a total scratch-directory quota",
        "forged test output is caught only by the checks of the verifier",
    ],
    other_program: "the sandbox was applied by another program than /usr/bin/bwrap, and the self-test cannot tell one that puts only the probe in it",
    contained: "isolation: linux-bubblewrap (MME-9313). Commands run under bwrap in user, mount, PID, network, IPC and UTS namespaces of their own: no network, no files except system paths, CARGO_HOME without its credentials, RUSTUP_HOME, the tool directories and the verifier scratch directory, no writes outside the scratch directory or to protected files and their parent entries, resource ceilings, and no process left after a command; see docs/rust/verifier-isolation.md for what stays open.",
    waiting: "isolation: linux-bubblewrap (MME-9313). The verification ended before any command ran, so nothing ran in the sandbox; see docs/rust/verifier-isolation.md.",
    unavailable: "isolation: unavailable (MME-9313). The sandbox or its resource settings were unavailable, so no command ran; see docs/rust/verifier-isolation.md.",
};

/// For a system where the verifier has no sandbox, so that no command runs.
const UNSUPPORTED: Sandbox = Sandbox {
    mode: "unsupported",
    descendants: "not_enforced",
    process_method: "none",
    open: &["the verifier has no OS sandbox on this OS, so it runs no command"],
    other_program: "",
    contained: "isolation: unsupported (MME-9313). The verifier has no OS sandbox on this OS; see docs/rust/verifier-isolation.md.",
    waiting: "isolation: unsupported (MME-9313). The verification ended before any command ran, and the verifier has no OS sandbox on this OS; see docs/rust/verifier-isolation.md.",
    unavailable: "isolation: unavailable (MME-9313). The verifier has no OS sandbox on this OS, so no command ran; see docs/rust/verifier-isolation.md.",
};

/// The sandbox of the system that this program runs on.
const HERE: Sandbox = if cfg!(target_os = "macos") {
    SEATBELT
} else if cfg!(target_os = "linux") {
    BUBBLEWRAP
} else {
    UNSUPPORTED
};

/// Printed in every verdict whose commands run in the sandbox of this system.
pub const ISOLATION_CONTAINED: &str = HERE.contained;

const SEPARATION: &str = "Evidence separation is by process and directory, not enforced by the OS.";
const SEPARATION_CONTAINED: &str = "Evidence separation is enforced by the sandbox only where the evidence is in an area that it does not let the commands read or write, such as the home directory or a temp directory.";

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
        } else {
            Self::Waiting
        }
    }

    /// The object `isolation` of the verdict.
    pub(crate) fn to_json(&self) -> Value {
        self.to_json_with(&HERE)
    }

    /// The same for the sandbox of any system, so that tests read the words of each one.
    fn to_json_with(&self, sandbox: &Sandbox) -> Value {
        let (mode, controls, descendants, self_test) = match self {
            Self::Waiting => (sandbox.mode, "not_applied", "not_applied", "not_run"),
            Self::Contained(_, _) => (sandbox.mode, "enforced", sandbox.descendants, "passed"),
            Self::Limited(_) => ("limited", "not_enforced", "process-group-only", "not_run"),
            Self::Unavailable(_) => (sandbox.mode, "not_enforced", "not_enforced", "failed"),
        };
        let mut limits = match self {
            Self::Contained(_, limits) => limits.to_json(sandbox),
            Self::Limited(_) => json!({"enforced": {}, "open": LIMITED_LIMITS}),
            _ => json!({"enforced": {}, "open": sandbox.open}),
        };
        if let Self::Contained(Some(_), _) = self {
            if let Some(open) = limits["open"].as_array_mut() {
                open.push(json!(sandbox.other_program));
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
            Self::Waiting => [SEPARATION, HERE.waiting],
            Self::Contained(_, _) => [SEPARATION_CONTAINED, ISOLATION_CONTAINED],
            Self::Limited(_) => [SEPARATION, ISOLATION],
            Self::Unavailable(_) => [SEPARATION, HERE.unavailable],
        }
    }
}

#[cfg(test)]
mod tests;
