//! What keeps the commands of a verification in (MME-7375). On macOS each command starts under
//! `sandbox-exec` with a profile of its own verification, after a self-test has shown that the
//! profile holds. Elsewhere, and when a developer opts out, the commands run as before: with a
//! cleared environment, in a process group of their own, and with nothing else around them.
//! `docs/rust/verifier-isolation.md` says what each way stops and what it does not.

use std::ffi::OsString;
use std::path::Path;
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

/// Why the commands run without a sandbox.
const OPTED_OUT: &str = "MOLLY_VERIFY_ALLOW_UNISOLATED=1";
const NO_SANDBOX: &str = "the verifier has no OS sandbox on this OS";

/// How the commands of one verification start.
pub(crate) enum Containment {
    /// As before: a cleared environment and a process group of their own. The text says why.
    Limited(&'static str),
    /// Under `sandbox-exec`, with a profile that passed its self-test.
    #[cfg(target_os = "macos")]
    Seatbelt(seatbelt::Seatbelt),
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
    pub(crate) fn start(scratch: &Path, given: &Path) -> Result<Self, String> {
        if opted_out() {
            return Ok(Self::Limited(OPTED_OUT));
        }
        #[cfg(target_os = "macos")]
        {
            let program = std::env::var_os(SANDBOX_EXEC)
                .map_or_else(|| seatbelt::SANDBOX_EXEC.into(), std::path::PathBuf::from);
            seatbelt::Seatbelt::start(&program, scratch, given).map(Self::Seatbelt)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (scratch, given);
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
            Self::Seatbelt(seatbelt) => Isolation::Contained(seatbelt.other_program()),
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
    Contained(Option<String>),
    /// The commands run without a sandbox. The text says why.
    Limited(&'static str),
    /// The sandbox was needed and failed its self-test, so no command ran. The text says why.
    Unavailable(String),
}

/// Printed in every verdict whose commands run without a sandbox.
pub const ISOLATION: &str = "isolation: limited (MME-7375). Commands run as the invoking user with no OS sandbox, a cleared environment and a killed process group; see docs/rust/verifier-isolation.md for what that does and does not stop.";

/// Printed in every verdict on macOS whose commands run in the sandbox.
pub const ISOLATION_CONTAINED: &str = "isolation: macos-seatbelt (MME-7375). Commands run under sandbox-exec: no network, no reads of the home directory, /Users, /Volumes, the given repository or the temp directories outside the scratch directory of the verifier, no writes outside it, and every process of the sandbox is killed after each command; see docs/rust/verifier-isolation.md for what stays open.";

/// Printed in a verdict that ended before a command ran, on a Mac where commands run in the
/// sandbox.
const ISOLATION_WAITING: &str = "isolation: macos-seatbelt (MME-7375). The verification ended before any command ran, so nothing ran in the sandbox; see docs/rust/verifier-isolation.md.";

/// Printed in a verdict whose sandbox failed its self-test.
const ISOLATION_UNAVAILABLE: &str = "isolation: unavailable (MME-7375). The sandbox did not pass its self-test, so no command ran; see docs/rust/verifier-isolation.md.";

const SEPARATION: &str = "Evidence separation is by process and directory, not enforced by the OS.";
const SEPARATION_CONTAINED: &str = "Evidence separation is enforced by the sandbox only where the evidence is in an area that it does not let the commands read or write, such as the home directory or a temp directory.";

/// What stays open in the sandbox. The documentation has the details.
const SEATBELT_LIMITS: [&str; 6] = [
    "sandbox-exec is an interface that Apple marks as deprecated",
    "reads of system paths, of CARGO_HOME and RUSTUP_HOME, and of directories outside the denied areas stay allowed",
    "no limit on CPU time, memory, disk space or the number of processes",
    "a process can run until the sweep after its command",
    "a command can change a protected file and put it back before it ends (MME-9798)",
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
            Self::Contained(_) => (
                "macos-seatbelt",
                "enforced",
                "sandbox-membership-sweep",
                "passed",
            ),
            Self::Limited(_) => ("limited", "not_enforced", "process-group-only", "not_run"),
            Self::Unavailable(_) => ("macos-seatbelt", "not_enforced", "not_enforced", "failed"),
        };
        let mut limits = match self {
            Self::Limited(_) => LIMITED_LIMITS.to_vec(),
            _ => SEATBELT_LIMITS.to_vec(),
        };
        if let Self::Contained(Some(_)) = self {
            limits.push(OTHER_PROGRAM);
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
            Self::Contained(Some(program)) => value["sandbox_exec"] = json!(program),
            Self::Contained(None) => {}
        }
        value
    }

    /// The lines of `uncertainty` about it.
    pub(crate) fn uncertainty(&self) -> [&'static str; 2] {
        match self {
            Self::Waiting => [SEPARATION, ISOLATION_WAITING],
            Self::Contained(_) => [SEPARATION_CONTAINED, ISOLATION_CONTAINED],
            Self::Limited(_) => [SEPARATION, ISOLATION],
            Self::Unavailable(_) => [SEPARATION, ISOLATION_UNAVAILABLE],
        }
    }
}

#[cfg(test)]
mod tests;
