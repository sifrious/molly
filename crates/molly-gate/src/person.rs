//! Who may write a decision: a person at a terminal. An honest-agent control, not a boundary.
//!
//! [`Person`] is the only key to the writers in [`crate::log`]. Its fields are private and its
//! one constructor outside tests, [`Person::confirm`], is `pub(crate)`: code in another crate
//! (the run loop, a provider, molly-mcp) cannot make one, and the compile-fail examples in the
//! crate documentation prove it. `confirm` refuses, in this order:
//!
//! 1. any environment variable an agent session sets (`CLAUDECODE`, `AI_AGENT`, ...), or
//!    `MOLLY_GATE_REFUSE`. The environment can only take authority away, never grant it;
//! 2. a process ancestry that includes an agent or Molly itself (`claude`, `codex`,
//!    `molly-core`, `molly-mcp`, ...), or that `ps` and `lsof` cannot read to the end. Each
//!    ancestor's executable is its real path: `lsof` for a process of this user, so `exec -a`
//!    cannot rename it, and the kernel's path (`proc_pidpath`) for a root process, which `lsof`
//!    cannot read. Both have to agree with the kernel's accounting name (`ucomm`);
//! 3. unless `~/.molly/gate/settings.json` says `"person_check": "relaxed"`: an ancestry that
//!    does not reach `launchd` through an allow-listed terminal app ([`TERMINAL_APPS`]), a root
//!    `/usr/bin/login`, and only system shells ([`SHELLS`]) below it;
//! 4. a process with no controlling terminal: the question is asked on `/dev/tty`, never on
//!    stdin, so a pipe cannot answer it;
//! 5. a wrong answer: the person types a code printed on the terminal, derived from fresh
//!    random bytes, so a canned `yes` does not pass;
//! 6. an ancestry that changed while the question waited.
//!
//! None of this stops an agent that runs as the same user and means to forge: it can start
//! `/usr/bin/login -f` itself, drive a pseudo-terminal from `/bin/zsh` (`zsh/zpty`), or put a
//! line in `~/.zshrc` that answers in the person's own window. These checks keep an honest
//! agent from recording a decision by mistake. `docs/rust/wave1/decisions/r5.md` lists what a
//! same-user agent can still do and the boundaries Mary can choose from.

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

/// Terminal apps whose `login` children count as a person's terminal. Exact executable paths:
/// a copy elsewhere, or a binary with the same name, does not count.
pub const TERMINAL_APPS: &[&str] = &[
    "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal",
    "/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal",
    "/Applications/Ghostty.app/Contents/MacOS/ghostty",
    "/Applications/iTerm.app/Contents/MacOS/iTerm2",
    "/Applications/WezTerm.app/Contents/MacOS/wezterm-gui",
    "/Applications/kitty.app/Contents/MacOS/kitty",
];

/// The only programs that may sit between `login` and `molly-gate`: the system shells, at
/// their SIP-protected paths. A user-writable copy (`/opt/homebrew/bin/bash`) does not count,
/// because an agent running as the user could replace it with a program that answers.
pub const SHELLS: &[&str] = &[
    "/bin/zsh",
    "/bin/bash",
    "/bin/sh",
    "/bin/dash",
    "/bin/ksh",
    "/bin/tcsh",
    "/bin/csh",
];

/// One ancestor process as `ps` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ancestor {
    pub pid: u32,
    pub ppid: u32,
    /// Effective user id.
    pub uid: u32,
    /// The executable path, with a leading `-` for a login shell.
    pub command: String,
}

impl Ancestor {
    fn text(&self) -> String {
        format!("{} uid={} {}", self.pid, self.uid, self.command)
    }
}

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

    /// Ask the person at the terminal to confirm `summary`. See the module header. `relaxed`
    /// skips the terminal-app rule (step 3) and is recorded as `tty_code_relaxed`.
    pub(crate) fn confirm(
        name: Option<&str>,
        summary: &str,
        relaxed: bool,
    ) -> Result<Person, NotAPerson> {
        refuse_agent_environment(std::env::vars_os().map(|(key, _)| key))?;
        let chain = ancestry()?;
        refuse_agent_ancestry(&chain)?;
        if !relaxed {
            require_terminal_app(&chain)?;
        }
        let ancestry: Vec<String> = chain.iter().map(Ancestor::text).collect();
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
        // The chain is read again after the answer: a process that took over the session while
        // the question waited (a parent replaced by exec) is refused.
        if self::ancestry()? != chain {
            return Err(NotAPerson {
                code: "ANCESTRY_CHANGED",
                message: "This process's ancestry changed while Molly waited for the answer, so nothing was recorded.".to_owned(),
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
            confirmation: if relaxed {
                "tty_code_relaxed"
            } else {
                "tty_code"
            },
            witness: true,
        })
    }

    /// An authorized auto-lock actor created only from a validated `auto_lock` entry in
    /// `~/.molly/gate/settings.json`. Only `molly-gate lock-test --auto` calls this; no other
    /// decision kind may use `auto_lock` confirmation.
    pub(crate) fn from_auto_lock(config: &crate::log::AutoLockConfig) -> Person {
        Person {
            name: config.approved_by.clone(),
            user: login_name(),
            tty: "auto-lock".to_owned(),
            ancestry: vec![format!(
                "auto-lock approved by {} at {}",
                config.approved_by, config.approved_at
            )],
            confirmation: "auto_lock",
            // Unit tests write only to scratch logs, as the unit-test person does.
            witness: !cfg!(test),
        }
    }

    /// A person for the crate's own unit tests and for `testing::TestGate`. Not compiled into a
    /// library built without tests or the `testing` feature.
    #[cfg(any(test, feature = "testing"))]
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
pub fn refuse_agent_ancestry(ancestry: &[Ancestor]) -> Result<(), NotAPerson> {
    let agent = ancestry.iter().find(|ancestor| {
        let base = ancestor
            .command
            .rsplit('/')
            .next()
            .unwrap_or(&ancestor.command);
        let base = base.trim_start_matches('-');
        AGENT_PROCESSES.contains(&base)
    });
    match agent {
        Some(agent) => Err(NotAPerson {
            code: "AGENT_ANCESTRY",
            message: format!(
                "This command runs under {}. A decision is recorded only from your own terminal, outside any agent.",
                agent.command
            ),
        }),
        None => Ok(()),
    }
}

/// Require the chain to end at `launchd` (pid 1) through an allow-listed terminal app whose
/// child is `/usr/bin/login` running as root, the way a terminal window starts a shell.
pub fn require_terminal_app(ancestry: &[Ancestor]) -> Result<(), NotAPerson> {
    let refuse = |why: &str| NotAPerson {
        code: "NOT_FROM_TERMINAL_APP",
        message: format!(
            "{why} A decision is recorded only from a shell that a terminal app ({}) started. tmux, ssh and detached processes do not count.",
            "Terminal, Ghostty, iTerm2, WezTerm or kitty"
        ),
    };
    let Some(top) = ancestry.last() else {
        return Err(refuse("Molly could not read this process's ancestry."));
    };
    if top.ppid != 1 || !TERMINAL_APPS.contains(&top.command.as_str()) {
        return Err(refuse(&format!(
            "The oldest ancestor below launchd is {}, not a terminal app.",
            top.command
        )));
    }
    let login = ancestry.len().checked_sub(2).map(|index| &ancestry[index]);
    if !login.is_some_and(|login| login.command == "/usr/bin/login" && login.uid == 0) {
        return Err(refuse(
            "The terminal app did not start this shell through /usr/bin/login.",
        ));
    }
    // Between login and this process: shells only. A program there (python3 with a
    // pseudo-terminal, expect, a wrapper script's interpreter) could read the code and answer.
    let between = &ancestry[..ancestry.len() - 2];
    if between.is_empty() {
        return Err(refuse("No shell runs between login and molly-gate."));
    }
    match between
        .iter()
        .find(|ancestor| !SHELLS.contains(&ancestor.command.trim_start_matches('-')))
    {
        Some(other) => Err(refuse(&format!(
            "{} runs between the terminal and molly-gate. Run molly-gate directly from the shell.",
            other.command
        ))),
        None => Ok(()),
    }
}

/// Every ancestor of this process, nearest first, up to the one whose parent is `launchd`.
/// Any `ps` or `lsof` failure refuses: an unreadable chain is not a person's.
pub fn ancestry() -> Result<Vec<Ancestor>, NotAPerson> {
    walk(std::process::id(), &process_line)
}

fn run_tool(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{program} exited with {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The executable of a process of this user, as the kernel has it open: the first text
/// mapping `lsof` lists. `exec -a` changes `argv[0]`, which `ps -o comm` prints, but not this.
pub fn executable_from_lsof(output: &str) -> Option<String> {
    let mut lines = output.lines();
    while let Some(line) = lines.next() {
        if line == "ftxt" {
            return lines
                .next()
                .and_then(|name| name.strip_prefix('n'))
                .map(str::to_owned);
        }
    }
    None
}

/// The kernel's accounting name (`ucomm`) is the executable's file name, cut to 16 bytes.
pub fn names_match(path: &str, ucomm: &str) -> bool {
    let base = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_start_matches('-');
    !ucomm.is_empty() && base.as_bytes().starts_with(ucomm.as_bytes())
}

/// The file a root process runs. `lsof` cannot read one for another user, so macOS is asked.
#[cfg(target_os = "macos")]
fn root_executable(pid: u32) -> Result<String, String> {
    molly_verify::executable_path(pid)
        .map_err(|error| format!("macOS named no executable for {pid}: {error}"))
}

/// Elsewhere it is the `ps` path. No terminal app is allow-listed there.
#[cfg(not(target_os = "macos"))]
fn root_executable(pid: u32) -> Result<String, String> {
    run_tool("/bin/ps", &["-o", "comm=", "-p", &pid.to_string()]).map(|path| path.trim().to_owned())
}

/// `ppid uid path` for one process. The path is the real executable: from `lsof` for a
/// process of this user, and from the kernel for a root process (which only a setuid program such
/// as `login` can be). On macOS it is never `argv[0]`: Terminal starts `/usr/bin/login` as plain `login`.
fn process_line(pid: u32) -> Result<String, String> {
    let pid_text = pid.to_string();
    let line = run_tool("/bin/ps", &["-o", "ppid=,uid=,ucomm=", "-p", &pid_text])?;
    let mut words = line.split_whitespace();
    let ppid = words.next().ok_or("ps printed no parent")?.to_owned();
    let uid = words.next().ok_or("ps printed no user")?.to_owned();
    let ucomm = words.collect::<Vec<_>>().join(" ");
    let path = if uid == "0" {
        root_executable(pid)?
    } else {
        let listing = run_tool(
            "/usr/sbin/lsof",
            &["-a", "-w", "-p", &pid_text, "-d", "txt", "-Fn"],
        )?;
        executable_from_lsof(&listing)
            .ok_or_else(|| format!("lsof named no executable for {pid}"))?
    };
    if !names_match(&path, &ucomm) {
        return Err(format!(
            "process {pid} runs {ucomm:?} but presents itself as {path}"
        ));
    }
    Ok(format!("{ppid} {uid} {path}"))
}

/// Walk from `start` to `launchd` with `lookup`, which returns `ppid uid path` for a pid.
pub fn walk(
    start: u32,
    lookup: &dyn Fn(u32) -> Result<String, String>,
) -> Result<Vec<Ancestor>, NotAPerson> {
    let failed = |why: String| NotAPerson {
        code: "ANCESTRY_UNKNOWN",
        message: format!(
            "Molly could not read this process's ancestry ({why}), so it records nothing."
        ),
    };
    let mut chain = Vec::new();
    let mut pid = start;
    for _ in 0..64 {
        let line = lookup(pid).map_err(failed)?;
        let mut words = line.split_whitespace();
        let ppid = words.next().and_then(|word| word.parse::<u32>().ok());
        let uid = words.next().and_then(|word| word.parse::<u32>().ok());
        let command = words.collect::<Vec<_>>().join(" ");
        let (Some(ppid), Some(uid)) = (ppid, uid) else {
            return Err(failed(format!("ps printed {line:?} for {pid}")));
        };
        if command.is_empty() {
            return Err(failed(format!("ps printed no command for {pid}")));
        }
        if pid != start {
            chain.push(Ancestor {
                pid,
                ppid,
                uid,
                command,
            });
        }
        if ppid <= 1 {
            return Ok(chain);
        }
        pid = ppid;
    }
    Err(failed("more than 64 ancestors".to_owned()))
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

    fn chain(rows: &[(u32, u32, u32, &str)]) -> Vec<Ancestor> {
        rows.iter()
            .map(|(pid, ppid, uid, command)| Ancestor {
                pid: *pid,
                ppid: *ppid,
                uid: *uid,
                command: (*command).to_owned(),
            })
            .collect()
    }

    const GHOSTTY: &str = "/Applications/Ghostty.app/Contents/MacOS/ghostty";

    #[test]
    fn agent_ancestors_refuse() {
        let agent = chain(&[
            (24465, 24413, 501, "claude"),
            (24413, 24412, 501, "-/bin/zsh"),
            (24412, 2534, 0, "/usr/bin/login"),
            (2534, 1, 501, GHOSTTY),
        ]);
        assert_eq!(
            refuse_agent_ancestry(&agent).unwrap_err().code,
            "AGENT_ANCESTRY"
        );
        let person = chain(&[
            (24413, 24412, 501, "-/bin/zsh"),
            (24412, 2534, 0, "/usr/bin/login"),
            (2534, 1, 501, GHOSTTY),
        ]);
        assert!(refuse_agent_ancestry(&person).is_ok());
        assert!(require_terminal_app(&person).is_ok());
    }

    #[test]
    fn a_detached_process_with_its_own_pty_is_not_a_person() {
        // setsid and a double fork leave python3 under launchd; pty.fork gives a /dev/tty.
        let detached = chain(&[(700, 1, 501, "/usr/bin/python3")]);
        assert_eq!(
            require_terminal_app(&detached).unwrap_err().code,
            "NOT_FROM_TERMINAL_APP"
        );
        // Even through the real login, started by python3 instead of a terminal app.
        let via_login = chain(&[
            (701, 700, 501, "-/bin/zsh"),
            (700, 699, 0, "/usr/bin/login"),
            (699, 1, 501, "/usr/bin/python3"),
        ]);
        assert!(require_terminal_app(&via_login).is_err());
        // A binary named like a terminal app, outside its app bundle.
        let renamed = chain(&[
            (701, 700, 501, "-/bin/zsh"),
            (700, 699, 0, "/usr/bin/login"),
            (699, 1, 501, "/tmp/Ghostty.app/Contents/MacOS/ghostty"),
        ]);
        assert!(require_terminal_app(&renamed).is_err());
        // A login that does not run as root is a copy.
        let copy = chain(&[(700, 699, 501, "/usr/bin/login"), (699, 1, 501, GHOSTTY)]);
        assert!(require_terminal_app(&copy).is_err());
        // A driver inside a real terminal window: python3 between the shell and molly-gate.
        let driver = chain(&[
            (702, 701, 501, "/usr/bin/python3"),
            (701, 700, 501, "-/bin/zsh"),
            (700, 699, 0, "/usr/bin/login"),
            (699, 1, 501, GHOSTTY),
        ]);
        assert!(require_terminal_app(&driver).is_err());
        // A user-writable shell is not a system shell.
        let brew = chain(&[
            (701, 700, 501, "-/opt/homebrew/bin/bash"),
            (700, 699, 0, "/usr/bin/login"),
            (699, 1, 501, GHOSTTY),
        ]);
        assert!(require_terminal_app(&brew).is_err());
        // A terminal app that is not directly under launchd.
        let nested = chain(&[(700, 699, 0, "/usr/bin/login"), (699, 5, 501, GHOSTTY)]);
        assert!(require_terminal_app(&nested).is_err());
        assert!(require_terminal_app(&[]).is_err());
    }

    #[test]
    fn the_real_executable_beats_argv0() {
        let listing = "p501\nftxt\nn/usr/bin/python3\nftxt\nn/usr/lib/dyld\n";
        assert_eq!(
            executable_from_lsof(listing).as_deref(),
            Some("/usr/bin/python3")
        );
        assert_eq!(executable_from_lsof("p501\n"), None);
        // exec -a /bin/zsh python3: ps prints /bin/zsh, the kernel says python3.
        assert!(!names_match("/bin/zsh", "python3"));
        assert!(names_match("-/bin/zsh", "zsh"));
        assert!(names_match("/usr/bin/login", "login"));
        assert!(names_match(
            "/Applications/WezTerm.app/Contents/MacOS/wezterm-gui",
            "wezterm-gui"
        ));
        assert!(!names_match("/usr/bin/login", ""));
    }

    #[test]
    fn this_process_reads_its_own_real_executable() {
        let line = process_line(std::process::id()).unwrap();
        let path = line.splitn(3, ' ').nth(2).unwrap();
        assert!(path.contains("molly_gate"), "{line}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_root_process_is_named_by_its_file_and_not_by_argv0() {
        // launchd is root's on every Mac.
        assert_eq!(process_line(1).unwrap(), "0 0 /sbin/launchd");
        // Terminal starts login as `login`, Ghostty as `/usr/bin/login`. `exec -a` does the same
        // to a process of this user, and the kernel's answer has to stay the file.
        let mut renamed = Command::new("/bin/bash")
            .args(["-c", "exec -a login /bin/sleep 30"])
            .spawn()
            .unwrap();
        let named = (0..100).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            molly_verify::executable_path(renamed.id())
                .ok()
                .filter(|path| path != "/bin/bash")
        });
        renamed.kill().unwrap();
        renamed.wait().unwrap();
        assert_eq!(named.as_deref(), Some("/bin/sleep"));
    }

    #[test]
    fn a_ps_failure_refuses() {
        let failing = |_: u32| Err("ps not found".to_owned());
        assert_eq!(walk(10, &failing).unwrap_err().code, "ANCESTRY_UNKNOWN");
        let garbage = |_: u32| Ok("what".to_owned());
        assert_eq!(walk(10, &garbage).unwrap_err().code, "ANCESTRY_UNKNOWN");
        let table = |pid: u32| match pid {
            10 => Ok("9 501 /bin/molly-gate".to_owned()),
            9 => Ok("8 501 -/bin/zsh".to_owned()),
            8 => Ok("7 0 /usr/bin/login".to_owned()),
            7 => Ok(format!("1 501 {GHOSTTY}")),
            _ => Err("gone".to_owned()),
        };
        let walked = walk(10, &table).unwrap();
        assert_eq!(walked.len(), 3);
        assert!(require_terminal_app(&walked).is_ok());
        let broken = |pid: u32| {
            if pid == 8 {
                Err("gone".to_owned())
            } else {
                table(pid)
            }
        };
        assert!(walk(10, &broken).is_err());
    }

    #[test]
    fn this_test_process_is_not_a_person_when_run_by_an_agent() {
        // Under an agent (no terminal, agent markers or an agent ancestor) confirm refuses
        // before it asks anything. In a person's terminal the question would wait for an
        // answer, so the test only runs where no terminal exists.
        if std::fs::File::open("/dev/tty").is_ok() {
            return;
        }
        let refused = Person::confirm(Some("Mary"), "test", false).unwrap_err();
        assert!(
            [
                "AGENT_ENVIRONMENT",
                "AGENT_ANCESTRY",
                "ANCESTRY_UNKNOWN",
                "NOT_FROM_TERMINAL_APP",
                "NO_TERMINAL"
            ]
            .contains(&refused.code),
            "{refused}"
        );
    }
}
