use std::time::{Duration, Instant};

use super::*;
use crate::contain::Containment;
use crate::ran::Ran;
use crate::testing::{Repository, write};

const PROGRAM: &str = "#!/bin/sh\nscratch=${CARGO_TARGET_DIR%/target}\necho \"$*\" >> \"$scratch/asked\"\ncase \"$*\" in\n  *metadata*) . \"$scratch/metadata\";;\n  *--no-run*) . \"$scratch/list\";;\n  *) . \"$scratch/run\";;\nesac\n";

/// The answer about a repository whose package is in its root.
const METADATA: &str =
    "echo \"{\\\"packages\\\": [], \\\"workspace_root\\\": \\\"$(pwd -P)\\\"}\"\n";

const LIST: &str = "echo '  Executable tests/a.rs (target/a-1)' >&2\n";

const ONE_OK: &str = "echo\necho 'running 1 test'\necho 'test x ... ok'\necho\necho 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s'\n";

/// A repository with a `bin/cargo` that says what a test wants it to say, and writes down what
/// it was asked.
struct Fake(Repository);

impl Fake {
    fn new(label: &str, commands: &[&str]) -> Self {
        let mut repository = Repository::new(label, &[("src/lib.rs", "")]);
        for command in commands {
            repository.command(command);
        }
        repository.program("bin/cargo", PROGRAM);
        write(
            &repository.path().join("target/a-1.d"),
            "target/a-1: tests/a.rs\n\ntests/a.rs:\n",
        );
        let fake = Self(repository);
        fake.says("metadata", METADATA);
        fake.says("list", LIST);
        fake.says("run", ONE_OK);
        fake
    }

    fn says(&self, question: &str, code: &str) {
        write(&self.0.scratch().join(question), code);
    }

    fn roots(&self) -> Roots {
        self.0.request(|request| {
            let scrub = Scrubber::new(request.scratch, request.repo);
            roots(request, request.repo, &scrub, &Containment::none())
        })
    }

    /// Run the first command of the task.
    fn run(&self) -> (Output, Result<Vec<Program>, String>) {
        let roots = self.roots();
        self.0.request(|request| {
            let scrub = Scrubber::new(request.scratch, request.repo);
            let command = &request.task.verification[0];
            run_cargo_test(
                request,
                request.repo,
                command,
                &roots,
                &scrub,
                &Containment::none(),
            )
        })
    }

    /// What `bin/cargo` was asked, one line for each time.
    fn asked(&self) -> Vec<String> {
        let asked = std::fs::read_to_string(self.0.scratch().join("asked"));
        asked
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

#[test]
fn a_command_can_name_a_manifest() {
    for (cmd, words) in [
        ("cargo test", &[][..]),
        ("cargo test --offline -p a", &[]),
        (
            "cargo test --manifest-path a/Cargo.toml -p b",
            &["--manifest-path", "a/Cargo.toml"],
        ),
        (
            "cargo test --manifest-path=a/Cargo.toml -p b",
            &["--manifest-path=a/Cargo.toml"],
        ),
        ("cargo test -p b -m a/Cargo.toml", &["-m", "a/Cargo.toml"]),
        ("cargo -Z unstable-options -C a test", &["-C", "a"]),
        ("cargo test -ma/Cargo.toml -p b", &["-ma/Cargo.toml"]),
        ("cargo test -m=a/Cargo.toml", &["-m=a/Cargo.toml"]),
        ("cargo -Z unstable-options -Ca test", &["-Ca"]),
        ("cargo test -rm a/Cargo.toml", &["-rm"]),
        ("cargo test -r --release -p mine", &[]),
        ("cargo test -- -ma/Cargo.toml", &[]),
        ("cargo test -- --manifest-path a/Cargo.toml", &[]),
        ("cargo test -- -m", &[]),
    ] {
        let cmd: Vec<String> = cmd.split(' ').map(str::to_owned).collect();
        assert_eq!(manifest(&cmd), words, "{cmd:?}");
    }
}

const QUESTION: &str = "metadata --no-deps --offline --format-version 1";

#[test]
fn cargo_is_asked_once_for_each_manifest() {
    let fake = Fake::new(
        "cargo-roots",
        &[
            "bin/cargo test",
            "bin/other test",
            "bin/cargo test --offline -p a",
            "bin/cargo test -m a/Cargo.toml",
            "bin/cargo fmt --manifest-path b/Cargo.toml --check",
            "bin/cargo test -m a/Cargo.toml -- x",
        ],
    );
    let roots = fake.roots();
    let below = format!("{QUESTION} -m a/Cargo.toml");
    assert_eq!(fake.asked(), [QUESTION, &below]);
    let keys: Vec<&Vec<String>> = roots.keys().collect();
    assert_eq!(
        keys,
        [
            &Vec::<String>::new(),
            &vec!["-m".to_owned(), "a/Cargo.toml".to_owned()]
        ]
    );
    assert_eq!(roots[&Vec::new()], Ok(PathBuf::new()));
}

#[test]
fn an_answer_that_cannot_be_read_is_an_error_with_words() {
    let fake = Fake::new("cargo-metadata", &["bin/cargo test"]);
    for code in [
        "exit 101\n",
        "echo no json\n",
        "echo '{\"packages\": []}'\n",
    ] {
        fake.says("metadata", code);
        let error = fake.roots()[&Vec::new()].clone().expect_err(code);
        assert!(
            error.starts_with("the answer of cargo metadata cannot be read: "),
            "{error}"
        );
    }
}

#[test]
fn the_programs_are_listed_before_they_run() {
    let fake = Fake::new(
        "cargo-run",
        &["bin/cargo test --offline -p a -- --test-threads=2"],
    );
    let (output, programs) = fake.run();

    let programs = programs.expect("the programs");
    assert_eq!(programs.len(), 1);
    assert_eq!(programs[0].sources, ["tests/a.rs"]);
    assert_eq!(
        crate::ran::ran("tests/a.rs", &programs, None),
        Ran::Passed(vec!["x".to_owned()])
    );
    assert_eq!(
        fake.asked(),
        [
            QUESTION,
            "test --no-run --offline -p a -- --test-threads=2",
            "test --offline -p a -- --test-threads=2"
        ]
    );
    let cmd = [
        "bin/cargo",
        "test",
        "--offline",
        "-p",
        "a",
        "--",
        "--test-threads=2",
    ];
    assert_eq!(output.record["cmd"], serde_json::json!(cmd));
    assert_eq!(output.record.get("added"), None);
    assert!(output.stdout.starts_with(b"\nrunning 1 test\n"));
}

/// The text of the compiler is what the next attempt of the model sees.
#[test]
fn a_command_that_does_not_compile_is_run_once() {
    let fake = Fake::new("cargo-compile", &["bin/cargo test --offline"]);
    fake.says(
        "list",
        "echo 'error[E0308]: mismatched types' >&2\nexit 101\n",
    );
    let (output, programs) = fake.run();

    assert_eq!(fake.asked(), [QUESTION, "test --no-run --offline"]);
    assert!(programs.is_err());
    let cmd = ["bin/cargo", "test", "--offline"];
    assert_eq!(output.record["cmd"], serde_json::json!(cmd));
    assert_eq!(output.record["exit_code"], 101);
    assert_eq!(
        output.record["stderr_tail"],
        "error[E0308]: mismatched types\n"
    );
}

/// A command that a signal ended has no exit code at all.
#[test]
fn a_command_without_an_exit_code_is_run_once() {
    let fake = Fake::new("cargo-signal", &["bin/cargo test"]);
    fake.says("list", &format!("{LIST}kill -9 $$\n"));
    let (output, programs) = fake.run();

    assert_eq!(fake.asked(), [QUESTION, "test --no-run"]);
    assert!(programs.is_err());
    assert!(output.record["exit_code"].is_null());
}

/// The process that stays could change the test programs before they run.
#[test]
fn a_command_that_leaves_a_process_behind_is_run_once() {
    let fake = Fake::new("cargo-left", &["bin/cargo test"]);
    let leave = "perl -e 'if ($left = fork) { setpgrp $left, $left } else { sleep 10 }'\n";
    fake.says("list", &format!("{LIST}{leave}"));
    let (output, programs) = fake.run();

    assert_eq!(fake.asked(), [QUESTION, "test --no-run"]);
    assert!(programs.is_err());
    assert_eq!(output.record["exit_code"], 0);
    assert_eq!(output.record["escaped_group"], true);
}

#[test]
fn a_program_that_is_not_there_is_not_asked_again() {
    let mut fake = Fake::new("cargo-missing", &["bin/cargo test"]);
    fake.0.task.verification[0].cmd[0] = "no/cargo".to_owned();
    let (output, programs) = fake.run();
    assert!(programs.is_err());
    assert!(output.record["error"].is_string());
    assert_eq!(output.record["cmd"][0], "no/cargo");
}

/// Both calls see the same environment.
#[test]
fn the_list_is_made_in_the_environment_of_the_command() {
    let fake = Fake::new("cargo-environment", &["bin/cargo test"]);
    let keep = "env | grep -v '^_=' | sort > \"$scratch/env-$1\"; pwd >> \"$scratch/env-$1\"\n";
    for (question, rest) in [("metadata", METADATA), ("list", LIST), ("run", ONE_OK)] {
        let keep = keep.replace("$1", question);
        fake.says(question, &format!("{keep}{rest}"));
    }
    assert!(fake.run().1.is_ok());
    let read = |question: &str| {
        let file = fake.0.scratch().join(format!("env-{question}"));
        std::fs::read_to_string(file).expect("an environment")
    };
    assert!(read("run").contains("CARGO_NET_OFFLINE=true\n"));
    assert_eq!(read("list"), read("run"));
    assert_eq!(read("metadata"), read("run"));
}

#[test]
fn both_calls_share_the_time_of_the_command() {
    let mut fake = Fake::new("cargo-time", &["bin/cargo test"]);
    fake.0.task.verification[0].timeout_s = 4;
    fake.says("list", &format!("sleep 2\n{LIST}"));
    fake.says("run", &format!("sleep 3\n{ONE_OK}"));
    let started = Instant::now();
    let (output, _) = fake.run();
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(output.record["timed_out"], true);
    let spent = output.record["duration_ms"].as_u64().expect("a number");
    assert!((2000..4000).contains(&spent), "{spent}");

    fake.says("list", "sleep 60\n");
    let (output, programs) = fake.run();
    assert_eq!(output.record["timed_out"], true);
    assert!(programs.is_err());
    let last = fake.asked();
    assert_eq!(last.last().map(String::as_str), Some("test --no-run"));
}

/// `cargo test --doc --no-run` is an error of Cargo, whatever the candidate is.
#[test]
fn doc_tests_alone_are_run_without_a_list() {
    let fake = Fake::new("cargo-doc", &["bin/cargo test --doc"]);
    let (output, programs) = fake.run();
    assert_eq!(fake.asked(), [QUESTION, "test --doc"]);
    assert_eq!(output.record["exit_code"], 0);
    assert_eq!(programs, Err("Cargo does not list doc tests".to_owned()));
}

/// Each text that is missing is an error with words, and the tests run all the same.
#[test]
fn a_list_or_an_output_that_cannot_be_read_is_an_error_with_words() {
    let fake = Fake::new("cargo-unknown", &["bin/cargo test"]);
    let two = format!("{LIST}{LIST}");
    let apart = "the parts of the output do not fit the test programs";
    let documents = "echo '   Doc-tests a' >&2\n";
    for (list, run, error) in [
        ("", ONE_OK, "Cargo named no test program"),
        (
            "echo '  Executable tests/a.rs (target/b-1)' >&2\n",
            ONE_OK,
            "the source files of tests/a.rs are not known: No such file or directory (os error 2)",
        ),
        (&*two, ONE_OK, apart),
        (LIST, "", apart),
        (LIST, &*format!("{documents}{ONE_OK}"), apart),
    ] {
        fake.says("list", list);
        fake.says("run", run);
        let (output, programs) = fake.run();
        assert_eq!(programs, Err(error.to_owned()));
        assert_eq!(output.record["exit_code"], 0);
    }
    fake.says("list", LIST);
    fake.says("metadata", "exit 101\n");
    let reason = fake.roots()[&Vec::new()].clone().expect_err("no answer");
    assert_eq!(fake.run().1, Err(reason));
    fake.says("metadata", METADATA);
    let after = ONE_OK.replace("test x", "test src/lib.rs - x (line 1)");
    fake.says("run", &format!("{ONE_OK}{documents}{after}{after}"));
    assert_eq!(fake.run().1.map(|programs| programs.len()), Ok(1));
}

/// Code that runs while Cargo compiles can write a protected file. The programs were compiled
/// from that text, so they do not run, and the output is the one of `--no-run`.
#[test]
fn a_protected_file_that_compiling_changed_stops_the_run() {
    let mut fake = Fake::new("cargo-changed", &["bin/cargo test --offline"]);
    fake.0.task.protected = vec!["src/lib.rs".to_owned()];
    fake.says("list", &format!("{LIST}echo changed >> src/lib.rs\n"));
    let (output, programs) = fake.run();

    assert_eq!(fake.asked(), [QUESTION, "test --no-run --offline"]);
    assert_eq!(
        programs.map(|programs| programs.len()),
        Err("compiling changed src/lib.rs, so the test programs did not run".to_owned())
    );
    let cmd = ["bin/cargo", "test", "--offline"];
    assert_eq!(output.record["cmd"], serde_json::json!(cmd));
    assert_eq!(output.record["exit_code"], 0);
}

/// Every protected file that compiling changed is named, in the order of the paths.
#[test]
fn each_protected_file_that_compiling_changed_is_named() {
    let mut fake = Fake::new("cargo-changed-two", &["bin/cargo test"]);
    fake.0.base = fake.0.commit(&[("src/a.rs", "")]);
    fake.0.task.protected = vec!["src/lib.rs".to_owned(), "src/a.rs".to_owned()];
    let writes = "echo changed >> src/lib.rs\necho changed >> src/a.rs\n";
    fake.says("list", &format!("{LIST}{writes}"));
    let (_, programs) = fake.run();

    let reason = "compiling changed src/a.rs, src/lib.rs, so the test programs did not run";
    assert_eq!(
        programs.map(|programs| programs.len()),
        Err(reason.to_owned())
    );
}

/// When Git cannot list the protected files, nobody can say what compiling did to them.
#[test]
fn protected_files_that_git_cannot_list_stop_the_run() {
    let mut fake = Fake::new("cargo-not-listed", &["bin/cargo test"]);
    fake.0.base = "0".repeat(40);
    let (_, programs) = fake.run();

    assert_eq!(fake.asked(), [QUESTION, "test --no-run"]);
    let reason = programs.map(|programs| programs.len()).unwrap_err();
    assert!(
        reason.starts_with("the protected files are not known: "),
        "{reason}"
    );
}

/// Only the bytes of the protected files of the base count. A new file counts not even when the
/// task protects its name, nor a file in `target/`, nor a protected file written with the same
/// bytes again.
#[test]
fn other_files_that_compiling_writes_change_nothing() {
    let mut fake = Fake::new("cargo-other", &["bin/cargo test"]);
    fake.0.task.protected = vec!["src/lib.rs".to_owned(), "src/new.rs".to_owned()];
    let writes = "echo x > src/new.rs\necho x > target/made\nprintf '' > src/lib.rs\n";
    fake.says("list", &format!("{LIST}{writes}"));
    let (_, programs) = fake.run();

    assert_eq!(fake.asked(), [QUESTION, "test --no-run", "test"]);
    assert_eq!(programs.map(|programs| programs.len()), Ok(1));
}
