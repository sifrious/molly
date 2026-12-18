//! Which protected Rust file was run, for the programs of one command.

use super::*;

const A_TEST: &str = "#[test]\nfn x() {}\n";

/// A program with these source files, in which the test `x` passed, and some were left out.
fn program(sources: &[&str], left_out: usize) -> Program {
    Program {
        sources: list(sources),
        passed: list(&["x"]),
        ignored: Vec::new(),
        left_out: Some(left_out),
    }
}

fn said(task: &Task, programs: &[Program], cmd: &str) -> Vec<(String, Ran)> {
    let sources = [
        ("tests/a.rs", A_TEST),
        ("tests/b.rs", A_TEST),
        ("tests/common/mod.rs", "pub fn help() {}\n"),
        ("tests/made.rs", "cases!(y);\n"),
    ];
    let sources = sources.map(|(file, text)| (file.to_owned(), text.to_owned()));
    let cmd: Vec<String> = cmd.split(' ').map(str::to_owned).collect();
    became(task, &Sources::from(sources), programs, &cmd)
        .into_iter()
        .collect()
}

fn told(answers: &[(&str, Ran)]) -> Vec<(String, Ran)> {
    let told = answers.iter();
    told.map(|(file, ran)| ((*file).to_owned(), ran.clone()))
        .collect()
}

/// A file without a sign of a test is not in the answer. A macro is a sign when the file has to
/// run: here every file in `tests` has to, until the task names the ones that it requires.
#[test]
fn each_rust_file_with_a_test_has_an_answer() {
    let mut task = repository("commands-became", &[]).task.clone();
    let programs = [
        program(&["tests/a.rs", "tests/common/mod.rs"], 0),
        program(&["tests/b.rs"], 1),
    ];
    let passed = Ran::Passed(list(&["x"]));
    let left_out = Ran::Unknown("tests left out in its program: 1".to_owned());
    let nowhere = Ran::Unknown("it is in no test program".to_owned());
    assert_eq!(
        said(&task, &programs, "cargo test"),
        told(&[
            ("tests/a.rs", passed.clone()),
            ("tests/b.rs", left_out.clone()),
            ("tests/made.rs", nowhere)
        ])
    );
    task.required_tests = Some(list(&["tests/a.rs"]));
    let two = told(&[("tests/a.rs", passed), ("tests/b.rs", left_out)]);
    assert_eq!(said(&task, &programs, "cargo test"), two);
}

/// The words of the command choose the tests of a module. After `--skip` nobody knows it.
#[test]
fn the_words_of_the_command_count() {
    let task = repository("commands-words", &[]).task.clone();
    let mut lib = program(&["src/lib.rs", "src/a.rs"], 3);
    lib.passed = list(&["a::x"]);
    let sources = Sources::from([("src/a.rs".to_owned(), A_TEST.to_owned())]);
    let said = |cmd: &str| {
        let cmd: Vec<String> = cmd.split(' ').map(str::to_owned).collect();
        became(&task, &sources, std::slice::from_ref(&lib), &cmd)["src/a.rs"].clone()
    };
    assert_eq!(said("cargo test a::"), Ran::Passed(list(&["a::x"])));
    for cmd in ["cargo test b::", "cargo test a:: -- --skip c"] {
        assert!(matches!(said(cmd), Ran::Unknown(_)), "{cmd}");
    }
}
