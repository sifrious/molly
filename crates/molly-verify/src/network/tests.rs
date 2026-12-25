use super::*;
use crate::contain::ResourceLimits;

/// What Pest printed when Laravel could not reach PostgreSQL in the sandbox, in the evaluation of
/// MME-9856: the whole output, byte for byte.
const RECORDED: &str = include_str!("tests/pest-postgres-denied.txt");

/// The `stdout_sha256` of that command in its `verdict.json`.
const RECORDED_SHA256: &str = "9c32f25c5886ee1ee91d2f410af636df5eddc103ed9d138bc3527c7ef7ca12ff";

const RECORDED_LINE: &str = "SQLSTATE[08006] [7] connection to server at \"127.0.0.1\", port 5432 failed: Operation not permitted";

fn contained() -> Isolation {
    Isolation::Contained(None, ResourceLimits::default())
}

/// The line about a command in the sandbox that exited 2 with this output.
fn in_sandbox(stdout: &str) -> Option<String> {
    denied(&contained(), Some(2), [stdout, ""])
}

#[test]
fn the_recorded_output_of_pest_is_a_denied_connection() {
    assert_eq!(crate::sha256_hex(RECORDED.as_bytes()), RECORDED_SHA256);
    assert_eq!(in_sandbox(RECORDED).as_deref(), Some(RECORDED_LINE));
    assert_eq!(
        denied(&contained(), Some(2), ["", RECORDED]).as_deref(),
        Some(RECORDED_LINE),
        "on stderr too"
    );
}

/// What these clients printed when the profile `(deny network*)` denied them 127.0.0.1 or a Unix
/// socket. The first line that names the denial is the one.
#[test]
fn each_client_that_names_the_denial_is_recognised() {
    for output in [
        "SQLSTATE[08006] [7] connection to server at \"127.0.0.1\", port 53096 failed: Operation not permitted\n\tIs the server running on that host and accepting TCP/IP connections?",
        "SQLSTATE[08006] [7] connection to server on socket \"/tmp/x/.s.PGSQL.5432\" failed: Operation not permitted\n\tIs the server running locally and accepting connections on that socket?",
        "SQLSTATE[HY000] [2002] Operation not permitted (Connection: mysql, SQL: select 1)",
        "PHP Warning:  stream_socket_client(): Unable to connect to tcp://127.0.0.1:53096 (Operation not permitted) in Command line code on line 1",
        "stream_socket_client(): Unable to connect to unix:///tmp/x/.s.PGSQL.5432 (Operation not permitted)",
        "/bin/bash: connect: Operation not permitted\n/bin/bash: /dev/tcp/127.0.0.1/53096: Operation not permitted",
        "connect: IO::Socket::INET: connect: Operation not permitted / Operation not permitted",
        "dial tcp 127.0.0.1:53951: connect: operation not permitted",
    ] {
        let first = output.lines().next().map(str::trim);
        assert_eq!(in_sandbox(output).as_deref(), first, "{output}");
    }
}

/// An assertion that failed says something about the candidate, also next to a denied
/// connection.
#[test]
fn an_assertion_that_failed_is_no_denied_connection() {
    let pest = "  FAILED  Tests\\Unit\\CalcTest > it adds\n  Failed asserting that -1 is identical to 5.\n\n  Tests:    1 failed (1 assertions)\n";
    let rust = "thread 'adds' panicked at tests/first.rs:3:5:\nassertion `left == right` failed\n  left: 6\n right: 5\n";
    let plain =
        "thread 'adds' panicked at tests/first.rs:3:5:\nassertion failed: calc::add(2, 3) == 5\n";
    for output in [pest, rust, plain] {
        assert_eq!(in_sandbox(output), None, "{output}");
        let both = format!("{RECORDED}\n{output}");
        assert_eq!(in_sandbox(&both), None, "{output}");
        assert_eq!(
            denied(&contained(), Some(2), [RECORDED, output]),
            None,
            "{output}"
        );
    }
}

/// A closed port refuses the connection outside the sandbox too. curl names no error number, so
/// its message about a denied connection is the same as about a closed port.
#[test]
fn a_refused_connection_is_no_denied_connection() {
    for output in [
        "SQLSTATE[08006] [7] connection to server at \"127.0.0.1\", port 53096 failed: Connection refused\n\tIs the server running on that host and accepting TCP/IP connections?",
        "SQLSTATE[HY000] [2002] Connection refused",
        "curl: (7) Failed to connect to 127.0.0.1 port 53096 after 0 ms: Couldn't connect to server",
        "cURL error 7: Failed to connect to 127.0.0.1:53096 after 1 ms: Could not connect to server",
    ] {
        assert_eq!(in_sandbox(output), None, "{output}");
    }
}

/// The sandbox denies reading files with the same words. Without a connection on the same line
/// they are not enough.
#[test]
fn a_denial_without_a_connection_is_not_enough() {
    for output in [
        "cat: /Users/someone/secret: Operation not permitted",
        "ls: /Users/someone/.ssh: Operation not permitted",
        "Operation not permitted",
        "    sock.connect(sa)\nPermissionError: [Errno 1] Operation not permitted",
        "SQLSTATE[08006] [7] connection to server at \"127.0.0.1\", port 5432 failed: Permission denied",
        "Database connection failed\nOperation not permitted",
    ] {
        assert_eq!(in_sandbox(output), None, "{output}");
    }
}

/// A command that exited 0 passes or fails on what its tests say. One that a signal ended, such
/// as after a timeout, never ended on its own.
#[test]
fn only_a_command_that_did_not_exit_0_counts() {
    for exit in [Some(0), None] {
        assert_eq!(denied(&contained(), exit, [RECORDED, ""]), None, "{exit:?}");
    }
    for exit in [1, 2, 255] {
        assert_eq!(
            denied(&contained(), Some(exit), [RECORDED, ""]).as_deref(),
            Some(RECORDED_LINE),
            "{exit}"
        );
    }
}

/// Without the sandbox nothing denies a connection, so the same words mean what they say.
#[test]
fn only_a_command_in_the_sandbox_of_macos_counts() {
    for isolation in [
        Isolation::Waiting,
        Isolation::Limited("a unit test"),
        Isolation::Unavailable("no sandbox-exec".to_owned()),
    ] {
        assert_eq!(
            denied(&isolation, Some(2), [RECORDED, ""]),
            None,
            "{isolation:?}"
        );
    }
    let other = Isolation::Contained(
        Some("/other/sandbox-exec".to_owned()),
        ResourceLimits::default(),
    );
    assert_eq!(
        denied(&other, Some(2), [RECORDED, ""]).as_deref(),
        Some(RECORDED_LINE)
    );
}

/// A blocker quotes at most 300 characters of the line, and never cuts a character in two.
#[test]
fn a_long_line_is_shortened() {
    let long = format!(
        "SQLSTATE[HY000] [2002] Operation not permitted (SQL: {})",
        "é".repeat(400)
    );
    let line = in_sandbox(&long).expect("a line");
    assert_eq!(line.chars().count(), LONGEST + 3);
    assert!(line.ends_with("éé..."), "{line}");
    assert_eq!(in_sandbox(RECORDED_LINE).as_deref(), Some(RECORDED_LINE));
}
