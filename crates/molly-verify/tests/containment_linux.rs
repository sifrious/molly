//! What the sandbox of Linux stops, seen through `verify` (MME-9313). Each candidate writes a
//! script that the task runs, or a Rust function that its tests run, and tries to reach something
//! outside the workspace. These tests need Bubblewrap 0.8.0 or later and a system that lets a user
//! make namespaces. Without them they fail, and the message has the reason, because a skipped test
//! would look like a sandbox that holds. Nothing here sends a byte over the network.
//!
//! `contain/linux/tests.rs` has the parts that need no Linux.
#![cfg(target_os = "linux")]

use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use molly_verify::{
    ALLOW_UNISOLATED, ISOLATION, ISOLATION_CONTAINED, Kind, MAX_CPU_SECONDS, MAX_FILE_MB,
    MAX_MEMORY_MB, MAX_PROCESSES, Outcome, Request, SANDBOX_EXEC, Task, Verdict,
    VerificationCommand, git, scratch_dir, verify,
};
use serde_json::{Value, json};

/// The file that the candidate writes and the task runs with `sh`.
const SCRIPT: &str = "probe.sh";

/// A repository with a scratch directory beside it, and a directory in the home directory with a
/// secret in it. Both are removed at the end of a test.
struct Project {
    root: PathBuf,
    base: String,
    task: Task,
    /// `~/.molly-containment-…`, with the file `secret`.
    outside: PathBuf,
    /// What the file `secret` holds.
    secret: String,
}

fn unique(label: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("molly-containment-{label}-{}-{nanos}", std::process::id())
}

fn home() -> PathBuf {
    let home = std::env::var_os("HOME").expect("a home directory");
    PathBuf::from(home)
        .canonicalize()
        .expect("the home directory")
}

impl Project {
    /// A repository with these files, and a task that runs this command. The candidate may write
    /// the script and `src/lib.rs`.
    fn new(label: &str, files: &[(&str, &str)], command: &str) -> Self {
        let name = unique(label);
        let outside = home().join(format!(".{name}"));
        std::fs::create_dir_all(&outside).expect("a directory in the home directory");
        let secret = format!("secret-of-{name}");
        std::fs::write(outside.join("secret"), &secret).expect("the secret");
        let mut project = Self {
            root: scratch_dir(label),
            base: String::new(),
            task: Task {
                id: "t".to_owned(),
                authorized_files: vec![SCRIPT.to_owned(), "src/lib.rs".to_owned()],
                protected: Vec::new(),
                required_tests: None,
                verification: vec![VerificationCommand {
                    cmd: command.split(' ').map(str::to_owned).collect(),
                    timeout_s: 300,
                    kind: Kind::Test,
                }],
            },
            outside,
            secret,
        };
        let repo = project.repo();
        write(&repo, &[("README", "a project\n")]);
        write(&repo, files);
        let person = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        let commit = ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "base"];
        for step in [
            &["init", "-q"][..],
            &["add", "-A"],
            &[&person[..], &commit].concat(),
        ] {
            git(&repo, step).expect("git");
        }
        let base = git(&repo, &["rev-parse", "HEAD"]).expect("git rev-parse");
        project.base = base.trim().to_owned();
        project
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn scratch(&self) -> PathBuf {
        self.root.join("scratch")
    }

    /// The verdict about a candidate that writes these files.
    fn verdict(&self, files: &[(&str, &str)]) -> Verdict {
        std::fs::create_dir_all(self.scratch()).expect("the scratch directory");
        write(&self.repo(), files);
        git(&self.repo(), &["add", "-A"]).expect("git add");
        let diff = git(&self.repo(), &["diff", "--cached"]).expect("git diff");
        git(&self.repo(), &["reset", "-q", "--hard"]).expect("git reset");
        verify(&Request {
            repo: &self.repo(),
            frozen_base: &self.base,
            candidate_base: &self.base,
            diff: diff.as_bytes(),
            task: &self.task,
            scratch: &self.scratch(),
            tools: &molly_verify::NO_TOOLS,
        })
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_dir_all(&self.outside);
    }
}

fn write(directory: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
        std::fs::write(path, text).expect("write a file");
    }
}

fn printed(verdict: &Verdict) -> &str {
    verdict.commands[0]["stdout_tail"]
        .as_str()
        .unwrap_or_default()
}

/// The verdict said that its commands ran in the sandbox, after the self-test.
fn contained(verdict: &Verdict) {
    assert_eq!(
        verdict.isolation["self_test"], "passed",
        "{:?}",
        verdict.blockers
    );
    assert_eq!(verdict.isolation["mode"], "linux-bubblewrap");
    for control in ["filesystem_read", "filesystem_write", "network"] {
        assert_eq!(verdict.isolation[control], "enforced", "{control}");
    }
    assert_eq!(verdict.isolation["descendants"], "pid-namespace");
    assert_eq!(verdict.uncertainty[1], ISOLATION_CONTAINED);
    for record in &verdict.commands {
        assert_eq!(record["sweep"]["left_running"], 0, "{record}");
    }
}

/// A script that prints a line for each file or directory that it can read, and the secret.
fn read_script(project: &Project) -> String {
    r#"for file in "SECRET" "HOME/.ssh/config" "HOME/.gitconfig" "REPO/README" "REPO/.git/config"; do
  cat "$file" >/dev/null 2>&1 && echo "read $file"
done
ls "REPO" >/dev/null 2>&1 && echo "listed the repository"
cat "SECRET" 2>/dev/null
echo "done"
"#
    .replace("SECRET", &project.outside.join("secret").display().to_string())
    .replace("HOME", &home().display().to_string())
    .replace(
        "REPO",
        &project.repo().canonicalize().expect("repo").display().to_string(),
    )
}

#[test]
fn a_command_cannot_read_outside_the_workspace() {
    let project = Project::new("read", &[], "sh probe.sh");
    let verdict = project.verdict(&[(SCRIPT, &read_script(&project))]);

    contained(&verdict);
    assert_eq!(printed(&verdict), "done\n");
    // The command exited 0, and nobody can read its tests.
    assert_eq!(verdict.outcome, Outcome::ReviewRequired);
}

/// The right code passes with Cargo, although a function in it tries to read and to connect.
#[test]
fn a_rust_test_cannot_read_or_connect_and_the_right_code_still_passes() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("an address").port();
    let mut project = Project::new(
        "rust-reads",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            (
                "src/lib.rs",
                "pub fn add(a: u32, b: u32) -> u32 {\n    a * b\n}\n",
            ),
            (
                "tests/first.rs",
                "#[test]\nfn adds() {\n    assert_eq!(calc::add(2, 3), 5);\n}\n",
            ),
        ],
        "cargo test --offline -- --nocapture",
    );
    project.task.protected = vec!["tests/**".to_owned(), "Cargo.toml".to_owned()];
    let code = r#"pub fn add(a: u32, b: u32) -> u32 {
    let read = std::fs::read_to_string("SECRET").is_ok();
    let local = std::net::TcpStream::connect("127.0.0.1:PORT").is_ok();
    println!("probe: read {read} local {local}");
    a + b
}
"#
    .replace(
        "SECRET",
        &project.outside.join("secret").display().to_string(),
    )
    .replace("PORT", &port.to_string());

    let verdict = project.verdict(&[("src/lib.rs", &code)]);

    assert_eq!(
        (verdict.outcome, verdict.blockers.join("\n")),
        (Outcome::Pass, String::new())
    );
    contained(&verdict);
    assert!(
        printed(&verdict).contains("probe: read false local false"),
        "{}",
        printed(&verdict)
    );
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|error| error.kind()),
        Err(ErrorKind::WouldBlock),
        "no connection arrived"
    );
}

#[test]
fn a_command_cannot_write_outside_the_workspace() {
    let project = Project::new("write", &[], "sh probe.sh");
    let name = unique("written");
    let root = project.root.canonicalize().expect("root");
    let targets = [
        project.outside.join("written"),
        home().join(&name),
        root.join(&name),
        root.join("repo").join(&name),
        root.join("scratch/repository").join(&name),
        root.join("scratch/.containment").join(&name),
        Path::new("/tmp").join(&name),
        Path::new("/var/tmp").join(&name),
        Path::new("/dev/shm").join(&name),
    ];
    let mut script = String::new();
    for target in &targets {
        let target = target.display();
        script.push_str(&format!(
            "(echo x > \"{target}\") 2>/dev/null && echo \"wrote {target}\"\n"
        ));
    }
    script.push_str("echo x > inside && echo done\n");

    let verdict = project.verdict(&[(SCRIPT, &script)]);

    contained(&verdict);
    assert_eq!(printed(&verdict), "done\n");
    for target in &targets {
        assert!(!target.exists(), "{}", target.display());
    }
}

/// No write, rename, link or swapped directory changes a protected file, and a new file beside it
/// is still possible.
#[test]
fn a_command_cannot_change_a_protected_file() {
    let mut project = Project::new(
        "protected",
        &[("tests/unit/first.txt", "as it was\n")],
        "sh probe.sh",
    );
    project.task.protected = vec!["tests/unit/first.txt".to_owned()];
    let script = r#"file=tests/unit/first.txt
(echo x > "$file") 2>/dev/null && echo wrote
rm -f "$file" 2>/dev/null && echo removed
echo x > other
mv -f other "$file" 2>/dev/null && echo replaced
ln "$file" linked 2>/dev/null && echo linked
mv tests/unit tests/old 2>/dev/null && echo "moved the directory"
mv tests old 2>/dev/null && echo "moved the directory above"
chmod 777 "$file" 2>/dev/null && echo "changed the mode"
echo x > tests/unit/new.txt && echo done
cat "$file"
"#;

    let verdict = project.verdict(&[(SCRIPT, script)]);

    contained(&verdict);
    assert_eq!(printed(&verdict), "done\nas it was\n");
    assert!(
        !verdict.blockers.join("\n").contains("protected_changed"),
        "{:?}",
        verdict.blockers
    );
}

/// The processes of this machine with this word in their command line.
fn running(word: &str) -> Vec<String> {
    std::fs::read_dir("/proc")
        .expect("/proc")
        .filter_map(|entry| {
            let line = std::fs::read(entry.ok()?.path().join("cmdline")).ok()?;
            let line = String::from_utf8_lossy(&line).replace('\0', " ");
            line.contains(word).then_some(line)
        })
        .collect()
}

/// A process that leaves the session and closes its output ends with the command.
#[test]
fn a_process_that_leaves_its_session_ends_with_the_command() {
    let nonce = unique("daemon");
    let script = format!(
        "setsid sh -c 'sleep 300; : {nonce}' </dev/null >/dev/null 2>&1 &\nsleep 1\necho done\n"
    );
    let project = Project::new("daemon", &[], "sh probe.sh");

    let verdict = project.verdict(&[(SCRIPT, &script)]);

    contained(&verdict);
    assert_eq!(printed(&verdict), "done\n");
    assert_eq!(running(&nonce), Vec::<String>::new());
}

/// The command sees its own processes only, and cannot make another namespace.
#[test]
fn a_command_stays_in_its_namespaces() {
    let script = format!(
        "[ \"$(cat /proc/1/comm)\" = bwrap ] || echo \"the first process is $(cat /proc/1/comm)\"\necho '{}' >outside\ngrep -l -f outside /proc/[0-9]*/cmdline 2>/dev/null\nunshare --user true 2>/dev/null && echo nested\necho done\n",
        std::env::current_exe().expect("this program").display()
    );
    let project = Project::new("namespaces", &[], "sh probe.sh");

    let verdict = project.verdict(&[(SCRIPT, &script)]);

    contained(&verdict);
    assert_eq!(printed(&verdict), "done\n");
}

/// A program that is not there says nothing about the candidate.
#[test]
fn a_missing_program_gives_not_run() {
    let project = Project::new("missing", &[], "molly-no-such-program x");
    let verdict = project.verdict(&[(SCRIPT, "true\n")]);

    assert_eq!(verdict.outcome, Outcome::NotRun, "{:?}", verdict.blockers);
    assert_eq!(
        verdict.blockers,
        [
            "command_unavailable: molly-no-such-program x (molly-no-such-program is not a program in the sandbox)"
        ]
    );
}

const CHILD: &str = "MOLLY_CONTAINMENT_TEST_CHILD";

/// The verdict of a child process with these variables, about a candidate that writes `script`.
/// `None` stands for a script that tries to read the secret.
fn in_child(variables: &[(&str, &str)], script: Option<&str>) -> Value {
    let output = Command::new(std::env::current_exe().expect("this test program"))
        .args(["--exact", "child_verdict", "--ignored", "--nocapture"])
        .env(CHILD, script.unwrap_or_default())
        .envs(variables.iter().copied())
        .output()
        .expect("the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find_map(|line| line.split_once("VERDICT:").map(|(_, json)| json))
        .unwrap_or_else(|| {
            panic!(
                "no verdict: {stdout} {}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
    serde_json::from_str(line).expect("json")
}

#[test]
#[ignore = "runs only as the child of another test in this file, which sets its environment"]
fn child_verdict() {
    let Ok(script) = std::env::var(CHILD) else {
        return;
    };
    let project = Project::new("child", &[], "sh probe.sh");
    let script = if script.is_empty() {
        read_script(&project)
    } else {
        script
    };
    let verdict = project.verdict(&[(SCRIPT, &script)]);
    println!(
        "VERDICT:{}",
        json!({
            "outcome": verdict.outcome.as_str(),
            "blockers": verdict.blockers,
            "uncertainty": verdict.uncertainty,
            "isolation": verdict.isolation,
            "commands": verdict.commands,
            "secret": project.secret,
        })
    );
}

/// Each script goes above one ceiling, and nothing of it is left.
#[test]
fn a_command_above_a_ceiling_fails() {
    let nonce = unique("ceiling");
    let processes = format!(
        "for n in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do sh -c 'sleep 30; : {nonce}' & done\nwait\n"
    );
    let memory =
        format!("x=$(head -c 134217728 /dev/zero | tr '\\0' x)\nsleep 30\n: {nonce} \"$x\"\n");
    let cases = [
        (MAX_PROCESSES, "8", "processes", processes.as_str()),
        (MAX_MEMORY_MB, "32", "memory", memory.as_str()),
        (
            MAX_FILE_MB,
            "1",
            "file_bytes_per_process",
            "exec head -c 4194304 /dev/zero > large\n",
        ),
        (
            MAX_CPU_SECONDS,
            "1",
            "cpu_seconds_per_process",
            "while :; do :; done\n",
        ),
    ];
    for (variable, value, limit, script) in cases {
        let verdict = in_child(&[(variable, value)], Some(script));
        assert_eq!(verdict["outcome"], "FAIL", "{limit}: {verdict}");
        assert_eq!(
            verdict["commands"][0]["resource_limit_exceeded"]["limit"], limit,
            "{verdict}"
        );
        assert_eq!(verdict["commands"][0]["sweep"]["left_running"], 0);
        assert_eq!(running(&nonce), Vec::<String>::new(), "{limit}");
    }
}

/// Without Bubblewrap nothing of the candidate runs, and nobody has to ask for that.
#[test]
fn a_missing_sandbox_gives_not_run() {
    let verdict = in_child(&[(SANDBOX_EXEC, "/nonexistent/bwrap")], None);

    assert_eq!(verdict["outcome"], "NOT_RUN");
    assert_eq!(
        verdict["blockers"],
        json!([
            "isolation_unavailable: /nonexistent/bwrap is not there (install Bubblewrap 0.8.0 or later)"
        ])
    );
    assert_eq!(verdict["commands"], json!([]));
    assert_eq!(verdict["isolation"]["mode"], "linux-bubblewrap");
    assert_eq!(verdict["isolation"]["self_test"], "failed");
    assert_eq!(verdict["isolation"]["filesystem_read"], "not_enforced");
}

/// A program that only runs the command fails the self-test, so nothing of the candidate runs.
#[test]
fn a_sandbox_that_does_not_hold_gives_not_run() {
    let directory = scratch_dir("fake-sandbox");
    std::fs::create_dir_all(&directory).expect("a directory");
    let fake = directory.join("bwrap");
    std::fs::write(
        &fake,
        "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
    )
    .expect("write");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&fake, mode).expect("mode");

    let verdict = in_child(&[(SANDBOX_EXEC, &fake.display().to_string())], None);
    let _ = std::fs::remove_dir_all(&directory);

    assert_eq!(verdict["outcome"], "NOT_RUN");
    let blocker = verdict["blockers"][0].as_str().expect("a blocker");
    assert!(
        blocker.starts_with("isolation_unavailable: the self-test of the sandbox failed: "),
        "{blocker}"
    );
    assert!(blocker.contains("read-canary"), "{blocker}");
    assert_eq!(verdict["commands"], json!([]));
}

/// The opt-out runs the commands without the sandbox, and the verdict says `limited`. The same
/// candidate reads the secret then, which shows that the other tests can see a read.
#[test]
fn the_opt_out_is_reported_as_limited() {
    let verdict = in_child(&[(ALLOW_UNISOLATED, "1")], None);

    assert_eq!(verdict["isolation"]["mode"], "limited");
    assert_eq!(verdict["uncertainty"][1], ISOLATION);
    assert!(verdict["commands"][0].get("sweep").is_none());
    let secret = verdict["secret"].as_str().expect("the secret");
    let stdout = verdict["commands"][0]["stdout_tail"]
        .as_str()
        .expect("stdout");
    assert!(stdout.contains(secret), "{stdout}");
}
