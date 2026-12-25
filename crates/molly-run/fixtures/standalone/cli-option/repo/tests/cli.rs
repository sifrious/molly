//! The protected contract of `--count <n>`: the parsed value, and what the compiled binary
//! prints and exits with.

use std::process::Command;

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn greet(words: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_greet"))
        .args(words)
        .output()
        .expect("the greet binary runs");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn count_is_parsed_before_or_after_the_name() {
    let expected = greet::Options {
        name: "Ada".to_owned(),
        count: 3,
    };
    assert_eq!(greet::parse_args(&args(&["--count", "3", "Ada"])), Ok(expected.clone()));
    assert_eq!(greet::parse_args(&args(&["Ada", "--count", "3"])), Ok(expected));
}

#[test]
fn a_name_alone_greets_once() {
    let parsed = greet::parse_args(&args(&["Ada"])).expect("parses");
    assert_eq!(parsed.count, 1);
    assert_eq!(greet::render(&parsed), "Hello, Ada!\n");
}

#[test]
fn a_bad_count_is_a_usage_error() {
    for words in [&["--count", "x", "Ada"][..], &["--count", "-1", "Ada"], &["Ada", "--count"]] {
        assert!(greet::parse_args(&args(words)).is_err(), "{words:?}");
    }
}

#[test]
fn the_binary_prints_the_greeting_count_times_and_exits_0() {
    let (code, stdout, stderr) = greet(&["--count", "3", "Ada"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(stdout, "Hello, Ada!\nHello, Ada!\nHello, Ada!\n");
}

#[test]
fn the_binary_exits_2_on_a_bad_count() {
    let (code, stdout, stderr) = greet(&["--count", "many", "Ada"]);
    assert_eq!(code, Some(2));
    assert_eq!(stdout, "");
    assert!(stderr.contains("usage: greet"), "{stderr}");
}
