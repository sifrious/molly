//! A workspace authority in its own temporary state directory, for one test. Dropping a
//! `Workspace` shuts its authority down, kills any process group the authority still records
//! as live, and removes the directory, so no process outlives the test.
//!
//! Waits poll the authority with a bounded deadline; no test sleeps for a fixed time.

#![allow(dead_code)]

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

pub const BIN: &str = env!("CARGO_BIN_EXE_molly-core");
/// The longest any wait in these tests may take.
pub const WAIT: Duration = Duration::from_secs(15);
const STEP: Duration = Duration::from_millis(20);

pub struct Workspace {
    pub root: PathBuf,
    pub state: PathBuf,
    daemon: Option<Child>,
    authorities: Vec<String>,
}

impl Workspace {
    /// A state directory with no authority yet. Unix socket paths are limited to about 100
    /// bytes, so the names are short.
    pub fn new(label: &str) -> Self {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "mws-{label}-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let state = root.join("s");
        Self {
            root,
            state,
            daemon: None,
            authorities: Vec::new(),
        }
    }

    pub fn start(label: &str) -> Self {
        let mut workspace = Self::new(label);
        workspace.start_daemon();
        workspace
    }

    /// Start `workspace daemon` and wait for the line it prints once it listens.
    pub fn start_daemon(&mut self) {
        fs::create_dir_all(&self.root).expect("root");
        let errors = self.root.join("daemon.err");
        let mut child = Command::new(BIN)
            .args(["workspace", "daemon", "--state"])
            .arg(&self.state)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(File::create(&errors).expect("daemon.err"))
            .spawn()
            .expect("molly-core workspace daemon");
        let mut banner = String::new();
        BufReader::new(child.stdout.take().expect("stdout"))
            .read_line(&mut banner)
            .expect("banner");
        assert!(
            banner.contains("listening on"),
            "the authority did not start: {banner}{}",
            fs::read_to_string(&errors).unwrap_or_default()
        );
        let instance = banner
            .split_whitespace()
            .nth(3)
            .expect("instance id")
            .to_owned();
        self.authorities.push(instance);
        self.daemon = Some(child);
    }

    /// A directory under the test's root, created, as the authority will see it.
    pub fn dir(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        fs::create_dir_all(&dir).expect("dir");
        dir.canonicalize().expect("canonical dir")
    }

    fn command(&self, args: &[&str], json: bool) -> Command {
        let (subcommand, rest) = args.split_first().expect("a subcommand");
        let mut command = Command::new(BIN);
        command
            .args(["workspace", subcommand, "--state"])
            .arg(&self.state);
        if json {
            command.arg("--json");
        }
        command.args(rest).stdin(Stdio::null());
        command
    }

    /// Run `molly-core workspace <args>` with `--state`.
    pub fn cli(&self, args: &[&str]) -> Output {
        self.command(args, false).output().expect("molly-core")
    }

    /// Start `molly-core workspace <args> --json` and do not wait for it.
    pub fn spawn_json(&self, args: &[&str]) -> Child {
        self.command(args, true)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("molly-core")
    }

    /// Run with `--json`: the exit code and the parsed answer.
    pub fn json(&self, args: &[&str]) -> (i32, Value) {
        let output = self.command(args, true).output().expect("molly-core");
        parse(&output, args)
    }

    /// Run with `--json` and require success.
    pub fn ok(&self, args: &[&str]) -> Value {
        let (code, answer) = self.json(args);
        assert!(
            code == 0 && answer["ok"] == true,
            "{args:?} failed with {code}: {answer}"
        );
        answer
    }

    /// Run with `--json` and require the refusal `error`.
    pub fn refused(&self, args: &[&str], error: &str) -> Value {
        let (code, answer) = self.json(args);
        assert_eq!(code, 1, "{args:?} should be refused: {answer}");
        assert_eq!(answer["error"], error, "{args:?}: {answer}");
        answer
    }

    pub fn status(&self, name: &str) -> Value {
        self.ok(&["status", "--name", name])["session"].clone()
    }

    /// Wait until session `name` exists and is in `state`.
    pub fn wait_state(&self, name: &str, state: &str) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let (code, answer) = self.json(&["status", "--name", name]);
            let status = answer["session"].clone();
            if code == 0 && status["state"] == state {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "{name} never became {state}: {answer}"
            );
            std::thread::sleep(STEP);
        }
    }

    /// The retained output of a session, redacted, as `attach --snapshot` prints it.
    pub fn snapshot(&self, name: &str) -> String {
        self.ok(&["attach", "--name", name, "--snapshot"])["scrollback"]["text"]
            .as_str()
            .expect("text")
            .to_owned()
    }

    /// Wait until the output of session `name` holds `needle`, and give the output.
    pub fn wait_output(&self, name: &str, needle: &str) -> String {
        let deadline = Instant::now() + WAIT;
        loop {
            let text = self.snapshot(name);
            if text.contains(needle) {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "{name} never printed {needle:?}; its output:\n{text}"
            );
            std::thread::sleep(STEP);
        }
    }

    /// Every journal event, read from the file. Needs no authority.
    pub fn journal(&self) -> Vec<Value> {
        fs::read_to_string(self.state.join("journal.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("journal line"))
            .collect()
    }

    pub fn events(&self, event: &str) -> Vec<Value> {
        self.journal()
            .into_iter()
            .filter(|entry| entry["event"] == event)
            .collect()
    }

    /// Wait until the journal has an event that `matches`.
    pub fn wait_event(&self, matches: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(event) = self.journal().into_iter().find(|event| matches(event)) {
                return event;
            }
            assert!(Instant::now() < deadline, "the event never came");
            std::thread::sleep(STEP);
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = Command::new(BIN)
                .args(["workspace", "shutdown", "--state"])
                .arg(&self.state)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let deadline = Instant::now() + WAIT;
            while matches!(daemon.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(STEP);
            }
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
        // Only groups an authority of this test started: a seeded record may name any pid.
        let sessions = fs::read(self.state.join("sessions.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if let Some(sessions) = sessions.as_ref().and_then(|doc| doc["sessions"].as_array()) {
            for session in sessions {
                let ours = self
                    .authorities
                    .iter()
                    .any(|id| session["authority_instance_id"] == id.as_str());
                let live = matches!(
                    session["state"].as_str(),
                    Some("starting" | "running" | "ready" | "stopping")
                );
                if let (true, true, Some(pgid)) = (ours, live, session["pgid"].as_u64()) {
                    if pgid > 1 {
                        shell(&format!("kill -KILL -- -{pgid} 2>/dev/null"));
                    }
                }
            }
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn parse(output: &Output, args: &[&str]) -> (i32, Value) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let answer = serde_json::from_str(stdout.trim()).unwrap_or_else(|_| {
        panic!(
            "{args:?} printed no JSON. stdout: {stdout} stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.code().unwrap_or(-1), answer)
}

fn shell(script: &str) -> bool {
    Command::new("/bin/sh")
        .args(["-c", script])
        .status()
        .is_ok_and(|status| status.success())
}

/// Whether a process with this id exists. `kill -0` sends nothing.
pub fn pid_alive(pid: u64) -> bool {
    shell(&format!("kill -0 {pid} 2>/dev/null"))
}

/// Whether process group `pgid` has a process in it.
pub fn group_alive(pgid: u64) -> bool {
    shell(&format!("kill -0 -- -{pgid} 2>/dev/null"))
}

/// Wait until no process has this id.
pub fn wait_dead(pid: u64) {
    let deadline = Instant::now() + WAIT;
    while pid_alive(pid) {
        assert!(Instant::now() < deadline, "process {pid} is still alive");
        std::thread::sleep(STEP);
    }
}

/// Wait until `path` holds a process id, and give it.
pub fn read_pid(path: &Path) -> u64 {
    let deadline = Instant::now() + WAIT;
    loop {
        let text = fs::read_to_string(path).unwrap_or_default();
        if let Ok(pid) = text.trim().parse() {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "{} never held a pid",
            path.display()
        );
        std::thread::sleep(STEP);
    }
}

pub fn as_pid(value: &Value) -> u64 {
    value.as_u64().expect("a pid")
}

pub fn path(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}
