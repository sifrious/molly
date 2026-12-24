use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use super::*;
use crate::Kind;
use crate::contain::Containment;

/// A workspace with a program that says how it was called. Removed at the end of a test.
struct Place(PathBuf);

impl Place {
    fn new(label: &str, program: &str) -> Self {
        let place = Self(crate::scratch_dir(label));
        let path = place.workspace().join(program);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
        std::fs::write(
            &path,
            "#!/bin/sh\necho \"home=$HOME target=$CARGO_TARGET_DIR\"\nfor word in \"$@\"; do echo \"[$word]\"; done\n",
        )
        .expect("write the program");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("the mode");
        place
    }

    fn workspace(&self) -> PathBuf {
        self.0.join("workspace")
    }

    fn run(&self, cmd: &[&str], added: &[String]) -> (Value, String) {
        let command = VerificationCommand {
            cmd: cmd.iter().map(|word| (*word).to_owned()).collect(),
            timeout_s: 60,
            kind: Kind::Test,
        };
        let scrub = Scrubber::new(&self.0, &self.workspace());
        let output = run_command(
            &self.workspace(),
            &self.0,
            &command,
            added,
            &scrub,
            &Containment::none(),
        );
        (
            output.record,
            String::from_utf8(output.stdout).expect("a text"),
        )
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const ENV: &str = "cleared; allowlist PATH HOME USER LOGNAME LANG LC_ALL TMPDIR CARGO_HOME RUSTUP_HOME RUSTUP_TOOLCHAIN, plus CARGO_TARGET_DIR CARGO_TERM_COLOR CARGO_NET_OFFLINE";

/// The record of such a command is in the evidence of every run so far.
#[test]
fn a_command_of_the_task_runs_as_it_is_written() {
    let place = Place::new("command-plain", "bin/tool");
    let (record, stdout) = place.run(&["bin/tool", "a b", "--x"], &[]);

    let home = std::env::var("HOME").expect("a home directory");
    let target = place.0.join("target").display().to_string();
    assert_eq!(
        stdout,
        format!("home={home} target={target}\n[a b]\n[--x]\n")
    );
    assert_eq!(record["cmd"], json!(["bin/tool", "a b", "--x"]));
    assert_eq!(record["exit_code"], 0);
    assert_eq!(record["env"], ENV);
    assert_eq!(record.get("added"), None);
}

#[test]
fn added_words_stand_behind_the_program_and_are_named_in_the_record() {
    let place = Place::new("command-added", "bin/tool");
    let report = place.0.join("report-1.xml").display().to_string();
    let added = ["--log".to_owned(), report.clone()];
    let (record, stdout) = place.run(&["bin/tool", "tests/Unit"], &added);

    let words: Vec<&str> = stdout.lines().skip(1).collect();
    assert_eq!(words, ["[--log]", &format!("[{report}]"), "[tests/Unit]"]);
    assert_eq!(record["cmd"], json!(["bin/tool", "tests/Unit"]));
    assert_eq!(
        record["added"],
        json!(["--log", "<verifier scratch>/report-1.xml"])
    );
}

/// Composer and the tools that it installs read settings from the home directory.
#[test]
fn a_program_from_vendor_gets_an_empty_home_directory() {
    let place = Place::new("command-home", "vendor/bin/pest");
    let (record, stdout) = place.run(&["vendor/bin/pest"], &[]);

    let home = place.0.join("home").display().to_string();
    assert!(stdout.starts_with(&format!("home={home} ")), "{stdout}");
    assert_eq!(
        record["env"],
        "cleared; allowlist PATH USER LOGNAME LANG LC_ALL TMPDIR CARGO_HOME RUSTUP_HOME RUSTUP_TOOLCHAIN, plus HOME (an empty directory) CARGO_TARGET_DIR CARGO_TERM_COLOR CARGO_NET_OFFLINE"
    );
}

#[test]
fn a_command_that_cannot_start_says_why() {
    let place = Place::new("command-missing", "bin/tool");
    let (record, _) = place.run(&["bin/other"], &[]);
    assert_eq!(record["cmd"], json!(["bin/other"]));
    assert_eq!(record["exit_code"], Value::Null);
    assert!(
        record["error"]
            .as_str()
            .is_some_and(|error| error.contains("No such file"))
    );

    let (record, _) = place.run(&[], &[]);
    assert_eq!(record["error"], "empty command");
}

/// The verdict keeps the end of both. What a program printed about its tests can be longer.
#[test]
fn the_whole_output_is_given_besides_its_end() {
    let place = Place::new("command-output", "bin/tool");
    let program =
        "#!/bin/sh\necho first\nyes line | head -2000\necho first >&2\nyes word | head -2000 >&2\n";
    std::fs::write(place.workspace().join("bin/tool"), program).expect("write the program");
    let command = VerificationCommand {
        cmd: vec!["bin/tool".to_owned()],
        timeout_s: 60,
        kind: Kind::Test,
    };
    let scrub = Scrubber::new(&place.0, &place.workspace());
    let output = run_command(
        &place.workspace(),
        &place.0,
        &command,
        &[],
        &scrub,
        &Containment::none(),
    );

    assert_eq!(
        output.stdout,
        format!("first\n{}", "line\n".repeat(2000)).into_bytes()
    );
    assert_eq!(
        output.stderr,
        format!("first\n{}", "word\n".repeat(2000)).into_bytes()
    );
    assert_eq!(output.record["stdout_tail"], "line\n".repeat(800));
    assert_eq!(output.record["stderr_tail"], "word\n".repeat(800));
}

/// Without the sandbox nothing denies a connection, so a command that prints the words of a denial
/// and fails gets no `network_denied` (MME-9523). The integration tests show the sandbox.
#[test]
fn a_command_without_the_sandbox_is_never_denied_the_network() {
    let place = Place::new("command-network", "bin/tool");
    let program = "#!/bin/sh\necho 'SQLSTATE[08006] [7] connection to server at \"127.0.0.1\", port 5432 failed: Operation not permitted'\nexit 2\n";
    std::fs::write(place.workspace().join("bin/tool"), program).expect("write the program");
    let (record, stdout) = place.run(&["bin/tool"], &[]);

    assert!(stdout.contains("Operation not permitted"), "{stdout}");
    assert_eq!(record["exit_code"], 2);
    assert_eq!(record.get("network_denied"), None);
}
