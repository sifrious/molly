//! The Seatbelt profile of one verification, the self-test that shows that it holds, and the
//! sweep that ends every process in it.
//!
//! Each command starts as `/usr/bin/sandbox-exec -p <profile> -D <name>=<path>… -- <command>`.
//! `sandbox-exec` applies the profile to itself and then runs the command, so the command and
//! everything that it starts are in the sandbox, and none of them can leave it: macOS refuses to
//! apply a second profile, refuses to start a program with the setuid bit, and launchd refuses
//! jobs from a sandboxed process. The paths are parameters, so a quote or a space in a path
//! cannot change the profile.
//!
//! The verifier does not call `sandbox_init` itself between `fork` and `exec`: it has threads that
//! read the output of the commands, and after a `fork` only calls that never allocate are safe.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::{CString, OsString, c_int};
use std::io::{BufRead as _, BufReader, Read as _};
use std::net::TcpListener;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::darwin::{self, SIGCONT, SIGKILL, SIGSTOP};
use super::{ResourceLimits, ResourceUsage, Swept};

/// Where macOS keeps the program.
pub(crate) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// The areas whose files no command may read. The home directory, the given repository and the
/// temp directory of the verifier come on top. Below them only the scratch directory, `CARGO_HOME`
/// and `RUSTUP_HOME` stay readable, and for a Go module the module cache of Go.
const DENIED: [&str; 5] = [
    "/Users",
    "/Volumes",
    "/private/tmp",
    "/private/var/tmp",
    "/private/var/folders",
];

/// How long the sweep looks for processes before it gives up.
const SWEEP: Duration = Duration::from_secs(10);

/// How many rounds in a row must find no process before the sweep ends. A process that starts
/// another one and ends, again and again, can be gone between the list of processes and the check
/// of its id, so one empty round proves little.
const QUIET: u32 = 20;

/// How the record of a command names its environment in the sandbox.
pub(crate) const ENVIRONMENT: &str = "cleared; allowlist PATH USER LOGNAME LANG LC_ALL RUSTUP_TOOLCHAIN, plus HOME and TMPDIR (empty directories in the scratch directory) CARGO_HOME RUSTUP_HOME (as the verifier has them) CARGO_TARGET_DIR CARGO_TERM_COLOR CARGO_NET_OFFLINE";

/// The sandbox of one verification.
pub(crate) struct Seatbelt {
    program: PathBuf,
    profile: String,
    /// The value of each parameter of the profile.
    params: BTreeMap<String, PathBuf>,
    /// A file that the profile denies reading, and one that it allows. Only a process of this
    /// sandbox answers no to the first and yes to the second: every other sandbox on this Mac
    /// denies both, and a process without a sandbox may read both.
    deny: CString,
    allow: CString,
    home: PathBuf,
    tmp: PathBuf,
    cargo_home: Option<PathBuf>,
    rustup_home: Option<PathBuf>,
    /// `verifier.path_dirs`, checked: readable and first on `PATH`.
    tool_dirs: Vec<PathBuf>,
    limits: ResourceLimits,
}

/// The paths that the profile names.
struct Places {
    scratch: PathBuf,
    denied: Vec<PathBuf>,
    readable: Vec<PathBuf>,
    above: Vec<PathBuf>,
    home: Option<PathBuf>,
    cargo_home: Option<PathBuf>,
    rustup_home: Option<PathBuf>,
    credentials: Vec<PathBuf>,
}

impl Places {
    fn of(scratch: &Path, given: &Path, tool_reads: &[PathBuf]) -> Result<Self, String> {
        let scratch = real(scratch)
            .ok_or_else(|| "the scratch directory of the verifier is not there".to_owned())?;
        let home = std::env::var_os("HOME").and_then(|home| real(Path::new(&home)));
        let tool_home = |variable: &str, default: &str| {
            std::env::var_os(variable)
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|home| home.join(default)))
                .and_then(|path| real(&path))
        };
        let cargo_home = tool_home("CARGO_HOME", ".cargo");
        let rustup_home = tool_home("RUSTUP_HOME", ".rustup");
        let credentials = cargo_home.as_ref().map_or_else(Vec::new, |home| {
            vec![home.join("credentials"), home.join("credentials.toml")]
        });

        let mut denied: Vec<PathBuf> = DENIED.iter().map(PathBuf::from).collect();
        denied.extend(home.clone());
        denied.extend(real(&std::env::temp_dir()));
        denied.extend(real(given));
        denied.retain(|path| path.parent().is_some());
        denied.sort();
        denied.dedup();

        let mut readable = vec![scratch.clone()];
        readable.extend(cargo_home.clone());
        readable.extend(rustup_home.clone());
        // Read and execute only: writes stay denied everywhere but the scratch directory.
        readable.extend(tool_reads.iter().cloned());

        let mut above = BTreeSet::new();
        for path in &readable {
            above.extend(
                path.ancestors()
                    .skip(1)
                    .filter(|up| up.parent().is_some())
                    .map(Path::to_path_buf),
            );
        }

        Ok(Self {
            scratch,
            denied,
            readable,
            above: above.into_iter().collect(),
            home,
            cargo_home,
            rustup_home,
            credentials,
        })
    }
}

/// `path` with every link and `..` resolved, so `/tmp` becomes `/private/tmp`. Seatbelt compares
/// the resolved path. `None` when it is not there.
fn real(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

/// The module cache of Go, when the workspace is a Go module or a Go workspace. A candidate cannot
/// make it one: both files are build control. A cache that holds the home directory or the given
/// repository would open them, so it stays closed.
fn go_modules(workspace: &Path, given: &Path) -> Option<PathBuf> {
    if !["go.mod", "go.work"]
        .iter()
        .any(|name| workspace.join(name).is_file())
    {
        return None;
    }
    let cache = crate::runner::go::module_cache()?;
    let home = std::env::var_os("HOME").and_then(|home| real(Path::new(&home)));
    let holds = |path: Option<PathBuf>| path.is_some_and(|path| path.starts_with(&cache));
    (cache.parent().is_some() && !holds(home) && !holds(real(given))).then_some(cache)
}

/// The profile for these numbers of denied, readable and parent directories. The paths are the
/// parameters `DENIED_<n>`, `READABLE_<n>` and `ABOVE_<n>`. Rules that come later win.
///
/// There is no rule about `process-info*`: macOS 27 ignores `(target …)` for it, so such a rule
/// either holds for no process or for every process, the own ones too.
fn profile(
    denied: usize,
    readable: usize,
    above: usize,
    credentials: usize,
    protected: usize,
    parents: usize,
) -> String {
    let list = |filter: &str, name: &str, count: usize| -> String {
        (0..count)
            .map(|number| format!(" ({filter} (param \"{name}_{number}\"))"))
            .collect()
    };
    let mut text = String::from("(version 1)\n(allow default)\n");
    // A rule without a filter would hold for every path, so an empty list gets no rule.
    if denied > 0 {
        text.push_str(&format!(
            "(deny file-read*{})\n",
            list("subpath", "DENIED", denied)
        ));
    }
    if above > 0 {
        text.push_str(&format!(
            "(allow file-read-metadata{})\n",
            list("literal", "ABOVE", above)
        ));
    }
    if readable > 0 {
        text.push_str(&format!(
            "(allow file-read*{})\n",
            list("subpath", "READABLE", readable)
        ));
    }
    if credentials > 0 {
        text.push_str(&format!(
            "(deny file-read*{})\n",
            list("literal", "CREDENTIAL", credentials)
        ));
    }
    text.push_str(concat!(
        "(deny file-write*)\n",
        "(allow file-write* (subpath (param \"SCRATCH\")) (literal \"/dev/null\") (regex #\"^/dev/fd/[0-9]+$\"))\n",
        "(deny file-write* (literal (param \"SCRATCH\")) (subpath (param \"REPOSITORY\")) (subpath (param \"CANARIES\")))\n",
        "(deny file-read* file-write* file-ioctl (literal \"/dev/tty\") (regex #\"^/dev/ttys[0-9]+$\"))\n",
        "(deny network*)\n",
        "(deny mach-lookup)\n",
        "(deny ipc-posix* ipc-sysv*)\n",
        "(deny signal)\n",
        "(allow signal (target same-sandbox))\n",
        "(deny file-read* (literal (param \"CANARY\")))\n",
    ));
    if protected + parents > 0 {
        text.push_str(&format!(
            "(deny file-write*{}{})\n",
            list("literal", "PROTECTED", protected),
            list("literal", "PROTECTED_PARENT", parents)
        ));
    }
    if protected > 0 {
        text.push_str(&format!(
            "(deny file-link{})\n(deny file-clone{})\n",
            list("literal", "PROTECTED", protected),
            list("literal", "PROTECTED", protected)
        ));
    }
    text
}

/// 32 random hex digits.
fn random() -> Result<String, String> {
    let mut bytes = [0_u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| format!("no random number: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// What the probe tries, as a script for `/bin/bash`. Its arguments are a file that the profile
/// denies, the home directory, a file outside the scratch directory, and a port on 127.0.0.1 that
/// the verifier listens on. It names everything that worked, waits until the verifier closes its
/// input, and ends.
const PROBE: &str = r#"found=""
cat -- "$1" >/dev/null 2>&1 && found="$found read-canary"
if [ -n "$2" ]; then ls -- "$2" >/dev/null 2>&1 && found="$found read-home"; fi
: 2>/dev/null >"$3" && found="$found wrote-outside"
(exec 3<>"/dev/tcp/127.0.0.1/$4") 2>/dev/null && found="$found connected"
echo "probe:${found:- none}"
read -r _ || true
"#;

impl Seatbelt {
    /// Write the canaries into `scratch`, make the profile, and run the self-test.
    pub(crate) fn start(
        program: &Path,
        scratch: &Path,
        given: &Path,
        workspace: &Path,
        protected: &[PathBuf],
        tools: &crate::Tools,
        limits: ResourceLimits,
    ) -> Result<Self, String> {
        if !program.is_file() {
            return Err(format!("{} is not there", program.display()));
        }
        let workspace = real(workspace)
            .ok_or_else(|| "the workspace of the verifier is not there".to_owned())?;
        let modules = go_modules(&workspace, given);
        let mut reads = tools.reads.clone();
        reads.extend(modules.clone());
        let places = Places::of(scratch, given, &reads)?;
        let mut protected_paths = Vec::new();
        let mut protected_parents = BTreeSet::new();
        for path in protected {
            let path = real(path)
                .ok_or_else(|| format!("the protected file {} is not there", path.display()))?;
            if !path.starts_with(&workspace) {
                return Err(format!(
                    "the protected file {} is outside the workspace",
                    path.display()
                ));
            }
            if let Some(parent) = path.parent() {
                protected_parents.extend(
                    parent
                        .ancestors()
                        .take_while(|ancestor| ancestor.starts_with(&workspace))
                        .map(Path::to_path_buf),
                );
            }
            protected_paths.push(path);
        }
        protected_paths.sort();
        protected_paths.dedup();
        let protected_parents: Vec<PathBuf> = protected_parents.into_iter().collect();
        let token = random()?;
        let canaries = places.scratch.join(".containment");
        let deny = canaries.join(format!("deny-{token}"));
        let allow = canaries.join(format!("allow-{token}"));
        let home = places.scratch.join("home");
        let tmp = places.scratch.join("tmp");
        for directory in [&canaries, &home, &tmp] {
            std::fs::create_dir_all(directory).map_err(|error| format!("io: {error}"))?;
        }
        for file in [&deny, &allow] {
            std::fs::write(file, "canary\n").map_err(|error| format!("io: {error}"))?;
        }
        let path_text = |path: &Path| {
            CString::new(path.as_os_str().as_bytes()).map_err(|error| error.to_string())
        };

        let mut params = BTreeMap::new();
        params.insert("SCRATCH".to_owned(), places.scratch.clone());
        params.insert("REPOSITORY".to_owned(), places.scratch.join("repository"));
        params.insert("CANARIES".to_owned(), canaries.clone());
        params.insert("CANARY".to_owned(), deny.clone());
        for (name, paths) in [
            ("DENIED", &places.denied),
            ("READABLE", &places.readable),
            ("ABOVE", &places.above),
            ("CREDENTIAL", &places.credentials),
            ("PROTECTED", &protected_paths),
            ("PROTECTED_PARENT", &protected_parents),
        ] {
            for (number, path) in paths.iter().enumerate() {
                params.insert(format!("{name}_{number}"), path.clone());
            }
        }

        let mut profile = profile(
            places.denied.len(),
            places.readable.len(),
            places.above.len(),
            places.credentials.len(),
            protected_paths.len(),
            protected_parents.len(),
        );
        if let Some(modules) = modules {
            // Clones of repositories, with the addresses that they came from. A build needs none.
            profile.push_str("(deny file-read* (subpath (param \"GO_CLONES\")))\n");
            params.insert("GO_CLONES".to_owned(), modules.join("cache/vcs"));
        }

        let seatbelt = Self {
            program: program.to_path_buf(),
            profile,
            params,
            deny: path_text(&deny)?,
            allow: path_text(&allow)?,
            home,
            tmp,
            cargo_home: places.cargo_home.clone(),
            rustup_home: places.rustup_home.clone(),
            tool_dirs: tools.path.clone(),
            limits,
        };
        seatbelt.self_test(&places, &deny)?;
        Ok(seatbelt)
    }

    /// The process of `program` in the sandbox. Its arguments come after this.
    pub(crate) fn command(&self, program: &str) -> Command {
        let mut command = Command::new(&self.program);
        command.arg("-p").arg(&self.profile);
        for (name, path) in &self.params {
            let mut value = OsString::from(format!("{name}="));
            value.push(path);
            command.arg("-D").arg(value);
        }
        command.arg("--").arg(program);
        command
    }

    pub(crate) fn apply_resource_limits(&self, command: &mut Command) {
        darwin::apply_resource_limits(command, self.limits.cpu_seconds, self.limits.file_bytes);
    }

    pub(crate) fn limits(&self) -> ResourceLimits {
        self.limits
    }

    pub(crate) fn resource_usage(&self) -> Result<ResourceUsage, String> {
        let members = self.members()?;
        let memory_bytes = members
            .iter()
            .filter_map(|pid| darwin::resident_size(*pid))
            .fold(0_u64, u64::saturating_add);
        Ok(ResourceUsage {
            processes: u64::try_from(members.len()).unwrap_or(u64::MAX),
            memory_bytes,
        })
    }

    /// The variables that a command in the sandbox gets on top of the allowlist.
    pub(crate) fn environment(&self) -> Vec<(&'static str, OsString)> {
        let mut variables = vec![
            ("HOME", self.home.clone().into_os_string()),
            ("TMPDIR", self.tmp.clone().into_os_string()),
        ];
        if let Some(path) = &self.cargo_home {
            variables.push(("CARGO_HOME", path.clone().into_os_string()));
        }
        if let Some(path) = &self.rustup_home {
            variables.push(("RUSTUP_HOME", path.clone().into_os_string()));
        }
        if !self.tool_dirs.is_empty() {
            let inherited =
                crate::command::absolute_entries(&std::env::var_os("PATH").unwrap_or_default());
            let path = std::env::join_paths(
                self.tool_dirs
                    .iter()
                    .cloned()
                    .chain(std::env::split_paths(&inherited)),
            )
            .unwrap_or(inherited);
            variables.push(("PATH", path));
        }
        variables
    }

    /// The program that applies the sandbox, when it is not `/usr/bin/sandbox-exec`.
    pub(crate) fn other_program(&self) -> Option<String> {
        (self.program != Path::new(SANDBOX_EXEC)).then(|| self.program.display().to_string())
    }

    /// Whether `pid` is a process of this sandbox.
    fn holds(&self, pid: c_int) -> bool {
        darwin::denies_reading(pid, &self.deny) == Some(true)
            && darwin::denies_reading(pid, &self.allow) == Some(false)
    }

    /// The processes of this sandbox, without this process.
    fn members(&self) -> Result<Vec<c_int>, String> {
        let me = c_int::try_from(std::process::id()).unwrap_or(-1);
        let pids = darwin::all_pids()
            .map_err(|error| format!("the processes cannot be listed: {error}"))?;
        Ok(pids
            .into_iter()
            .filter(|&pid| pid > 0 && pid != me && self.holds(pid))
            .collect())
    }

    /// Stop and kill every process of this sandbox, round after round, until `QUIET` rounds in a
    /// row find none and a last round has checked every process again. A process whose group is
    /// not `group` left the group of its command.
    ///
    /// A process cannot join the sandbox after it started, so a round checks only the processes
    /// that the rounds before it have not seen. That keeps a round short: it lists the processes
    /// and checks the new ones within a fraction of a millisecond, and each one that it finds is
    /// stopped at once, so it cannot start another one.
    pub(crate) fn sweep(&self, group: Option<c_int>) -> Swept {
        let me = c_int::try_from(std::process::id()).unwrap_or(-1);
        let started = Instant::now();
        let mut others = HashSet::new();
        let mut outside = BTreeSet::new();
        let mut inside = BTreeSet::new();
        let mut quiet = 0;
        while started.elapsed() < SWEEP {
            let pids = match darwin::all_pids() {
                Ok(pids) => pids,
                Err(error) => {
                    return Swept {
                        outside_group: outside.len(),
                        in_group: inside.len(),
                        left: 0,
                        error: Some(format!("the processes cannot be listed: {error}")),
                    };
                }
            };
            let every = others.is_empty();
            let mut stopped = Vec::new();
            for pid in pids {
                if pid <= 0 || pid == me || others.contains(&pid) {
                    continue;
                }
                if !self.holds(pid) {
                    others.insert(pid);
                    continue;
                }
                if darwin::signal(pid, SIGSTOP).is_ok() {
                    match after_stop(self.holds(pid)) {
                        AfterStop::Kill => {
                            if !outside.contains(&pid) && !inside.contains(&pid) {
                                if group.is_some() && darwin::group(pid) == group {
                                    inside.insert(pid);
                                } else {
                                    outside.insert(pid);
                                }
                            }
                            stopped.push(pid);
                        }
                        AfterStop::Continue => {
                            let _ = darwin::signal(pid, SIGCONT);
                        }
                    }
                }
            }
            if stopped.is_empty() {
                quiet += 1;
                if quiet >= QUIET {
                    if every {
                        return Swept {
                            outside_group: outside.len(),
                            in_group: inside.len(),
                            left: 0,
                            error: None,
                        };
                    }
                    // The id of a process that ended can come back as one of the sandbox.
                    others.clear();
                }
            } else {
                quiet = 0;
                // Ask again before each kill: a process id that ended meanwhile can be another
                // one's.
                for pid in stopped {
                    if self.holds(pid) {
                        let _ = darwin::signal(pid, SIGKILL);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let left = self.members();
        Swept {
            outside_group: outside.len(),
            in_group: inside.len(),
            left: left.as_ref().map_or(0, Vec::len),
            error: left.err(),
        }
    }

    /// Show that the profile holds before any code of the candidate runs: a probe in the sandbox
    /// cannot read a file that the profile denies or the home directory, cannot write outside the
    /// scratch directory, and cannot connect to a port on 127.0.0.1 that this process listens on.
    /// The sweep has to find the probe, and nothing may be left after it.
    fn self_test(&self, places: &Places, deny: &Path) -> Result<(), String> {
        let failed = |what: String| format!("the self-test of the sandbox failed: {what}");
        let listener = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.set_nonblocking(true).map(|()| listener))
            .map_err(|error| failed(format!("no port to listen on: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| failed(error.to_string()))?
            .port();
        let outside = places.scratch.with_file_name(format!(
            "{}.probe",
            places
                .scratch
                .file_name()
                .map_or_else(|| "scratch".into(), |name| name.to_string_lossy())
        ));
        let home = places.home.clone().unwrap_or_default();

        let mut probe = self.command("/bin/bash");
        probe
            .args(["-c", PROBE, "probe"])
            .arg(deny)
            .arg(&home)
            .arg(&outside)
            .arg(port.to_string())
            .current_dir(&places.scratch)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = probe
            .spawn()
            .map_err(|error| failed(format!("{} cannot start: {error}", self.program.display())))?;
        let answer = first_line(&mut child, Duration::from_secs(20));
        let member = match self.members() {
            Ok(members) => members.contains(&c_int::try_from(child.id()).unwrap_or(-1)),
            Err(error) => return Err(failed(error)),
        };
        drop(child.stdin.take());
        let ended = wait(&mut child, Duration::from_secs(10));
        let swept = self.sweep(None);
        let connected = listener.accept().is_ok();
        let wrote = outside.exists();
        if wrote {
            let _ = std::fs::remove_file(&outside);
        }

        let answer = match answer {
            Ok(answer) => answer,
            Err(stderr) => {
                return Err(failed(format!(
                    "the probe gave no answer: {}",
                    stderr.trim()
                )));
            }
        };
        let mut problems = Vec::new();
        if answer != "probe: none" {
            problems.push(format!("the probe said {answer:?}"));
        }
        if connected {
            problems.push("a connection reached 127.0.0.1".to_owned());
        }
        if wrote {
            problems.push("the probe wrote outside the scratch directory".to_owned());
        }
        if !member {
            problems.push("the probe was not found as a process of the sandbox".to_owned());
        }
        if !ended {
            problems.push("the probe did not end".to_owned());
        }
        if let Some(error) = swept.error {
            problems.push(error);
        }
        if swept.left > 0 {
            problems.push(format!("{} processes outlived the sweep", swept.left));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(failed(problems.join("; ")))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterStop {
    Kill,
    Continue,
}

fn after_stop(still_member: bool) -> AfterStop {
    if still_member {
        AfterStop::Kill
    } else {
        AfterStop::Continue
    }
}

impl Drop for Seatbelt {
    /// Nothing of the sandbox outlives the verification, also when it ends early.
    fn drop(&mut self) {
        let _ = self.sweep(None);
    }
}

/// The first line of the output of `child`, or what it wrote to stderr when it gave none in
/// time. Kills its group then.
fn first_line(child: &mut Child, limit: Duration) -> Result<String, String> {
    let (sender, receiver) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = BufReader::new(stdout).read_line(&mut line);
            let _ = sender.send(line);
        });
    }
    match receiver.recv_timeout(limit) {
        Ok(line) if !line.is_empty() => Ok(line.trim_end().to_owned()),
        _ => {
            crate::command::kill_group(child.id());
            let _ = child.kill();
            let _ = child.wait();
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                let _ = pipe.read_to_string(&mut stderr);
            }
            Err(stderr)
        }
    }
}

/// Whether `child` ended within `limit`. Kills it when it did not.
fn wait(child: &mut Child, limit: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if let Ok(Some(_)) = child.try_wait() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    crate::command::kill_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
    false
}

#[cfg(test)]
mod tests;
