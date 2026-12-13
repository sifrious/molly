//! What a client asks the dashboard for, worked out from the bytes that it sent. Nothing here
//! reads a socket.

use super::loopback;

/// A request that the dashboard may answer: the path and whether it is a `HEAD`.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    /// The path without its query.
    pub path: String,
    /// Whether the client wants the answer without its body (`HEAD`).
    pub head_only: bool,
}

/// The answer to a request that gets no page.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The status of the answer.
    pub status: &'static str,
    /// The text of the answer.
    pub text: &'static str,
}

/// The longest header, in bytes, with the empty line.
const HEADER_LIMIT: usize = 16 * 1024;
/// The longest line, in bytes, with its end.
const LINE_LIMIT: usize = 2048;
/// The most lines after the first one, without the empty line.
const LINE_COUNT: usize = 100;

const TOO_LARGE: Refusal = Refusal {
    status: "431 Request Header Fields Too Large",
    text: "request header too large\n",
};

const NOT_TEXT: Refusal = Refusal {
    status: "400 Bad Request",
    text: "the request is not text\n",
};

const READ_ONLY: Refusal = Refusal {
    status: "405 Method Not Allowed",
    text: "read-only\n",
};

const DUPLICATE_HOST: Refusal = Refusal {
    status: "400 Bad Request",
    text: "duplicate host\n",
};

const FOREIGN_HOST: Refusal = Refusal {
    status: "403 Forbidden",
    text: "loopback hosts only\n",
};

/// Work out what a client asks the dashboard for from the bytes it has sent so far.
///
/// Returns `None` while the empty line that ends the header has not come and no
/// limit is passed. The caller passes all bytes from the first one on each time.
#[must_use]
pub fn parse(bytes: &[u8]) -> Option<Result<Request, Refusal>> {
    let mut total = 0;
    for (index, line) in bytes.split_inclusive(|byte| *byte == b'\n').enumerate() {
        if line.len() > LINE_LIMIT || total + line.len() > HEADER_LIMIT {
            return Some(Err(TOO_LARGE));
        }
        total += line.len();
        if !line.ends_with(b"\n") {
            return None;
        }
        if index != 0 && (line == b"\r\n" || line == b"\n") {
            return Some(decide(&bytes[..total]));
        }
        if index > LINE_COUNT {
            return Some(Err(TOO_LARGE));
        }
    }
    None
}

/// What a complete header asks for, or why it is refused.
fn decide(header: &[u8]) -> Result<Request, Refusal> {
    let Ok(header) = std::str::from_utf8(header) else {
        return Err(NOT_TEXT);
    };

    let mut lines = header.lines();
    let mut words = lines.next().unwrap_or_default().split_whitespace();
    let method = words.next().unwrap_or_default();
    let target = words.next().unwrap_or_default();

    let hosts: Vec<&str> = lines
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim())
        .collect();

    if method != "GET" && method != "HEAD" {
        return Err(READ_ONLY);
    }
    if hosts.len() > 1 {
        return Err(DUPLICATE_HOST);
    }
    if !hosts.iter().any(|host| host_is_loopback(host)) {
        return Err(FOREIGN_HOST);
    }

    let path = target.split(['?', '#']).next().unwrap_or_default();
    Ok(Request {
        path: path.to_string(),
        head_only: method == "HEAD",
    })
}

/// Whether the value of a Host header names this machine itself.
fn host_is_loopback(host: &str) -> bool {
    let name = if let Some(bracketed) = host.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        host.rsplit_once(':').map_or(host, |(name, _)| name)
    };
    name.eq_ignore_ascii_case("localhost") || loopback(name).is_some()
}

#[cfg(test)]
mod tests;
