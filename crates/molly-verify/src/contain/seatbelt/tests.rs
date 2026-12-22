use std::os::unix::fs::PermissionsExt as _;

use super::*;

/// A scratch directory and a repository beside it. Both are removed at the end of a test.
struct Place(PathBuf);

impl Place {
    fn new(label: &str) -> Self {
        let place = Self(crate::scratch_dir(label));
        std::fs::create_dir_all(place.scratch()).expect("the scratch directory");
        std::fs::create_dir_all(place.0.join("repo")).expect("the repository");
        place
    }

    fn scratch(&self) -> PathBuf {
        self.0.join("scratch")
    }

    fn start(&self, program: &Path) -> Result<Seatbelt, String> {
        self.start_with(program, &[])
    }

    fn start_with(&self, program: &Path, protected: &[PathBuf]) -> Result<Seatbelt, String> {
        Seatbelt::start(
            program,
            &self.scratch(),
            &self.0.join("repo"),
            &self.scratch(),
            protected,
            &crate::Tools::default(),
            ResourceLimits::default(),
        )
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Later rules win, so the order is what the profile means.
#[test]
fn the_canary_comes_last_and_writes_are_denied_before_the_scratch_is_allowed() {
    let text = profile(2, 1, 3, 2, 1, 2);
    let at = |rule: &str| {
        text.find(rule)
            .unwrap_or_else(|| panic!("{rule} in {text}"))
    };
    assert!(
        at("(deny file-read* (subpath (param \"DENIED_0\")) (subpath (param \"DENIED_1\")))")
            < at("(allow file-read* (subpath (param \"READABLE_0\")))")
    );
    assert!(at("(deny file-write*)\n") < at("(allow file-write* (subpath (param \"SCRATCH\"))"));
    assert!(
        at("(allow file-write* (subpath (param \"SCRATCH\"))")
            < at(
                "(deny file-write* (literal (param \"SCRATCH\")) (subpath (param \"REPOSITORY\"))"
            )
    );
    assert!(
        at("(allow file-read* (subpath (param \"READABLE_0\")))")
            < at("(deny file-read* (literal (param \"CREDENTIAL_0\"))")
    );
    assert!(
        at("(allow file-write* (subpath (param \"SCRATCH\"))")
            < at("(deny file-write* (literal (param \"PROTECTED_0\"))")
    );
    assert!(text.ends_with("(deny file-link (literal (param \"PROTECTED_0\")))\n(deny file-clone (literal (param \"PROTECTED_0\")))\n"));
    for rule in ["(deny network*)", "(deny mach-lookup)", "(deny signal)"] {
        assert!(text.contains(rule), "{rule}");
    }
}

/// A rule without a filter would hold for every path.
#[test]
fn an_empty_list_gives_no_rule() {
    let text = profile(0, 0, 0, 0, 0, 0);
    assert!(!text.contains("(allow file-read*"), "{text}");
    assert!(!text.contains("(allow file-read-metadata"), "{text}");
    assert!(!text.contains("(deny file-read*)"), "{text}");
}

#[test]
fn a_stopped_pid_that_is_no_longer_a_member_is_continued() {
    assert_eq!(after_stop(true), AfterStop::Kill);
    assert_eq!(after_stop(false), AfterStop::Continue);
}

#[test]
fn protected_files_and_their_parent_entries_cannot_be_changed() {
    let place = Place::new("seatbelt-protected");
    let tests = place.scratch().join("workspace/tests");
    std::fs::create_dir_all(&tests).expect("the tests directory");
    let protected = tests.join("first.rs");
    let replacement = place.scratch().join("workspace/replacement");
    std::fs::write(&protected, "keep\n").expect("the protected file");
    std::fs::write(&replacement, "replacement\n").expect("the replacement");
    let seatbelt = place
        .start_with(Path::new(SANDBOX_EXEC), std::slice::from_ref(&protected))
        .expect("the self-test passes");
    let script = r#"
worked=""
(echo changed >"$1") 2>/dev/null && worked="$worked write"
(: >"$1") 2>/dev/null && worked="$worked truncate"
unlink "$1" 2>/dev/null && worked="$worked unlink"
mv "$2" "$1" 2>/dev/null && worked="$worked replace"
mv "$3" "$3-old" 2>/dev/null && worked="$worked parent"
ln "$1" "$4" 2>/dev/null && echo changed >"$4" 2>/dev/null && worked="$worked link"
cp -c "$2" "$1" 2>/dev/null && worked="$worked clone"
touch -t 202001010000 "$1" 2>/dev/null && worked="$worked time"
chmod 600 "$1" 2>/dev/null && worked="$worked mode"
chflags uchg "$1" 2>/dev/null && worked="$worked flags"
xattr -w user.probe x "$1" 2>/dev/null && worked="$worked xattr"
echo new >"$3/new.rs" && worked="$worked new"
echo "${worked:-none}"
"#;
    let mut command = seatbelt.command("/bin/sh");
    let output = command
        .args(["-c", script, "probe"])
        .arg(&protected)
        .arg(&replacement)
        .arg(&tests)
        .arg(place.scratch().join("workspace/hard-link"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("the probe runs");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), " new\n");
    assert_eq!(
        std::fs::read_to_string(&protected).expect("protected"),
        "keep\n"
    );
    assert_eq!(
        std::fs::read_to_string(tests.join("new.rs")).expect("new"),
        "new\n"
    );
    assert!(!place.scratch().join("workspace/hard-link").exists());
}

const CREDENTIAL_CHILD: &str = "MOLLY_CREDENTIAL_CONTAINMENT_CHILD";

#[test]
fn cargo_credentials_are_hidden_but_registry_files_stay_readable() {
    let place = Place::new("seatbelt-cargo-home");
    let cargo = place.0.join("cargo-home");
    std::fs::create_dir_all(cargo.join("registry/cache")).expect("the registry cache");
    std::fs::write(cargo.join("credentials.toml"), "secret\n").expect("credentials");
    std::fs::write(cargo.join("registry/cache/entry"), "crate\n").expect("registry file");

    let output = Command::new(std::env::current_exe().expect("the test program"))
        .args([
            "--exact",
            "contain::seatbelt::tests::cargo_credentials_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CREDENTIAL_CHILD, "1")
        .env("CARGO_HOME", &cargo)
        .output()
        .expect("the child test");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("CARGO_READS:registry\n"), "{stdout}");
    assert!(!stdout.contains("CARGO_READS:credential"), "{stdout}");
}

#[test]
#[ignore = "runs only in the child process that supplies a temporary CARGO_HOME"]
fn cargo_credentials_child() {
    if std::env::var_os(CREDENTIAL_CHILD).is_none() {
        return;
    }
    let place = Place::new("seatbelt-cargo-child");
    let cargo = PathBuf::from(std::env::var_os("CARGO_HOME").expect("CARGO_HOME"));
    let seatbelt = place
        .start(Path::new(SANDBOX_EXEC))
        .expect("the self-test passes");
    let mut command = seatbelt.command("/bin/sh");
    let output = command
        .args([
            "-c",
            "cat \"$1\" >/dev/null 2>&1 && echo credential; cat \"$2\" >/dev/null 2>&1 && echo registry",
            "probe",
        ])
        .arg(cargo.join("credentials.toml"))
        .arg(cargo.join("registry/cache/entry"))
        .env_clear()
        .envs(seatbelt.environment())
        .output()
        .expect("the probe");
    assert!(output.status.success());
    print!("CARGO_READS:{}", String::from_utf8_lossy(&output.stdout));
}

#[test]
fn the_sandbox_of_this_mac_passes_its_self_test() {
    let place = Place::new("seatbelt-self-test");
    let seatbelt = place
        .start(Path::new(SANDBOX_EXEC))
        .expect("the self-test passes");

    let home = seatbelt.environment();
    assert!(
        home.contains(&(
            "HOME",
            place
                .scratch()
                .join("home")
                .canonicalize()
                .expect("home")
                .into_os_string()
        ))
    );
    assert!(place.scratch().join(".containment").is_dir());
}

#[test]
fn a_missing_sandbox_exec_is_named() {
    let place = Place::new("seatbelt-missing");
    let missing = place.0.join("no-sandbox-exec");
    let error = place.start(&missing).err().expect("no sandbox");
    assert!(error.ends_with("no-sandbox-exec is not there"), "{error}");
}

/// A program that only runs the command, without a sandbox. The self-test finds out.
#[test]
fn a_sandbox_exec_that_contains_nothing_fails_the_self_test() {
    let place = Place::new("seatbelt-fake");
    let fake = place.0.join("sandbox-exec");
    std::fs::write(
        &fake,
        "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
    )
    .expect("write");
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("mode");

    let error = place.start(&fake).err().expect("no sandbox");
    for problem in [
        "read-canary",
        "wrote-outside",
        "connected",
        "a connection reached 127.0.0.1",
        "not found as a process of the sandbox",
    ] {
        assert!(error.contains(problem), "{problem} in {error}");
    }
    assert!(!place.0.join("scratch.probe").exists());
}

/// A profile that macOS does not take. `sandbox-exec` says why.
#[test]
fn a_profile_that_does_not_compile_fails_the_self_test() {
    let place = Place::new("seatbelt-broken");
    let mut seatbelt = place
        .start(Path::new(SANDBOX_EXEC))
        .expect("the self-test passes");
    seatbelt.profile.push_str("(no-such-rule)\n");
    let places = Places::of(&place.scratch(), &place.0.join("repo"), &[]).expect("places");
    let deny = PathBuf::from(seatbelt.deny.to_string_lossy().into_owned());

    let error = seatbelt.self_test(&places, &deny).expect_err("no sandbox");
    assert!(
        error.contains("the probe gave no answer: sandbox-exec: "),
        "{error}"
    );
}

/// A process that left its group and closed its output is found and killed.
#[test]
fn the_sweep_kills_a_process_that_left_its_group() {
    let place = Place::new("seatbelt-sweep");
    let seatbelt = place
        .start(Path::new(SANDBOX_EXEC))
        .expect("the self-test passes");
    let pid_file = place.scratch().join("pid");
    let script = "use POSIX; if (fork) { exit 0 } POSIX::setsid(); if (my $p = fork) { open my $f, '>', $ARGV[0]; print $f $p; exit 0 } close STDOUT; close STDERR; $SIG{TERM} = $SIG{HUP} = 'IGNORE'; sleep 300";
    let mut command = seatbelt.command("/usr/bin/perl");
    let status = command
        .args(["-e", script])
        .arg(&pid_file)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .status()
        .expect("perl");
    assert!(status.success());
    // Perl makes the file before it writes the number into it.
    let written = || {
        std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|text| text.trim().parse::<c_int>().ok())
    };
    let started = Instant::now();
    while written().is_none() && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let pid = written().expect("the pid of the grandchild");
    assert!(seatbelt.holds(pid), "the grandchild is in the sandbox");

    let swept = seatbelt.sweep(Some(-1));
    assert_eq!((swept.left, &swept.error), (0, &None));
    assert!(swept.outside_group >= 1, "{swept:?}");
    assert!(darwin::signal(pid, 0).is_err(), "{pid} is gone");
    assert_eq!(seatbelt.sweep(None), Swept::default(), "nothing is left");
}
