//! `Redactor::of_process()` reads the environment of its own process. A test cannot change
//! that safely, so each one starts this program again with the variables that it needs.
#![cfg(unix)]

use std::ffi::OsStr;
use std::io::{Read as _, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::process::{Command, Stdio};

use molly_redaction::Redactor;

const BEGIN: &[u8] = b"<<redacted text>>";
const END: &[u8] = b"<<end>>";

fn position(text: &[u8], part: &[u8]) -> usize {
    text.windows(part.len())
        .position(|window| window == part)
        .unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(text)))
}

/// `text` as a process with only these variables redacts it.
fn redacted(environment: &[(&str, &[u8])], text: &[u8]) -> Vec<u8> {
    let mut child = Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", "redacts_what_it_is_given", "--nocapture"])
        .env_clear()
        .env("REDACT_STDIN", "1")
        .envs(
            environment
                .iter()
                .map(|(name, value)| (*name, OsStr::from_bytes(value))),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("starts");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin.write_all(text).expect("write");
    drop(stdin);
    let output = child.wait_with_output().expect("ends").stdout;
    let start = position(&output, BEGIN) + BEGIN.len();
    output[start..start + position(&output[start..], END)].to_vec()
}

/// The program that the other tests start. Started with them, it has nothing to do.
#[test]
fn redacts_what_it_is_given() {
    if std::env::var_os("REDACT_STDIN").is_none() {
        return;
    }
    let mut text = Vec::new();
    std::io::stdin().read_to_end(&mut text).expect("read");
    let answer = [BEGIN, &Redactor::of_process().text(&text), END].concat();
    std::io::stdout().write_all(&answer).expect("write");
}

#[test]
fn the_value_of_a_variable_with_a_secret_name_is_replaced() {
    let secret = "value-".repeat(3).into_bytes();
    let text = [b"a ", secret.as_slice(), b" b"].concat();
    assert_eq!(
        redacted(&[("PROBE_PASSWORD", &secret)], &text),
        b"a [redacted:PROBE_PASSWORD] b"
    );
    assert_eq!(redacted(&[("PROBE_NAME", &secret)], &text), text);
    assert_eq!(redacted(&[], &text), text);
}

#[test]
fn a_token_is_found_by_its_shape_without_any_variable() {
    let token = format!("ghp_{}", "a1".repeat(18));
    assert_eq!(
        redacted(&[], format!("a {token} b").as_bytes()),
        b"a [redacted:github_token] b"
    );
}

/// Git and the journal replace bytes that are not UTF-8, so a secret with such a byte
/// comes in two forms.
#[test]
fn a_value_that_is_not_utf_8_is_found_in_both_of_its_forms() {
    let secret = b"value-\xff-value-value".as_slice();
    let lossy = String::from_utf8_lossy(secret).into_owned();
    assert_ne!(lossy.as_bytes(), secret);
    for form in [secret, lossy.as_bytes()] {
        assert_eq!(
            redacted(&[("PROBE_TOKEN", secret)], &[b"a ", form, b" b"].concat()),
            b"a [redacted:PROBE_TOKEN] b"
        );
    }
}
