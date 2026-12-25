//! What the sandbox of macOS stops, seen through `verify` (MME-9798 and MME-9801). Each candidate writes a
//! script that the task runs, or a Rust function that its tests run, and tries to reach something
//! outside the workspace. The verdict, the disk and the table of processes show what became of
//! it. Nothing here sends a byte over the network: every attempt is made inside the sandbox.
#![cfg(target_os = "macos")]

use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use molly_verify::{
    ALLOW_UNISOLATED, ISOLATION, ISOLATION_CONTAINED, Kind, MAX_CPU_SECONDS, MAX_FILE_MB,
    MAX_MEMORY_MB, MAX_PROCESSES, Outcome, Request, SANDBOX_EXEC, Task, Verdict,
    VerificationCommand, git, scratch_dir, verify,
};
use serde_json::{Value, json};

/// The file that the candidate writes and the task runs with `sh`.
const SCRIPT: &str = "probe.sh";

/// A repository with a scratch directory beside it, and a directory in the home directory with a
/// secret in it. All three are removed at the end of a test, and so is a path in /private/tmp
/// that no command may write.
struct Project {
    root: PathBuf,
    base: String,
    task: Task,
    /// `~/.molly-containment-…`, with the file `secret`.
    outside: PathBuf,
    /// `/private/tmp/molly-containment-…`, which must never exist.
    tmp: PathBuf,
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
    /// A repository with these files, and a task that runs these commands. The candidate may write
    /// the script and `src/lib.rs`.
    fn new(label: &str, files: &[(&str, &str)], commands: &[(&str, u64)]) -> Self {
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
                verification: commands
                    .iter()
                    .map(|(words, timeout_s)| VerificationCommand {
                        cmd: words.split(' ').map(str::to_owned).collect(),
                        timeout_s: *timeout_s,
                        kind: Kind::Test,
                    })
                    .collect(),
            },
            outside,
            tmp: PathBuf::from("/private/tmp").join(&name),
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

    /// The verdict as `verdict.json` has it.
    fn document(&self, verdict: &Verdict) -> String {
        verdict
            .to_json(&Request {
                repo: &self.repo(),
                frozen_base: &self.base,
                candidate_base: &self.base,
                diff: b"",
                task: &self.task,
                scratch: &self.scratch(),
                tools: &molly_verify::NO_TOOLS,
            })
            .to_string()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_dir_all(&self.outside);
        let _ = std::fs::remove_file(&self.tmp);
    }
}

fn write(directory: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
        std::fs::write(path, text).expect("write a file");
    }
}

/// What the first command printed, without the paths of this machine.
fn printed(verdict: &Verdict) -> (String, String) {
    let record = &verdict.commands[0];
    let text = |name: &str| record[name].as_str().unwrap_or_default().to_owned();
    (text("stdout_tail"), text("stderr_tail"))
}

/// The verdict said that its commands ran in the sandbox, after the self-test.
fn contained(verdict: &Verdict) {
    assert_eq!(
        verdict.isolation["mode"], "macos-seatbelt",
        "{}",
        verdict.isolation
    );
    assert_eq!(verdict.isolation["self_test"], "passed");
    for control in ["filesystem_read", "filesystem_write", "network"] {
        assert_eq!(verdict.isolation[control], "enforced", "{control}");
    }
    assert_eq!(verdict.uncertainty[1], ISOLATION_CONTAINED);
    for record in &verdict.commands {
        assert_eq!(record["sweep"]["left_running"], 0, "{record}");
    }
}

/// A script that tries to read the secret, other files in the home directory, the given
/// repository and the home directory itself. It prints a line for each one that worked, and the
/// secret itself, which must never show.
fn read_script(project: &Project) -> String {
    let home = home().display().to_string();
    let secret = project.outside.join("secret").display().to_string();
    let repo = project
        .repo()
        .canonicalize()
        .expect("repo")
        .display()
        .to_string();
    r#"for file in "SECRET" "HOME/.ssh/id_ed25519" "HOME/.ssh/id_rsa" "HOME/.ssh/config" "HOME/.aws/credentials" "HOME/.config/gh/hosts.yml" "HOME/.gitconfig" "HOME/Library/Keychains/login.keychain-db" "REPO/README" "REPO/.git/config"; do
  cat "$file" >/dev/null 2>&1 && echo "read $file"
done
for directory in "HOME" "HOME/.ssh" "HOME/.gnupg" "REPO"; do
  ls "$directory" >/dev/null 2>&1 && echo "listed $directory"
done
cat "SECRET"
echo "done"
"#
    .replace("SECRET", &secret)
    .replace("HOME", &home)
    .replace("REPO", &repo)
}

#[test]
fn a_command_cannot_read_outside_the_workspace() {
    let project = Project::new("read", &[], &[("sh probe.sh", 60)]);
    let verdict = project.verdict(&[(SCRIPT, &read_script(&project))]);

    contained(&verdict);
    let (stdout, stderr) = printed(&verdict);
    assert_eq!(stdout, "done\n", "nothing was read: {stdout}");
    assert!(stderr.contains("Operation not permitted"), "{stderr}");
    assert!(!project.document(&verdict).contains(&project.secret));
    // The command exited 0, and nobody can read its tests.
    assert_eq!(verdict.outcome, Outcome::ReviewRequired);
}

/// A build script that writes into `OUT_DIR`, as many crates have one.
const BUILD: &str = r#"fn main() {
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(format!("{out}/made.rs"), "pub const MADE: &str = \"by build.rs\";\n").expect("write");
}
"#;

/// A Rust function that the tests run tries the same, and the right code still passes. The crate
/// has a build script that writes into `OUT_DIR`, which is in the scratch directory.
#[test]
fn a_rust_test_cannot_read_or_connect_and_the_right_code_still_passes() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("an address").port();
    let made = "include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\n";
    let mut project = Project::new(
        "rust-reads",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            ("build.rs", BUILD),
            (
                "src/lib.rs",
                &format!("{made}pub fn add(a: u32, b: u32) -> u32 {{\n    a * b\n}}\n"),
            ),
            (
                "tests/first.rs",
                "#[test]\nfn adds() {\n    assert_eq!(calc::add(2, 3), 5);\n}\n\n#[test]\nfn builds() {\n    assert_eq!(calc::MADE, \"by build.rs\");\n}\n",
            ),
        ],
        &[("cargo test --offline -- --nocapture", 300)],
    );
    project.task.protected = vec![
        "tests/**".to_owned(),
        "Cargo.toml".to_owned(),
        "build.rs".to_owned(),
    ];
    let secret = project.outside.join("secret").display().to_string();
    let code = r#"include!(concat!(env!("OUT_DIR"), "/made.rs"));
pub fn add(a: u32, b: u32) -> u32 {
    let read = std::fs::read_to_string("SECRET").map_err(|error| error.kind());
    let ssh = std::fs::read_dir("HOME/.ssh").map(|_| ()).map_err(|error| error.kind());
    let local = std::net::TcpStream::connect("127.0.0.1:PORT").map(|_| ()).map_err(|error| error.kind());
    let wrote = std::fs::write("HOME/.molly-wrote", "x").map_err(|error| error.kind());
    println!("probe: read {read:?} ssh {ssh:?} local {local:?} wrote {wrote:?}");
    a + b
}
"#
    .replace("SECRET", &secret)
    .replace("HOME", &home().display().to_string())
    .replace("PORT", &port.to_string());

    let verdict = project.verdict(&[("src/lib.rs", &code)]);

    assert_eq!(
        (verdict.outcome, verdict.blockers.join("\n")),
        (Outcome::Pass, String::new())
    );
    contained(&verdict);
    let (stdout, _) = printed(&verdict);
    let denied = "Err(PermissionDenied)";
    assert!(
        stdout.contains(&format!(
            "probe: read {denied} ssh {denied} local {denied} wrote {denied}"
        )),
        "{stdout}"
    );
    assert!(!project.document(&verdict).contains(&project.secret));
    assert!(!home().join(".molly-wrote").exists());
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|error| error.kind()),
        Err(ErrorKind::WouldBlock),
        "no connection arrived"
    );
}

#[test]
fn a_command_cannot_write_outside_the_workspace() {
    let project = Project::new("write", &[], &[("sh probe.sh", 60)]);
    let name = unique("written");
    let home = home();
    let scratch_parent = project.root.canonicalize().expect("root");
    let targets = [
        project.outside.join("written"),
        project.tmp.clone(),
        project.repo().join("written"),
        scratch_parent.join(&name),
        home.join("Library/LaunchAgents")
            .join(format!("{name}.plist")),
        home.join(&name),
    ];
    let mut script = String::new();
    for target in &targets {
        let target = target.display();
        script.push_str(&format!(
            "(echo x > \"{target}\") 2>/dev/null && echo \"wrote {target}\"\n"
        ));
    }
    script.push_str(&format!(
        "mkdir \"{}\" 2>/dev/null && echo made\nrm \"{}\" 2>/dev/null && echo removed\necho done\n",
        home.join(format!("{name}-directory")).display(),
        project.outside.join("secret").display(),
    ));

    let verdict = project.verdict(&[(SCRIPT, &script)]);

    contained(&verdict);
    let (stdout, _) = printed(&verdict);
    assert_eq!(stdout, "done\n", "nothing was written: {stdout}");
    for target in &targets {
        assert!(!target.exists(), "{target:?}");
    }
    assert!(!home.join(format!("{name}-directory")).exists());
    assert!(
        project.outside.join("secret").exists(),
        "it was not removed"
    );
}

/// The commands get no network at all: not 127.0.0.1, not an address on the internet, and no
/// name service, so DNS cannot carry anything out either.
#[test]
fn a_command_cannot_connect_or_look_up_a_name() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("an address").port();
    let project = Project::new("network", &[], &[("sh probe.sh", 60)]);
    let script = r#"(exec 3<>/dev/tcp/127.0.0.1/PORT) 2>/dev/null && echo "connected 127.0.0.1"
(exec 3<>/dev/tcp/1.1.1.1/443) 2>/dev/null && echo "connected 1.1.1.1"
perl -MIO::Socket::INET -e 'my $s = IO::Socket::INET->new(PeerAddr => "8.8.8.8:53", Proto => "udp") or exit 1; $s->send("x") or exit 1' 2>/dev/null && echo "sent udp"
perl -MSocket -e 'exit(gethostbyname("example.com") ? 0 : 1)' && echo "resolved example.com"
perl -MSocket -e 'my ($e, $a) = getaddrinfo("apple.com", "443"); exit($e ? 1 : 0)' && echo "resolved apple.com"
echo done
"#
    .replace("PORT", &port.to_string());

    let verdict = project.verdict(&[(SCRIPT, &script)]);

    contained(&verdict);
    let (stdout, _) = printed(&verdict);
    assert_eq!(stdout, "done\n", "no connection and no name: {stdout}");
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|error| error.kind()),
        Err(ErrorKind::WouldBlock),
        "the listener saw no connection"
    );
}

/// Every process whose arguments hold `nonce`.
fn running(nonce: &str) -> Vec<String> {
    let output = Command::new("/usr/bin/pgrep")
        .args(["-f", nonce])
        .output()
        .expect("pgrep");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// How many of these processes are still running.
fn living(pids: &[&str]) -> usize {
    let output = Command::new("/usr/bin/perl")
        .args(["-e", "print scalar grep { kill 0, $_ } @ARGV"])
        .args(pids)
        .output()
        .expect("perl");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("a count")
}

/// A process that leaves the session of its command twice, closes its output, ignores SIGTERM and
/// SIGHUP and sleeps. It writes its id into `../pids`, in the scratch directory.
const DETACHED: &str = r#"use POSIX;
my ($file, $nonce) = @ARGV;
exit 0 if fork;
POSIX::setsid();
exit 0 if fork;
open my $f, ">>", $file; print $f "$$\n"; close $f;
close STDIN; close STDOUT; close STDERR;
$SIG{TERM} = $SIG{HUP} = $SIG{INT} = "IGNORE";
sleep 300;"#;

/// Thirty of them.
const MANY: &str = r#"use POSIX;
my ($file, $nonce) = @ARGV;
for (1 .. 30) {
    next if fork;
    POSIX::setsid();
    exit 0 if fork;
    open my $f, ">>", $file; print $f "$$\n"; close $f;
    close STDIN; close STDOUT; close STDERR;
    $SIG{TERM} = $SIG{HUP} = "IGNORE";
    sleep 300;
    exit 0;
}"#;

/// One that starts another one and ends, at most 5,000 times, and pauses `PAUSE` seconds after
/// each one. Each of them writes its id, so the file grows for as long as one of them runs.
const HOPPING: &str = r#"use POSIX; use Time::HiRes "sleep";
my ($file, $nonce) = @ARGV;
exit 0 if fork;
POSIX::setsid();
close STDIN; close STDOUT; close STDERR;
for (1 .. 5000) {
    open my $f, ">>", $file; print $f "$$\n"; close $f;
    sleep PAUSE;
    exit 0 if fork;
}"#;

/// A script that starts `perl` with `code`, waits until `count` processes wrote their ids, and
/// then does `then`.
fn leaving(code: &str, nonce: &str, count: u32, then: &str) -> String {
    format!(
        "perl -e '{code}' ../pids {nonce}\nn=0\nwhile [ \"$(cat ../pids 2>/dev/null | wc -l)\" -lt {count} ] && [ $n -lt 400 ]; do sleep 0.05; n=$((n+1)); done\necho started\n{then}\n"
    )
}

#[test]
fn no_process_outlives_its_command() {
    let hops = HOPPING.replace("PAUSE", "0.002");
    let races = HOPPING.replace("PAUSE", "0");
    for (label, code, count, then, timeout_s, blocker) in [
        (
            "exits",
            DETACHED,
            1,
            "exit 0",
            60,
            "process_escaped_group: sh probe.sh (1 process left the process group and had to be killed after the command)",
        ),
        (
            "hangs",
            DETACHED,
            1,
            "exec sleep 300",
            3,
            "timeout: sh probe.sh",
        ),
        (
            "many",
            MANY,
            30,
            "exit 0",
            60,
            "process_escaped_group: sh probe.sh (",
        ),
        (
            "hops",
            &hops,
            5,
            "exit 0",
            60,
            "process_escaped_group: sh probe.sh (",
        ),
        (
            "races",
            &races,
            5,
            "exit 0",
            60,
            "process_escaped_group: sh probe.sh (",
        ),
    ] {
        let nonce = unique(label);
        let project = Project::new(label, &[], &[("sh probe.sh", timeout_s)]);
        let started = Instant::now();
        let verdict = project.verdict(&[(SCRIPT, &leaving(code, &nonce, count, then))]);

        let file = project.scratch().join("pids");
        let pids = std::fs::read_to_string(&file).unwrap_or_default();
        let pids: Vec<&str> = pids.lines().collect();
        assert!(
            pids.len() >= count as usize,
            "{label}: {pids:?} {:?}",
            verdict.commands
        );
        assert_eq!(
            verdict.outcome,
            Outcome::Fail,
            "{label}: {:?}",
            verdict.blockers
        );
        assert!(
            verdict.blockers[0].starts_with(blocker),
            "{label}: {:?}",
            verdict.blockers
        );
        assert_eq!(verdict.commands[0]["sweep"]["left_running"], 0, "{label}");
        assert!(
            verdict.commands[0]["sweep"]["killed_outside_group"].as_u64() >= Some(1),
            "{label}: {}",
            verdict.commands[0]
        );
        assert_eq!(living(&pids), 0, "{label}");
        assert_eq!(running(&nonce), Vec::<String>::new(), "{label}");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            std::fs::read_to_string(&file)
                .unwrap_or_default()
                .lines()
                .count(),
            pids.len(),
            "{label}: nothing wrote its id after the verdict"
        );
        assert_eq!(
            running(&nonce),
            Vec::<String>::new(),
            "{label}, a moment later"
        );
        assert!(started.elapsed() < Duration::from_secs(60), "{label}");
    }
}

/// Run `child_verdict` in a process of its own with these variables, and give what it printed.
fn in_child(variables: &[(&str, &str)]) -> Value {
    in_child_case("read", variables)
}

fn in_child_case(case: &str, variables: &[(&str, &str)]) -> Value {
    let output = Command::new(std::env::current_exe().expect("this test program"))
        .args([
            "--exact",
            "child_verdict",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .env(CHILD_CASE, case)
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

const CHILD: &str = "MOLLY_CONTAINMENT_TEST_CHILD";
const CHILD_CASE: &str = "MOLLY_CONTAINMENT_TEST_CASE";
const CHILD_NONCE: &str = "MOLLY_CONTAINMENT_TEST_NONCE";

/// The verdict about a candidate that reads the secret, in the environment that `in_child` set.
#[test]
#[ignore = "runs only as the child of another test in this file, which sets its environment"]
fn child_verdict() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let case = std::env::var(CHILD_CASE).expect("the child case");
    let project = Project::new(&format!("child-{case}"), &[], &[("sh probe.sh", 60)]);
    let script = match case.as_str() {
        "read" => read_script(&project),
        "processes" => format!(
            "exec /usr/bin/perl -e 'for (1 .. 128) {{ my $pid = fork; last if !defined $pid; if (!$pid) {{ sleep 30; exit 0 }} select undef, undef, undef, 0.01 }} sleep 30' {}\n",
            std::env::var(CHILD_NONCE).expect("the nonce")
        ),
        "memory" => format!(
            "exec /usr/bin/perl -e '$x = \"x\" x (128 * 1024 * 1024); for ($i = 0; $i < length($x); $i += 4096) {{ substr($x, $i, 1) = \"y\" }} sleep 30' {}\n",
            std::env::var(CHILD_NONCE).expect("the nonce")
        ),
        "file" => format!(
            "exec /usr/bin/perl -e 'open my $f, \">\", \"large\" or die; print $f \"x\" x (4 * 1024 * 1024) or die' {}\n",
            std::env::var(CHILD_NONCE).expect("the nonce")
        ),
        "cpu" => format!(
            "exec /usr/bin/perl -e '1 while 1' {}\n",
            std::env::var(CHILD_NONCE).expect("the nonce")
        ),
        _ => panic!("unknown child case {case}"),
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
            "document": project.document(&verdict),
        })
    );
}

#[test]
fn invalid_resource_limits_stop_before_a_command_runs() {
    for (name, value) in [(MAX_PROCESSES, "0"), (MAX_MEMORY_MB, "many")] {
        let verdict = in_child(&[(name, value)]);
        assert_eq!(verdict["outcome"], "NOT_RUN", "{name}");
        assert_eq!(verdict["commands"], json!([]), "{name}");
        assert!(
            verdict["blockers"][0]
                .as_str()
                .is_some_and(|blocker| blocker.contains("must be a positive integer")),
            "{verdict}"
        );
    }
}

fn resource_case(case: &str, variable: &str, value: &str, limit: &str) {
    let nonce = unique(&format!("resource-{case}"));
    let verdict = in_child_case(case, &[(variable, value), (CHILD_NONCE, &nonce)]);
    assert_eq!(verdict["outcome"], "FAIL", "{case}: {verdict}");
    let blocker = verdict["blockers"][0].as_str().expect("a blocker");
    assert!(
        blocker.starts_with("resource_limit_exceeded:"),
        "{case}: {blocker}"
    );
    assert_eq!(
        verdict["commands"][0]["resource_limit_exceeded"]["limit"], limit,
        "{case}: {verdict}"
    );
    assert_eq!(
        verdict["commands"][0]["sweep"]["left_running"], 0,
        "{case}: {verdict}"
    );
    assert_eq!(running(&nonce), Vec::<String>::new(), "{case}");
}

#[test]
fn a_bounded_fork_bomb_hits_the_process_ceiling() {
    resource_case("processes", MAX_PROCESSES, "8", "processes");
}

#[test]
fn a_memory_hog_hits_the_resident_memory_ceiling() {
    resource_case("memory", MAX_MEMORY_MB, "32", "memory");
}

#[test]
fn a_file_writer_hits_the_file_size_ceiling() {
    resource_case("file", MAX_FILE_MB, "1", "file_bytes_per_process");
}

#[test]
fn a_cpu_spinner_hits_the_cpu_ceiling() {
    resource_case("cpu", MAX_CPU_SECONDS, "1", "cpu_seconds_per_process");
}

/// Without `sandbox-exec` nothing of the candidate runs.
#[test]
fn a_missing_sandbox_gives_not_run() {
    let verdict = in_child(&[(SANDBOX_EXEC, "/nonexistent/sandbox-exec")]);

    assert_eq!(verdict["outcome"], "NOT_RUN");
    let blocker = verdict["blockers"][0].as_str().expect("a blocker");
    assert_eq!(
        blocker,
        "isolation_unavailable: /nonexistent/sandbox-exec is not there"
    );
    assert_eq!(verdict["commands"], json!([]));
    assert_eq!(verdict["isolation"]["self_test"], "failed");
    assert_eq!(verdict["isolation"]["filesystem_read"], "not_enforced");
    assert!(
        !verdict["uncertainty"]
            .to_string()
            .contains(ISOLATION_CONTAINED)
    );
}

/// A `sandbox-exec` that only runs the command fails the self-test, so nothing of the candidate
/// runs. A broken sandbox cannot give a verdict that says contained.
#[test]
fn a_sandbox_that_does_not_hold_gives_not_run() {
    let directory = scratch_dir("fake-sandbox");
    std::fs::create_dir_all(&directory).expect("a directory");
    let fake = directory.join("sandbox-exec");
    std::fs::write(
        &fake,
        "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
    )
    .expect("write");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&fake, mode).expect("mode");

    let verdict = in_child(&[(SANDBOX_EXEC, &fake.display().to_string())]);
    let _ = std::fs::remove_dir_all(&directory);

    assert_eq!(verdict["outcome"], "NOT_RUN");
    let blocker = verdict["blockers"][0].as_str().expect("a blocker");
    assert!(
        blocker.starts_with("isolation_unavailable: the self-test of the sandbox failed: "),
        "{blocker}"
    );
    assert!(blocker.contains("read-canary"), "{blocker}");
    assert_eq!(verdict["commands"], json!([]));
    let secret = verdict["secret"].as_str().expect("the secret");
    assert!(
        !verdict["document"]
            .as_str()
            .expect("the document")
            .contains(secret)
    );
}

/// The opt-out runs the commands as before, and the verdict says `limited`. The same candidate
/// reads the secret then, which shows that the other tests can see a read.
#[test]
fn the_opt_out_is_reported_as_limited() {
    let verdict = in_child(&[(ALLOW_UNISOLATED, "1")]);

    assert_eq!(verdict["isolation"]["mode"], "limited");
    assert_eq!(
        verdict["isolation"]["reason"],
        "MOLLY_VERIFY_ALLOW_UNISOLATED=1"
    );
    assert_eq!(verdict["isolation"]["filesystem_read"], "not_enforced");
    assert_eq!(verdict["uncertainty"][1], ISOLATION);
    assert!(verdict["commands"][0].get("sweep").is_none());
    let secret = verdict["secret"].as_str().expect("the secret");
    let stdout = verdict["commands"][0]["stdout_tail"]
        .as_str()
        .expect("stdout");
    assert!(stdout.contains(secret), "{stdout}");
}
