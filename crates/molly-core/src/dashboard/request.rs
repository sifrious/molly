//! What a client asks the dashboard for, worked out from the bytes that it sent. Nothing here
//! reads a socket.

use super::loopback;

/// A request that the dashboard may answer.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    /// HTTP method (`GET`, `HEAD`, `POST`, `PUT`, `DELETE`).
    pub method: String,
    /// The path without its query.
    pub path: String,
    /// Whether the client wants the answer without its body (`HEAD`).
    pub head_only: bool,
    /// Parsed Content-Length for mutating requests.
    pub content_length: usize,
    /// Request body bytes (populated once `content_length` bytes have arrived).
    pub body: Vec<u8>,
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
/// Maximum JSON body size accepted on mutating API calls (512 KiB).
pub const BODY_LIMIT: usize = 512 * 1024;

const TOO_LARGE: Refusal = Refusal {
    status: "431 Request Header Fields Too Large",
    text: "request header too large\n",
};

const BODY_TOO_LARGE: Refusal = Refusal {
    status: "413 Payload Too Large",
    text: "request body too large\n",
};

const NOT_TEXT: Refusal = Refusal {
    status: "400 Bad Request",
    text: "the request is not text\n",
};

const BAD_LENGTH: Refusal = Refusal {
    status: "400 Bad Request",
    text: "invalid content-length\n",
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

const SAME_ORIGIN_REQUIRED: Refusal = Refusal {
    status: "403 Forbidden",
    text: "same-origin required\n",
};

/// Work out what a client asks the dashboard for from the bytes it has sent so far.
///
/// Returns `None` while the empty line that ends the header (or the declared body) has not come
/// and no limit is passed. The caller passes all bytes from the first one on each time.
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
        if line == b"\r\n" || line == b"\n" {
            let mut req = match decide(&bytes[..total]) {
                Ok(req) => req,
                Err(refusal) => return Some(Err(refusal)),
            };
            let remaining = &bytes[total..];
            if remaining.len() < req.content_length {
                return None;
            }
            req.body = remaining[..req.content_length].to_vec();
            return Some(Ok(req));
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

    let mut hosts = Vec::new();
    let mut origin: Option<&str> = None;
    let mut content_length: usize = 0;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let val = value.trim();
            if name.eq_ignore_ascii_case("host") {
                hosts.push(val);
            } else if name.eq_ignore_ascii_case("origin") {
                origin = Some(val);
            } else if name.eq_ignore_ascii_case("content-length") {
                content_length = val.parse::<usize>().map_err(|_| BAD_LENGTH)?;
                if content_length > BODY_LIMIT {
                    return Err(BODY_TOO_LARGE);
                }
            }
        }
    }

    let path = target.split(['?', '#']).next().unwrap_or_default();

    let is_mutation = matches!(method, "POST" | "PUT" | "DELETE");
    if method != "GET" && method != "HEAD" && !(is_mutation && path.starts_with("/api/")) {
        return Err(READ_ONLY);
    }
    if hosts.len() > 1 {
        return Err(DUPLICATE_HOST);
    }
    if !hosts.iter().any(|host| host_is_loopback(host)) {
        return Err(FOREIGN_HOST);
    }
    if is_mutation {
        let host = hosts.first().copied().unwrap_or_default();
        let Some(orig) = origin else {
            return Err(SAME_ORIGIN_REQUIRED);
        };
        if !origin_matches_host(orig, host) {
            return Err(SAME_ORIGIN_REQUIRED);
        }
    }

    Ok(Request {
        method: method.to_owned(),
        path: path.to_owned(),
        head_only: method == "HEAD",
        content_length,
        body: Vec::new(),
    })
}

/// Whether an Origin header names the exact same loopback host and port as the Host header.
fn origin_matches_host(origin: &str, host: &str) -> bool {
    let Some(authority) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    if authority.is_empty()
        || authority.contains('/')
        || authority.contains('?')
        || authority.contains('#')
        || authority.contains('@')
    {
        return false;
    }
    host_is_loopback(authority) && authority.eq_ignore_ascii_case(host)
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
