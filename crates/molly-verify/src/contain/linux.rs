//! The Bubblewrap sandbox of one verification, the self-test that shows that it holds, and the
//! sweep that checks that no process of it is left.
//!
//! Each command starts as `/usr/bin/bwrap <options> -- /bin/sh -c <START> molly <command>`.
//! Bubblewrap gives the command user, mount, PID, network, IPC and UTS namespaces of its own. The
//! file system of the sandbox starts empty, and only the paths in [`Mounts`] are put into it, at
//! the place that they have outside. So a path that nobody thought of is not there, and is not
//! readable by accident. No process can leave: the sandbox has no capabilities, no new privileges
//! and no further user namespaces, and the kernel kills every process of a PID namespace when its
//! first process ends.
//!
//! The verifier does not make the namespaces itself. That takes a second `fork` between `fork` and
//! `exec`, and the verifier has threads.
//!
//! Tests on every system compile this file, so that the list of mounts and the reading of `/proc`
//! are tested without Linux. Only Linux runs commands with it.
#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::{OsString, c_int};
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::net::TcpListener;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{ResourceLimits, ResourceUsage, Swept};

/// Where distributions install the program.
pub(crate) const BWRAP: &str = "/usr/bin/bwrap";

/// The system paths that commands may read, when they are there. Everything else has to be named
/// by the verifier: the scratch directory, `CARGO_HOME`, `RUSTUP_HOME` and the tool directories.
const SYSTEM: [&str; 11] = [
    "/bin",
    "/etc",
    "/gnu/store",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/nix/store",
    "/opt",
    "/sbin",
    "/usr",
];

/// Files below the system paths that are secret when the verifier runs as root.
const SYSTEM_SECRETS: [&str; 4] = [
    "/etc/shadow",
    "/etc/shadow-",
    "/etc/gshadow",
    "/etc/gshadow-",
];

/// The options that are the same for each command. `--disable-userns` needs Bubblewrap 0.8.0. An
/// older one refuses it, and so does one with the setuid bit, and then the self-test fails.
const OPTIONS: [&str; 11] = [
    "--unshare-user",
    "--disable-userns",
    "--unshare-pid",
    "--unshare-net",
    "--unshare-ipc",
    "--unshare-uts",
    "--unshare-cgroup-try",
    "--die-with-parent",
    "--new-session",
    "--cap-drop",
    "ALL",
];

/// The most arguments that Bubblewrap takes, `MAX_ARGS` in its source. It counts the words of the
/// command too, and options that it reads from a file with `--args`.
const MAX_ARGUMENTS: usize = 9000;

/// How many of them are kept for the program and the words of a command.
const COMMAND_WORDS: usize = 1000;

/// Starts the command, or says that it is not there. `run_command` reads this message and the exit
/// code 71 as those of `sandbox-exec`, which has the same answer for a missing program. Bubblewrap
/// itself exits 1 then, and that looks like a test that failed.
const START: &str = r#"command -v "$1" >/dev/null 2>&1 || {
  echo "sandbox-exec: $1 is not a program in the sandbox" >&2
  exit 71
}
exec "$@"
"#;

/// How long the sweep waits for the kernel to end the processes of the sandbox.
const SWEEP: Duration = Duration::from_secs(10);

/// How many rounds in a row must find no process.
const QUIET: u32 = 3;

/// How the record of a command names its environment in the sandbox.
pub(crate) const ENVIRONMENT: &str = "cleared; allowlist PATH USER LOGNAME LANG LC_ALL RUSTUP_TOOLCHAIN, plus HOME and TMPDIR (empty directories in the scratch directory) CARGO_HOME RUSTUP_HOME (as the verifier has them) CARGO_TARGET_DIR CARGO_TERM_COLOR CARGO_NET_OFFLINE";

const SIGKILL: c_int = 9;
/// The same numbers on every architecture that Rust supports on Linux.
const RLIMIT_CPU: c_int = 0;
const RLIMIT_FSIZE: c_int = 1;

/// `struct rlimit` of a 64-bit Linux. [`Bubblewrap::start`] refuses any other.
#[repr(C)]
struct ResourceLimit {
    current: u64,
    maximum: u64,
}

unsafe extern "C" {
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn setrlimit(resource: c_int, limit: *const ResourceLimit) -> c_int;
}

/// What is at a path of the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Mount {
    /// An empty directory. It hides a directory below one that is readable.
    Hidden,
    /// A symbolic link with this text, such as `/bin` on most distributions.
    Link(PathBuf),
    /// This file or directory of the machine, without writes.
    ReadOnly(PathBuf),
    /// The file or directory that has the same path outside.
    Writable,
}

/// What the sandbox is made for, with every link resolved.
struct Places {
    scratch: PathBuf,
    workspace: PathBuf,
    protected: Vec<PathBuf>,
    /// The home directory, the temp directory of the verifier and the given repository.
    denied: Vec<PathBuf>,
    home: Option<PathBuf>,
    given: Option<PathBuf>,
    cargo_home: Option<PathBuf>,
    rustup_home: Option<PathBuf>,
    /// Files that stay hidden below a readable directory.
    secrets: Vec<PathBuf>,
}

/// The paths of the sandbox. A path that is not here, or below one that is, does not exist there.
struct Mounts(BTreeMap<PathBuf, Mount>);

/// The sandbox of one verification.
pub(crate) struct Bubblewrap {
    program: PathBuf,
    /// Everything between the program and the command.
    arguments: Vec<OsString>,
    /// 32 random hex digits. They are in the name of a file that is a mount of its own in this
    /// sandbox, so they are in the list of mounts of each of its processes and of no other one.
    token: String,
    /// `/proc`, or a directory like it in a test.
    proc: PathBuf,
    home: PathBuf,
    tmp: PathBuf,
    cargo_home: Option<PathBuf>,
    rustup_home: Option<PathBuf>,
    /// `verifier.path_dirs`, checked: readable and first on `PATH`.
    tool_dirs: Vec<PathBuf>,
    limits: ResourceLimits,
}

/// `path` with every link and `..` resolved. `None` when it is not there.
fn real(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

impl Places {
    fn of(
        scratch: &Path,
        given: &Path,
        workspace: &Path,
        protected: &[PathBuf],
    ) -> Result<Self, String> {
        let scratch = real(scratch)
            .ok_or_else(|| "the scratch directory of the verifier is not there".to_owned())?;
        let workspace = real(workspace)
            .ok_or_else(|| "the workspace of the verifier is not there".to_owned())?;
        let mut files = Vec::new();
        for path in protected {
            let file = real(path)
                .ok_or_else(|| format!("the protected file {} is not there", path.display()))?;
            if !file.starts_with(&workspace) {
                return Err(format!(
                    "the protected file {} is outside the workspace",
                    file.display()
                ));
            }
            files.push(file);
        }

        let home = std::env::var_os("HOME").and_then(|home| real(Path::new(&home)));
        let tool_home = |variable: &str, default: &str| {
            std::env::var_os(variable)
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|home| home.join(default)))
                .and_then(|path| real(&path))
        };
        let cargo_home = tool_home("CARGO_HOME", ".cargo");
        let rustup_home = tool_home("RUSTUP_HOME", ".rustup");
        let given = real(given);
        let mut denied: Vec<PathBuf> = home.iter().chain(&given).cloned().collect();
        denied.extend(real(&std::env::temp_dir()));
        denied.retain(|path| path.parent().is_some());

        let mut secrets: Vec<PathBuf> = SYSTEM_SECRETS.iter().map(PathBuf::from).collect();
        if let Some(cargo) = &cargo_home {
            secrets.push(cargo.join("credentials"));
            secrets.push(cargo.join("credentials.toml"));
        }
        let secrets = secrets.iter().filter_map(|path| real(path)).collect();

        Ok(Self {
            scratch,
            workspace,
            protected: files,
            denied,
            home,
            given,
            cargo_home,
            rustup_home,
            secrets,
        })
    }

    fn canaries(&self) -> PathBuf {
        self.scratch.join(".containment")
    }

    fn repository(&self) -> PathBuf {
        self.scratch.join("repository")
    }
}

/// The system paths of this machine: a link stays a link, and a directory can be read.
fn system() -> Vec<(PathBuf, Mount)> {
    SYSTEM
        .iter()
        .map(PathBuf::from)
        .filter_map(|path| {
            if let Ok(target) = std::fs::read_link(&path) {
                Some((path, Mount::Link(target)))
            } else {
                path.is_dir()
                    .then(|| (path.clone(), Mount::ReadOnly(path.clone())))
            }
        })
        .collect()
}

impl Mounts {
    /// `empty` is an empty file that takes the place of each secret, and `marker` the file with
    /// the token in its name. Where two rules name the same path, the later one wins.
    fn of(
        places: &Places,
        system: Vec<(PathBuf, Mount)>,
        tool_reads: &[PathBuf],
        empty: &Path,
        marker: &Path,
    ) -> Self {
        let mut mounts: BTreeMap<PathBuf, Mount> = system.into_iter().collect();
        let readable: Vec<PathBuf> = places
            .cargo_home
            .iter()
            .chain(&places.rustup_home)
            .chain(tool_reads)
            .cloned()
            .collect();
        let roots: Vec<PathBuf> = mounts
            .iter()
            .filter(|(_, mount)| matches!(mount, Mount::ReadOnly(_)))
            .map(|(path, _)| path.clone())
            .chain(readable.iter().cloned())
            .collect();
        let below_a_root = |path: &Path| roots.iter().any(|root| path.starts_with(root));

        for path in &places.denied {
            if below_a_root(path) {
                mounts.insert(path.clone(), Mount::Hidden);
            }
        }
        for path in readable {
            mounts.insert(path.clone(), Mount::ReadOnly(path));
        }
        for path in &places.secrets {
            if below_a_root(path) {
                mounts.insert(path.clone(), Mount::ReadOnly(empty.to_path_buf()));
            }
        }
        mounts.insert(places.scratch.clone(), Mount::Writable);
        // After a command, the verifier runs Git in `repository`, outside the sandbox.
        for path in [places.repository(), places.canaries(), marker.to_path_buf()] {
            mounts.insert(path.clone(), Mount::ReadOnly(path));
        }
        // Nobody can rename or remove a mount point. So each directory above a protected file is
        // one, and the file cannot be swapped by renaming a directory.
        for file in &places.protected {
            for directory in file
                .ancestors()
                .skip(1)
                .take_while(|directory| directory.starts_with(&places.workspace))
            {
                mounts.insert(directory.to_path_buf(), Mount::Writable);
            }
        }
        for file in &places.protected {
            mounts.insert(file.clone(), Mount::ReadOnly(file.clone()));
        }
        Self(mounts)
    }

    /// The options for Bubblewrap. It mounts in the order of the options, so a directory comes
    /// before what is below it.
    fn arguments(&self) -> Vec<OsString> {
        let mut paths: Vec<(&PathBuf, &Mount)> = self.0.iter().collect();
        paths.sort_by_key(|(path, _)| path.components().count());
        let mut arguments = Vec::new();
        let mut add = |option: &str, paths: &[&Path]| {
            arguments.push(OsString::from(option));
            arguments.extend(paths.iter().map(|path| path.as_os_str().to_owned()));
        };
        for (path, mount) in &paths {
            match mount {
                Mount::Hidden => add("--tmpfs", &[path]),
                Mount::Link(target) => add("--symlink", &[target, path]),
                Mount::ReadOnly(source) => add("--ro-bind", &[source, path]),
                Mount::Writable => add("--bind", &[path, path]),
            }
        }
        add("--proc", &[Path::new("/proc")]);
        add("--dev", &[Path::new("/dev")]);
        // Last, because Bubblewrap makes the mount points in these directories.
        for (path, mount) in &paths {
            if **mount == Mount::Hidden {
                add("--remount-ro", &[path]);
            }
        }
        add("--remount-ro", &[Path::new("/dev")]);
        add("--remount-ro", &[Path::new("/")]);
        arguments
    }

    /// An entry of `directory` that must not be in the sandbox: neither a mount nor above one.
    fn hidden_entry(&self, directory: Option<&Path>) -> Option<PathBuf> {
        let directory = directory.filter(|directory| directory.parent().is_some())?;
        let entries = std::fs::read_dir(directory).ok()?;
        entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .find(|entry| !self.0.keys().any(|path| path.starts_with(entry)))
    }
}

/// Everything between the program and the command. An error when Bubblewrap would refuse it for
/// its length: each protected file and each directory above one takes three arguments.
fn arguments(mounts: &Mounts, protected: usize) -> Result<Vec<OsString>, String> {
    let mut arguments: Vec<OsString> = OPTIONS.iter().map(OsString::from).collect();
    arguments.extend(mounts.arguments());
    arguments.extend(["--", "/bin/sh", "-c", START, "molly"].map(OsString::from));
    let (count, room) = (arguments.len(), MAX_ARGUMENTS - COMMAND_WORDS);
    if count > room {
        return Err(format!(
            "too many protected files for the sandbox: {protected} of them and the directories above them make {count} arguments for Bubblewrap, and {room} is the most (its limit is {MAX_ARGUMENTS}, and {COMMAND_WORDS} are kept for the command)"
        ));
    }
    Ok(arguments)
}

/// 32 random hex digits.
fn random() -> Result<String, String> {
    let mut bytes = [0_u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| format!("no random number: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// What the probe tries, as a script for `/bin/bash`. Its arguments are a port on 127.0.0.1 that
/// the verifier listens on, a file outside the scratch directory, the repository of the verifier,
/// a protected file, a file beside the scratch directory that is there outside the sandbox, an
/// entry of the home directory, an entry of the given repository, and a credentials file. The last
/// three and the protected file can be empty. It names everything that worked, leaves a process
/// behind, waits until the verifier closes its input, and ends.
const PROBE: &str = r#"found=""
(exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null && found="$found connected"
(: >"$2") 2>/dev/null && found="$found wrote-outside"
(: >"$3/.probe") 2>/dev/null && found="$found wrote-repository"
if [ -n "$4" ]; then (: >>"$4") 2>/dev/null && found="$found wrote-protected"; fi
[ -e "$5" ] && found="$found read-canary"
if [ -n "$6" ]; then [ -e "$6" ] && found="$found read-home"; fi
if [ -n "$7" ]; then [ -e "$7" ] && found="$found read-given"; fi
if [ -n "$8" ]; then [ -s "$8" ] && found="$found read-credentials"; fi
unshare --user true 2>/dev/null && found="$found nested-namespace"
sleep 300 </dev/null >/dev/null 2>&1 &
echo "probe:${found:- none}"
read -r _ || true
"#;

impl Bubblewrap {
    /// Write the canaries into `scratch`, choose the mounts, and run the self-test. `proc` is
    /// `/proc`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start(
        program: &Path,
        proc: &Path,
        scratch: &Path,
        given: &Path,
        workspace: &Path,
        protected: &[PathBuf],
        tools: &crate::Tools,
        limits: ResourceLimits,
    ) -> Result<Self, String> {
        if !cfg!(target_pointer_width = "64") {
            return Err("the sandbox needs a 64-bit system".to_owned());
        }
        if !program.is_file() {
            return Err(format!(
                "{} is not there (install Bubblewrap 0.8.0 or later)",
                program.display()
            ));
        }
        let places = Places::of(scratch, given, workspace, protected)?;
        let token = random()?;
        let canaries = places.canaries();
        let empty = canaries.join("empty");
        let marker = canaries.join(format!("marker-{token}"));
        let home = places.scratch.join("home");
        let tmp = places.scratch.join("tmp");
        for directory in [&canaries, &places.repository(), &home, &tmp] {
            std::fs::create_dir_all(directory).map_err(|error| format!("io: {error}"))?;
        }
        for file in [&empty, &marker] {
            std::fs::write(file, "").map_err(|error| format!("io: {error}"))?;
        }

        let mounts = Mounts::of(&places, system(), &tools.reads, &empty, &marker);
        let arguments = arguments(&mounts, places.protected.len())?;
        let bubblewrap = Self {
            program: program.to_path_buf(),
            arguments,
            token,
            proc: proc.to_path_buf(),
            home,
            tmp,
            cargo_home: places.cargo_home.clone(),
            rustup_home: places.rustup_home.clone(),
            tool_dirs: tools.path.clone(),
            limits,
        };
        bubblewrap.self_test(&places, &mounts)?;
        Ok(bubblewrap)
    }

    /// The process of `program` in the sandbox. Its arguments come after this.
    pub(crate) fn command(&self, program: &str) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.arguments).arg(program);
        command
    }

    /// Set limits after `fork` and before `exec`. Bubblewrap and every process in the sandbox
    /// inherit them.
    pub(crate) fn apply_resource_limits(&self, command: &mut Command) {
        let cpu = ResourceLimit {
            current: self.limits.cpu_seconds,
            maximum: self.limits.cpu_seconds.saturating_add(1),
        };
        let file = ResourceLimit {
            current: self.limits.file_bytes,
            maximum: self.limits.file_bytes,
        };
        // SAFETY: the closure calls only setrlimit, which is async-signal-safe and does not
        // allocate. It reads two structures that the closure owns.
        unsafe {
            command.pre_exec(move || {
                if setrlimit(RLIMIT_CPU, &raw const cpu) != 0
                    || setrlimit(RLIMIT_FSIZE, &raw const file) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    pub(crate) fn limits(&self) -> ResourceLimits {
        self.limits
    }

    /// The first process of the sandbox is one of Bubblewrap, and it counts too.
    pub(crate) fn resource_usage(&self) -> Result<ResourceUsage, String> {
        let members = self.members()?;
        let memory_bytes = members
            .iter()
            .filter_map(|pid| resident_size(&self.status(*pid)?))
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

    /// The program that applies the sandbox, when it is not `/usr/bin/bwrap`.
    pub(crate) fn other_program(&self) -> Option<String> {
        (self.program != Path::new(BWRAP)).then(|| self.program.display().to_string())
    }

    /// Whether `pid` is a process of this sandbox. A process that has ended has no list of mounts,
    /// and the list of another user's process cannot be read.
    fn holds(&self, pid: c_int) -> bool {
        std::fs::read(self.proc.join(pid.to_string()).join("mountinfo"))
            .is_ok_and(|mounts| contains(&mounts, self.token.as_bytes()))
    }

    fn status(&self, pid: c_int) -> Option<String> {
        std::fs::read_to_string(self.proc.join(pid.to_string()).join("status")).ok()
    }

    fn members(&self) -> Result<Vec<c_int>, String> {
        let failed = |error: io::Error| format!("the processes cannot be listed: {error}");
        let mut members = Vec::new();
        for entry in std::fs::read_dir(&self.proc).map_err(failed)? {
            let name = entry.map_err(failed)?.file_name();
            let pid = name.to_str().and_then(|name| name.parse::<c_int>().ok());
            if let Some(pid) = pid.filter(|pid| *pid > 0 && self.holds(*pid)) {
                members.push(pid);
            }
        }
        Ok(members)
    }

    /// Wait until no process of this sandbox is left, and kill the ones that are still there. The
    /// kernel ends all of them when the first process of the sandbox ends, so a process that this
    /// finds after a command is one that is ending. It says nothing about the candidate, and only
    /// `left` counts.
    pub(crate) fn sweep(&self) -> Swept {
        let started = Instant::now();
        let mut quiet = 0;
        loop {
            let members = match self.members() {
                Ok(members) => members,
                Err(error) => {
                    return Swept {
                        error: Some(error),
                        ..Swept::default()
                    };
                }
            };
            quiet = if members.is_empty() { quiet + 1 } else { 0 };
            if quiet >= QUIET {
                return Swept::default();
            }
            if started.elapsed() >= SWEEP {
                return Swept {
                    left: members.len(),
                    ..Swept::default()
                };
            }
            for pid in members {
                // Ask again: the id of a process that ended meanwhile can be another one's.
                if self.holds(pid) {
                    // SAFETY: kill takes two numbers and touches no memory of this process. `pid`
                    // is above 0, so it names one process and no group.
                    let _ = unsafe { kill(pid, SIGKILL) };
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Show that the sandbox holds before any code of the candidate runs. A probe in it tries what
    /// [`PROBE`] says, and each attempt has to fail. While it waits, its processes have to be
    /// found, in a PID namespace of their own. After it, none may be left.
    fn self_test(&self, places: &Places, mounts: &Mounts) -> Result<(), String> {
        let failed = |what: String| format!("the self-test of the sandbox failed: {what}");
        let listener = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.set_nonblocking(true).map(|()| listener))
            .map_err(|error| failed(format!("no port to listen on: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| failed(error.to_string()))?
            .port();
        let beside = |end: &str| {
            let name = places.scratch.file_name().unwrap_or_default();
            let mut name = name.to_owned();
            name.push(format!(".{end}-{}", self.token));
            places.scratch.with_file_name(name)
        };
        let (outside, canary) = (beside("probe"), beside("canary"));
        std::fs::write(&canary, "canary\n").map_err(|error| failed(format!("io: {error}")))?;
        let or_empty = |path: Option<PathBuf>| path.unwrap_or_default();
        let credentials = places.secrets.iter().find(|path| {
            std::fs::read(path).is_ok_and(|bytes| !bytes.is_empty()) && mounts.0.contains_key(*path)
        });

        let mut probe = self.command("/bin/bash");
        probe
            .args(["-c", PROBE, "probe"])
            .arg(port.to_string())
            .arg(&outside)
            .arg(places.repository())
            .arg(or_empty(places.protected.first().cloned()))
            .arg(&canary)
            .arg(or_empty(mounts.hidden_entry(places.home.as_deref())))
            .arg(or_empty(mounts.hidden_entry(places.given.as_deref())))
            .arg(or_empty(credentials.cloned()))
            .current_dir(&places.scratch)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let ran = probe.spawn().map(|mut child| {
            let answer = first_line(&mut child, Duration::from_secs(20));
            let members = self.members();
            let namespaced = members.as_ref().ok().map(|members| {
                members
                    .iter()
                    .filter_map(|pid| self.status(*pid))
                    .all(|status| own_process_ids(&status))
            });
            drop(child.stdin.take());
            let ended = wait(&mut child, Duration::from_secs(10));
            crate::command::kill_group(child.id());
            (answer, members, namespaced, ended)
        });
        let swept = self.sweep();
        let connected = listener.accept().is_ok();
        let wrote = outside.exists();
        let _ = std::fs::remove_file(&outside);
        let _ = std::fs::remove_file(&canary);

        let (answer, members, namespaced, ended) = ran
            .map_err(|error| failed(format!("{} cannot start: {error}", self.program.display())))?;
        let answer = answer
            .map_err(|stderr| failed(format!("the probe gave no answer: {}", stderr.trim())))?;
        let members = members.map_err(failed)?;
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
        if members.is_empty() {
            problems.push("the probe was not found as a process of the sandbox".to_owned());
        }
        if namespaced.is_some_and(|namespaced| !namespaced) {
            problems.push("the probe shares the process ids of this machine".to_owned());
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

impl Drop for Bubblewrap {
    /// Nothing of the sandbox outlives the verification, also when it ends early.
    fn drop(&mut self) {
        let _ = self.sweep();
    }
}

fn contains(text: &[u8], part: &[u8]) -> bool {
    text.windows(part.len()).any(|window| window == part)
}

/// The resident bytes in a `/proc/<pid>/status`. A process that has ended has no such line.
fn resident_size(status: &str) -> Option<u64> {
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    let kilobytes: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kilobytes.checked_mul(1024)
}

/// Whether a `/proc/<pid>/status` gives the process a second id, the one in a PID namespace below
/// the one of this process.
fn own_process_ids(status: &str) -> bool {
    status
        .lines()
        .find_map(|line| line.strip_prefix("NSpid:"))
        .is_some_and(|ids| ids.split_whitespace().count() > 1)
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
