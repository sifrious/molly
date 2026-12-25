//! Whether a command failed because the sandbox of macOS kept it off the network (MME-9523).
//!
//! The profile of the sandbox denies every connection, to 127.0.0.1 and to Unix sockets too
//! (`contain/seatbelt.rs`). A test that needs a database on this Mac fails then, and that says
//! nothing about the candidate: no change of its code makes the connection work. The verdict is
//! `NOT_RUN` then, not `FAIL`, so the task loop asks for no repair. The sandbox stays as it is.
//!
//! In the sandbox `connect(2)` fails with `EPERM`. The clients of PostgreSQL and MySQL, PHP
//! streams, bash, Perl and Go then print `Operation not permitted` on the line about the
//! connection, and only such a line counts. A refused connection is another matter: the port is
//! closed, also outside the sandbox. curl names no error number, so for curl, and for Guzzle on top
//! of it, a denied connection and a closed port look the same, and they do not count. Neither does
//! Python, which prints the error on a line of its own.
//!
//! A candidate can print such a line itself. That gives `NOT_RUN`, never a `PASS`.

use crate::contain::Isolation;

/// What a client prints when `connect(2)` fails with `EPERM`, in lower case.
const DENIED: &str = "operation not permitted";

/// Words that make a line one about a connection, in lower case. Each one is in what these
/// clients print in the sandbox.
const CONNECTION: [&str; 5] = [
    // PDO and libpq, for PostgreSQL over TCP and over a Unix socket.
    "sqlstate[08006]",
    "connection to server",
    // PDO for MySQL, over TCP and over a Unix socket.
    "sqlstate[hy000] [2002]",
    // PHP streams, such as `stream_socket_client()`, for `tcp://` and `unix://`.
    "unable to connect",
    // bash with `/dev/tcp`, Perl with `IO::Socket::INET`, and Go with `net.Dial`.
    " connect: ",
];

/// Words that say that an assertion failed, in lower case: PHPUnit and Pest, and Rust.
const ASSERTION: [&str; 3] = ["failed asserting", "assertion failed", "assertion `left"];

/// The longest line that a blocker quotes, in characters.
const LONGEST: usize = 300;

/// The line that says that the sandbox denied the command a connection. Only when the command ran
/// in the sandbox and did not exit 0, and no line says that an assertion failed. `outputs` are
/// what it printed, without the paths and secrets of this machine.
pub(crate) fn denied(
    isolation: &Isolation,
    exit_code: Option<i32>,
    outputs: [&str; 2],
) -> Option<String> {
    let contained = matches!(isolation, Isolation::Contained(..));
    let failed = exit_code.is_some_and(|code| code != 0);
    if !contained || !failed {
        return None;
    }
    let mut found = None;
    for line in outputs.iter().flat_map(|text| text.lines()) {
        let lower = line.to_ascii_lowercase();
        if ASSERTION.iter().any(|words| lower.contains(words)) {
            return None;
        }
        if found.is_none()
            && lower.contains(DENIED)
            && CONNECTION.iter().any(|words| lower.contains(words))
        {
            found = Some(line.trim());
        }
    }
    found.map(shorten)
}

/// The line, or its first `LONGEST` characters and `...`.
fn shorten(line: &str) -> String {
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}...", &line[..end]),
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests;
