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
        Seatbelt::start(program, &self.scratch(), &self.0.join("repo"))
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
    let text = profile(2, 1, 3);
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
    assert!(text.ends_with("(deny file-read* (literal (param \"CANARY\")))\n"));
    for rule in ["(deny network*)", "(deny mach-lookup)", "(deny signal)"] {
        assert!(text.contains(rule), "{rule}");
    }
}

/// A rule without a filter would hold for every path.
#[test]
fn an_empty_list_gives_no_rule() {
    let text = profile(0, 0, 0);
    assert!(!text.contains("(allow file-read*"), "{text}");
    assert!(!text.contains("(allow file-read-metadata"), "{text}");
    assert!(!text.contains("(deny file-read*)"), "{text}");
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
    let places = Places::of(&place.scratch(), &place.0.join("repo")).expect("places");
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
