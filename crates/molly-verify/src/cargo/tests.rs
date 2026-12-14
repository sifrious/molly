use super::*;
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
            roots(request, request.repo, &scrub)
        })
    }

    /// Run the first command of the task.
    fn run(&self) -> (Output, Result<Vec<Program>, String>) {
        let roots = self.roots();
        self.0.request(|request| {
            let scrub = Scrubber::new(request.scratch, request.repo);
            let command = &request.task.verification[0];
            run_cargo_test(request, request.repo, command, &roots, &scrub)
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
            "bin/cargo fmt --check",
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
