//! Who may write a decision: a person at a terminal, and nothing else.
//!
//! [`Person`] is the only key to the writers in [`crate::log`]. Its fields are private and its
//! one constructor outside tests, [`Person::confirm`], is `pub(crate)`: code in another crate
//! (the run loop, a provider, molly-mcp) cannot make one, and the compile-fail examples in the
//! crate documentation prove it. `confirm` refuses, in this order:
//!
//! 1. any environment variable an agent session sets (`CLAUDECODE`, `AI_AGENT`, ...), or
//!    `MOLLY_GATE_REFUSE`. The environment can only take authority away, never grant it;
//! 2. a process ancestry that includes an agent or Molly itself (`claude`, `codex`,
//!    `molly-core`, `molly-mcp`, ...);
//! 3. a process with no controlling terminal: the question is asked on `/dev/tty`, never on
//!    stdin, so a pipe cannot answer it;
//! 4. a wrong answer: the person types a code printed on the terminal, derived from fresh
//!    random bytes, so a canned `yes` does not pass.
//!
//! What this cannot stop on a single-user machine is written in
//! `docs/rust/wave1/decisions/r5.md`: an agent that drives a pseudo-terminal from outside its
//! own process tree, or that writes the log file itself.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::Command;

use crate::digest::sha256_hex;

/// Environment variables that mark an agent session, or that ask the gate to refuse.
/// Checked by name: any value, even empty, refuses.
pub const AGENT_ENVIRONMENT: &[&str] = &[
    "MOLLY_GATE_REFUSE",
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_PID",
    "AI_AGENT",
    "CODEX_SANDBOX",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "CODEX_THREAD_ID",
    "GEMINI_CLI",
    "CURSOR_AGENT",
    "AIDER_MODEL",
    "OPENCODE",
    "GOOSE_PROVIDER",
    "MOLLY_RUN_ID",
    "MERRY_WORKER",
];

/// Executables whose descendants never count as a person.
pub const AGENT_PROCESSES: &[&str] = &[
    "claude",
    "codex",
    "gemini",
    "aider",
    "cursor-agent",
    "opencode",
    "goose",
    "ollama",
    "molly-core",
    "molly-mcp",
    "molly-run",
];

/// Why a write was refused. Never a gate refusal of a run: this is about who is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotAPerson {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for NotAPerson {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

/// A person who answered the gate's question at a terminal. See the module header.
#[derive(Debug, Clone)]
pub struct Person {
    name: String,
    user: String,
    tty: String,
    ancestry: Vec<String>,
    confirmation: &'static str,
    witness: bool,
}

impl Person {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether appended records go to the system log as a witness (`logger`).
    pub(crate) fn witness(&self) -> bool {
        self.witness
    }

    /// The `by` object every record carries.
    pub(crate) fn evidence(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "user": self.user,
            "tty": self.tty,
            "ancestry": self.ancestry,
            "confirmation": self.confirmation,
        })
    }

    /// Ask the person at the terminal to confirm `summary`. See the module header.
    pub(crate) fn confirm(name: Option<&str>, summary: &str) -> Result<Person, NotAPerson> {
        refuse_agent_environment(std::env::vars_os().map(|(key, _)| key))?;
        let ancestry = ancestry();
        refuse_agent_ancestry(&ancestry)?;
        let mut tty = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .map_err(|error| NotAPerson {
                code: "NO_TERMINAL",
                message: format!(
                    "Molly asks for a decision only at a terminal, and this process has none ({error}). Run the command yourself in Terminal."
                ),
            })?;
        let code = challenge_code()?;
        write!(
            tty,
            "{summary}\n\nType {code} to record this decision, or anything else to stop: "
        )
        .and_then(|()| tty.flush())
        .map_err(|error| NotAPerson {
            code: "NO_TERMINAL",
            message: format!("Molly could not write to the terminal ({error})."),
        })?;
        let mut answer = String::new();
        BufReader::new(&mut tty)
            .read_line(&mut answer)
            .map_err(|error| NotAPerson {
                code: "NO_TERMINAL",
                message: format!("Molly could not read the terminal ({error})."),
            })?;
        if answer.trim() != code {
            return Err(NotAPerson {
                code: "NOT_CONFIRMED",
                message: "The code did not match, so nothing was recorded.".to_owned(),
            });
        }
        let user = login_name();
        Ok(Person {
            name: name
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map_or_else(|| user.clone(), str::to_owned),
            user,
            tty: tty_name(),
            ancestry,
            confirmation: "tty_code",
            witness: true,
        })
    }

    /// A person for the crate's own unit tests. Not compiled into the library.
    #[cfg(test)]
    pub(crate) fn for_tests(name: &str) -> Person {
        Person {
            name: name.to_owned(),
            user: "test".to_owned(),
            tty: "/dev/test".to_owned(),
            ancestry: vec!["cargo".to_owned()],
            confirmation: "unit_test",
            witness: false,
        }
    }
}

/// Refuse when any agent marker is set. Takes the names so tests can pass their own.
pub fn refuse_agent_environment(
    names: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(), NotAPerson> {
    let set: Vec<String> = names
        .filter_map(|name| name.into_string().ok())
        .filter(|name| AGENT_ENVIRONMENT.contains(&name.as_str()))
        .collect();
    if set.is_empty() {
        return Ok(());
    }
    Err(NotAPerson {
        code: "AGENT_ENVIRONMENT",
        message: format!(
            "{} is set, which an agent session sets. A decision is recorded only from your own terminal, outside any agent.",
            set.join(", ")
        ),
    })
}

/// Refuse when an ancestor process is an agent or Molly.
pub fn refuse_agent_ancestry(ancestry: &[String]) -> Result<(), NotAPerson> {
    let agent = ancestry.iter().find(|command| {
        let base = command.rsplit('/').next().unwrap_or(command);
        let base = base.trim_start_matches('-');
        AGENT_PROCESSES.contains(&base)
    });
    match agent {
        Some(agent) => Err(NotAPerson {
            code: "AGENT_ANCESTRY",
            message: format!(
                "This command runs under {agent}. A decision is recorded only from your own terminal, outside any agent."
            ),
        }),
        None => Ok(()),
    }
}

/// The command of every ancestor of this process, nearest first, from `ps`.
pub fn ancestry() -> Vec<String> {
    let mut commands = Vec::new();
    let mut pid = std::process::id();
    for _ in 0..64 {
        let Ok(output) = Command::new("/bin/ps")
            .args(["-o", "ppid=,comm=", "-p", &pid.to_string()])
            .output()
        else {
            commands.push("<ps failed>".to_owned());
            break;
        };
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let Some((parent, command)) = text.split_once(char::is_whitespace) else {
            break;
        };
        if pid != std::process::id() {
            commands.push(command.trim().to_owned());
        }
        match parent.trim().parse::<u32>() {
            Ok(parent) if parent > 1 => pid = parent,
            _ => break,
        }
    }
    commands
}

fn login_name() -> String {
    Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn tty_name() -> String {
    Command::new("/usr/bin/tty")
        .stdin(
            std::fs::File::open("/dev/tty")
                .map_or_else(|_| std::process::Stdio::null(), Into::into),
        )
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// Six characters from fresh random bytes, which nothing before this moment could know.
fn challenge_code() -> Result<String, NotAPerson> {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| NotAPerson {
            code: "NO_RANDOM",
            message: format!("Molly could not read /dev/urandom ({error})."),
        })?;
    Ok(sha256_hex(&bytes)[..6].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_agent_marker_refuses() {
        let names = ["PATH", "HOME", "CLAUDECODE"].map(std::ffi::OsString::from);
        let refused = refuse_agent_environment(names.into_iter()).unwrap_err();
        assert_eq!(refused.code, "AGENT_ENVIRONMENT");
        assert!(refuse_agent_environment(["PATH"].map(Into::into).into_iter()).is_ok());
    }

    #[test]
    fn agent_ancestors_refuse() {
        let chain = ["/bin/zsh", "claude", "-/bin/zsh", "/usr/bin/login"].map(String::from);
        assert_eq!(
            refuse_agent_ancestry(&chain).unwrap_err().code,
            "AGENT_ANCESTRY"
        );
        let chain = ["/opt/homebrew/bin/molly-core"].map(String::from);
        assert!(refuse_agent_ancestry(&chain).is_err());
        let chain = ["-/bin/zsh", "/usr/bin/login", "ghostty"].map(String::from);
        assert!(refuse_agent_ancestry(&chain).is_ok());
    }

    #[test]
    fn this_test_process_is_not_a_person_when_run_by_an_agent() {
        // Under an agent (no terminal, agent markers or an agent ancestor) confirm refuses
        // before it asks anything. In a person's terminal the question would wait for an
        // answer, so the test only runs where no terminal exists.
        if std::fs::File::open("/dev/tty").is_ok() {
            return;
        }
        let refused = Person::confirm(Some("Mary"), "test").unwrap_err();
        assert!(
            ["AGENT_ENVIRONMENT", "AGENT_ANCESTRY", "NO_TERMINAL"].contains(&refused.code),
            "{refused}"
        );
    }
}
