use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::ExitStatusExt as _;

use super::*;
use crate::scratch_dir;

/// A directory that is removed at the end of a test.
struct Directory(PathBuf);

impl Directory {
    fn new(label: &str) -> Self {
        let path = scratch_dir(label);
        std::fs::create_dir_all(&path).expect("a directory");
        Self(path.canonicalize().expect("the directory"))
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(&path, text).expect("a file");
        path
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn places() -> Places {
    let scratch = PathBuf::from("/tmp/run/scratch");
    Places {
        workspace: scratch.join("workspace"),
        protected: vec![
            scratch.join("workspace/tests/unit/first.rs"),
            scratch.join("workspace/Cargo.toml"),
        ],
        denied: vec!["/home/me".into(), "/home/me/app".into(), "/tmp".into()],
        home: Some("/home/me".into()),
        given: Some("/home/me/app".into()),
        cargo_home: Some("/home/me/.cargo".into()),
        rustup_home: Some("/home/me/.rustup".into()),
        secrets: vec![
            "/etc/shadow".into(),
            "/home/me/.cargo/credentials.toml".into(),
        ],
        scratch,
    }
}

fn mounts(places: &Places, tool_reads: &[PathBuf]) -> Mounts {
    let system = vec![
        ("/usr".into(), Mount::ReadOnly("/usr".into())),
        ("/etc".into(), Mount::ReadOnly("/etc".into())),
        ("/opt".into(), Mount::ReadOnly("/opt".into())),
        ("/bin".into(), Mount::Link("usr/bin".into())),
    ];
    let canaries = places.canaries();
    Mounts::of(
        places,
        system,
        tool_reads,
        &canaries.join("empty"),
        &canaries.join("marker-0"),
    )
}

/// The options as one line each, such as `--ro-bind /usr /usr`.
fn lines(mounts: &Mounts) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in mounts.arguments() {
        let word = word.into_string().expect("text");
        if word.starts_with("--") {
            lines.push(word);
        } else {
            let line = lines.last_mut().expect("an option comes first");
            line.push(' ');
            line.push_str(&word);
        }
    }
    lines
}

/// The whole list, so a path that is added to the sandbox shows up here.
#[test]
fn the_sandbox_has_only_the_paths_that_are_named() {
    assert_eq!(
        lines(&mounts(&places(), &[])),
        [
            "--symlink usr/bin /bin",
            "--ro-bind /etc /etc",
            "--ro-bind /opt /opt",
            "--ro-bind /usr /usr",
            "--ro-bind /tmp/run/scratch/.containment/empty /etc/shadow",
            "--ro-bind /home/me/.cargo /home/me/.cargo",
            "--ro-bind /home/me/.rustup /home/me/.rustup",
            "--bind /tmp/run/scratch /tmp/run/scratch",
            "--ro-bind /tmp/run/scratch/.containment/empty /home/me/.cargo/credentials.toml",
            "--ro-bind /tmp/run/scratch/.containment /tmp/run/scratch/.containment",
            "--ro-bind /tmp/run/scratch/repository /tmp/run/scratch/repository",
            "--bind /tmp/run/scratch/workspace /tmp/run/scratch/workspace",
            "--ro-bind /tmp/run/scratch/.containment/marker-0 /tmp/run/scratch/.containment/marker-0",
            "--ro-bind /tmp/run/scratch/workspace/Cargo.toml /tmp/run/scratch/workspace/Cargo.toml",
            "--bind /tmp/run/scratch/workspace/tests /tmp/run/scratch/workspace/tests",
            "--bind /tmp/run/scratch/workspace/tests/unit /tmp/run/scratch/workspace/tests/unit",
            "--ro-bind /tmp/run/scratch/workspace/tests/unit/first.rs /tmp/run/scratch/workspace/tests/unit/first.rs",
            "--proc /proc",
            "--dev /dev",
            "--remount-ro /dev",
            "--remount-ro /",
        ]
    );
}

/// The home directory, the temp directory and the given repository are not mounted. When one of
/// them is below a readable directory, an empty directory hides it, and what the verifier needs
/// below it comes back after that.
#[test]
fn a_denied_directory_below_a_readable_one_is_hidden() {
    let mut places = places();
    places.denied = vec!["/opt/me".into(), "/opt/me/app".into()];
    places.cargo_home = Some("/opt/me/.cargo".into());
    let lines = lines(&mounts(&places, &["/opt/me/tools/php/bin".into()]));
    let at = |line: &str| {
        lines
            .iter()
            .position(|other| other == line)
            .unwrap_or_else(|| panic!("no {line} in {lines:?}"))
    };
    assert!(at("--ro-bind /opt /opt") < at("--tmpfs /opt/me"));
    assert!(at("--tmpfs /opt/me") < at("--tmpfs /opt/me/app"));
    assert!(at("--tmpfs /opt/me") < at("--ro-bind /opt/me/.cargo /opt/me/.cargo"));
    let tools = at("--ro-bind /opt/me/tools/php/bin /opt/me/tools/php/bin");
    assert!(at("--tmpfs /opt/me") < tools);
    // Bubblewrap makes the mount points in the empty directory, so it is closed after them.
    assert!(tools < at("--remount-ro /opt/me"));
}

/// A probe looks for an entry of the home directory that no mount explains.
#[test]
fn the_hidden_entry_is_neither_a_mount_nor_above_one() {
    let home = Directory::new("linux-hidden-entry");
    home.write(".cargo/config.toml", "");
    home.write("tools/php/bin/php", "");
    let only = Mounts(BTreeMap::from([
        (home.0.join(".cargo"), Mount::Writable),
        (home.0.join("tools/php/bin"), Mount::Writable),
    ]));
    assert_eq!(only.hidden_entry(Some(&home.0)), None);
    let secret = home.write("secret", "");
    assert_eq!(only.hidden_entry(Some(&home.0)), Some(secret));
    assert_eq!(only.hidden_entry(None), None);
    assert_eq!(only.hidden_entry(Some(Path::new("/"))), None);
}

fn bubblewrap(program: &Path, proc: &Path, token: &str) -> Bubblewrap {
    Bubblewrap {
        program: program.to_path_buf(),
        arguments: vec!["--".into()],
        token: token.to_owned(),
        proc: proc.to_path_buf(),
        home: "/scratch/home".into(),
        tmp: "/scratch/tmp".into(),
        cargo_home: None,
        rustup_home: None,
        tool_dirs: Vec::new(),
        limits: ResourceLimits::default(),
    }
}

/// Only a process with the token in its list of mounts belongs to the sandbox. The memory of its
/// processes is added up, and one that has just ended counts nothing.
#[test]
fn the_members_come_from_the_lists_of_mounts() {
    let proc = Directory::new("linux-members");
    let marked = "30 29 0:1 /s/marker-abc /s/marker-abc ro - ext4 /dev/vda1 rw\n";
    proc.write("999999901/mountinfo", marked);
    proc.write(
        "999999901/status",
        "Name:\tbwrap\nNSpid:\t9 1\nVmRSS:\t     100 kB\n",
    );
    proc.write("999999902/mountinfo", marked);
    proc.write("999999902/status", "Name:\tsh\nState:\tZ (zombie)\n");
    proc.write(
        "999999903/mountinfo",
        "30 29 0:1 / / rw - ext4 /dev/vda1 rw\n",
    );
    proc.write("999999903/status", "VmRSS:\t     999 kB\n");
    proc.write("self/mountinfo", marked);
    proc.write("mountinfo", marked);

    let sandbox = bubblewrap(Path::new(BWRAP), &proc.0, "abc");
    let mut members = sandbox.members().expect("the members");
    members.sort_unstable();
    assert_eq!(members, [999_999_901, 999_999_902]);
    assert_eq!(
        sandbox.resource_usage(),
        Ok(ResourceUsage {
            processes: 2,
            memory_bytes: 100 * 1024
        })
    );
    // The sweep when the value is dropped would look for processes that are not there.
    std::fs::remove_dir_all(&proc.0).expect("remove");
}

/// Without a list of processes nobody knows what is left, and the sweep says so.
#[test]
fn a_sweep_that_cannot_look_says_so() {
    let sandbox = bubblewrap(Path::new(BWRAP), Path::new("/nonexistent/proc"), "abc");
    let swept = sandbox.sweep();
    assert_eq!(swept.left, 0);
    assert!(
        swept
            .error
            .is_some_and(|error| error.starts_with("the processes cannot be listed: "))
    );
}

#[test]
fn the_status_of_a_process_has_its_memory_and_its_ids() {
    assert_eq!(resident_size("VmRSS:\t  12 kB\n"), Some(12 * 1024));
    assert_eq!(resident_size("Name:\tsh\n"), None);
    assert_eq!(resident_size("VmRSS:\tmany kB\n"), None);
    assert!(own_process_ids("NSpid:\t4711\t2\n"));
    assert!(!own_process_ids("NSpid:\t4711\n"));
    assert!(!own_process_ids("Name:\tsh\n"));
}

/// `/bin/sh` starts the command with its arguments as they are, and gives its exit code.
#[test]
fn the_start_script_runs_the_command_or_says_that_it_is_missing() {
    let run = |words: &[&str]| {
        Command::new("/bin/sh")
            .args(["-c", START, "molly"])
            .args(words)
            .output()
            .expect("sh")
    };
    let given = run(&["printf", "%s|", "a b", "$HOME", "-c"]);
    assert_eq!(given.stdout, b"a b|$HOME|-c|");
    assert_eq!(run(&["sh", "-c", "exit 7"]).status.code(), Some(7));

    let missing = run(&["molly-no-such-program", "x"]);
    assert_eq!(missing.status.code(), Some(71));
    assert_eq!(
        String::from_utf8_lossy(&missing.stderr),
        "sandbox-exec: molly-no-such-program is not a program in the sandbox\n"
    );
}

/// The kernel stops a file that grows above the ceiling. The numbers of the two limits are the
/// same on macOS, so this runs there too.
#[test]
fn a_command_gets_the_file_size_limit() {
    let directory = Directory::new("linux-limits");
    let mut sandbox = bubblewrap(Path::new(BWRAP), &directory.0, "abc");
    sandbox.limits.file_bytes = 1024;
    let mut command = Command::new("/bin/dd");
    command
        .args(["if=/dev/zero", "of=large", "bs=4096", "count=2"])
        .current_dir(&directory.0)
        .stderr(Stdio::null());
    sandbox.apply_resource_limits(&mut command);
    let status = command.status().expect("dd");
    assert!(!status.success());
    // SIGXFSZ, or an error of dd after the 1,024 bytes that still fit.
    assert!(matches!(status.signal(), None | Some(25)), "{status:?}");
    let size = std::fs::metadata(directory.0.join("large")).map_or(0, |file| file.len());
    assert!(size <= 1024, "{size}");
}

/// A program that runs the command without a sandbox does not get past the self-test, and the
/// reason names what worked. The probe runs outside any sandbox here, in directories of this test.
#[test]
fn a_program_that_is_no_sandbox_fails_the_self_test() {
    let root = Directory::new("linux-fake-bwrap");
    let program = root.write(
        "bwrap",
        "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
    );
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let protected = root.write("scratch/workspace/tests/first.rs", "test\n");
    root.write("given/README", "a project\n");
    root.write("proc/version", "");

    let result = Bubblewrap::start(
        &program,
        &root.0.join("proc"),
        &root.0.join("scratch"),
        &root.0.join("given"),
        &root.0.join("scratch/workspace"),
        std::slice::from_ref(&protected),
        &crate::Tools {
            path: Vec::new(),
            reads: Vec::new(),
        },
        ResourceLimits::default(),
    );

    let error = result.err().expect("the self-test fails");
    assert!(
        error.starts_with("the self-test of the sandbox failed: "),
        "{error}"
    );
    for found in [
        "connected",
        "wrote-outside",
        "wrote-repository",
        "wrote-protected",
        "read-canary",
        "read-given",
        "a connection reached 127.0.0.1",
        "the probe wrote outside the scratch directory",
        "the probe was not found as a process of the sandbox",
    ] {
        assert!(error.contains(found), "no {found:?} in {error}");
    }
    assert_eq!(std::fs::read(protected).expect("the file"), b"test\n");
    // The canary and what the probe wrote are gone.
    let beside: Vec<_> = std::fs::read_dir(&root.0)
        .expect("the directory")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("scratch."))
        .collect();
    assert_eq!(beside, Vec::<String>::new());
}

#[test]
fn a_missing_program_says_what_to_install() {
    let root = Directory::new("linux-no-bwrap");
    let error = Bubblewrap::start(
        Path::new("/nonexistent/bwrap"),
        Path::new("/proc"),
        &root.0,
        &root.0,
        &root.0,
        &[],
        &crate::Tools {
            path: Vec::new(),
            reads: Vec::new(),
        },
        ResourceLimits::default(),
    )
    .err();
    assert_eq!(
        error.as_deref(),
        Some("/nonexistent/bwrap is not there (install Bubblewrap 0.8.0 or later)")
    );
}

/// Each process gets the namespaces, and the command comes after everything else.
#[test]
fn the_command_comes_after_the_options() {
    let sandbox = bubblewrap(Path::new(BWRAP), Path::new("/nonexistent/proc"), "abc");
    let command = sandbox.command("cargo");
    assert_eq!(command.get_program(), BWRAP);
    assert_eq!(command.get_args().last(), Some("cargo".as_ref()));
    assert_eq!(sandbox.other_program(), None);
    for option in [
        "--unshare-user",
        "--disable-userns",
        "--unshare-pid",
        "--unshare-net",
        "--die-with-parent",
        "--new-session",
    ] {
        assert!(OPTIONS.contains(&option), "{option}");
    }
}

/// The largest number of protected files in one directory that leaves room for a command, and one
/// more than that.
#[test]
fn the_arguments_stay_below_the_limit_of_bubblewrap() {
    let with = |files: usize| {
        let mut places = places();
        places.protected = (0..files)
            .map(|file| places.workspace.join(format!("tests/{file}.rs")))
            .collect();
        arguments(&mounts(&places, &[]), files)
    };
    let one = with(1).expect("one file fits").len();
    let most = 1 + (MAX_ARGUMENTS - COMMAND_WORDS - one) / 3;
    // The verdict says "about 2600".
    assert!((2600..2700).contains(&most), "{most}");
    let fits = with(most).expect("the most files fit").len();
    assert_eq!(fits, one + 3 * (most - 1));
    assert!(fits + COMMAND_WORDS <= MAX_ARGUMENTS);

    let error = with(most + 1).expect_err("one more does not fit");
    let count = fits + 3;
    assert_eq!(
        error,
        format!(
            "too many protected files for the sandbox: {} of them and the directories above them make {count} arguments for Bubblewrap, and 8000 is the most (its limit is 9000, and 1000 are kept for the command)",
            most + 1
        )
    );
}

/// The reason names the limit, and nothing starts, not even the self-test.
#[test]
fn too_many_protected_files_stop_before_the_self_test() {
    let root = Directory::new("linux-many-protected");
    let started = root.0.join("started");
    let program = root.write("bwrap", &format!("#!/bin/sh\n: >'{}'\n", started.display()));
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let protected: Vec<PathBuf> = (0..3000)
        .map(|file| root.write(&format!("scratch/workspace/tests/{file}.rs"), ""))
        .collect();

    let error = Bubblewrap::start(
        &program,
        &root.0.join("proc"),
        &root.0.join("scratch"),
        &root.0.join("given"),
        &root.0.join("scratch/workspace"),
        &protected,
        &crate::Tools {
            path: Vec::new(),
            reads: Vec::new(),
        },
        ResourceLimits::default(),
    )
    .err()
    .expect("no room");

    assert!(
        error.starts_with("too many protected files for the sandbox: 3000 of them "),
        "{error}"
    );
    assert!(error.contains("its limit is 9000"), "{error}");
    assert!(!started.exists());
}

/// The verdict names every path of the machine that commands can read.
#[test]
fn the_verdict_names_the_readable_paths() {
    let open = super::super::BUBBLEWRAP.open;
    let reads = open
        .iter()
        .find_map(|line| line.strip_prefix("reads of "))
        .expect("a line about reads");
    let named: Vec<&str> = reads.split([',', ' ']).collect();
    for path in SYSTEM {
        assert!(named.contains(&path), "no {path} in {reads:?}");
    }
    assert!(reads.contains("CARGO_HOME"));
    assert!(reads.contains("RUSTUP_HOME"));
    assert!(reads.contains("the tool directories"));
}
