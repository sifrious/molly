//! How the adapters reach the outside: one HTTP call and one child process. Both are traits
//! so tests supply fakes and recorded replies; the `System*` types are the real ones.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

/// A header name and value. Values may hold a credential: never print or store them.
pub type Header<'a> = (&'a str, &'a str);

/// A finished HTTP exchange. Any status is a response; only no response is a [`TransportError`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Why there was no response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportError {
    Timeout,
    /// The request is too large for this transport to send.
    TooLarge,
    /// Could not connect, resolve or start the program. The text never holds a credential.
    Unreachable(String),
}

/// One HTTP request, JSON in and text out.
pub trait Http: Send + Sync {
    fn get(
        &self,
        url: &str,
        headers: &[Header<'_>],
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError>;

    fn post_json(
        &self,
        url: &str,
        headers: &[Header<'_>],
        body: &Value,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError>;
}

/// The real transport: `ureq` for plain loopback `http://`, `curl` for `https://` (see
/// `http_curl.rs` for why). Never follows a redirect.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemHttp;

impl SystemHttp {
    fn http(
        method: &str,
        url: &str,
        headers: &[Header<'_>],
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        let agent = ureq::AgentBuilder::new().redirects(0).build();
        let mut request = agent.request(method, url).timeout(timeout);
        for (name, value) in headers {
            request = request.set(name, value);
        }
        let result = match body {
            Some(body) => request.send_json(body.clone()),
            None => request.call(),
        };
        let response = match result {
            Ok(response) => response,
            Err(ureq::Error::Status(_, response)) => response,
            Err(ureq::Error::Transport(error)) => {
                let text = error.to_string();
                return Err(if text.contains("timed out") || text.contains("timeout") {
                    TransportError::Timeout
                } else {
                    TransportError::Unreachable(crate::text::scrub(&text))
                });
            }
        };
        let status = response.status();
        let headers = response
            .headers_names()
            .into_iter()
            .filter_map(|name| {
                response
                    .header(&name)
                    .map(|value| (name.to_ascii_lowercase(), value.to_owned()))
            })
            .collect();
        let body = response
            .into_string()
            .map_err(|error| TransportError::Unreachable(crate::text::scrub(&error.to_string())))?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }

    fn dispatch(
        method: &str,
        url: &str,
        headers: &[Header<'_>],
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        if url.starts_with("https://") {
            crate::http_curl::request(method, url, headers, body, timeout)
        } else {
            Self::http(method, url, headers, body, timeout)
        }
    }
}

impl Http for SystemHttp {
    fn get(
        &self,
        url: &str,
        headers: &[Header<'_>],
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        Self::dispatch("GET", url, headers, None, timeout)
    }

    fn post_json(
        &self,
        url: &str,
        headers: &[Header<'_>],
        body: &Value,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        Self::dispatch("POST", url, headers, Some(body), timeout)
    }
}

/// What a child process left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessOutput {
    /// The exit code, or `None` when a signal ended the process.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// The most bytes kept from one output stream of a child process.
pub const MAX_STREAM_BYTES: usize = 16 * 1024 * 1024;

/// A program to run: the arguments, the working directory and the environment.
#[derive(Clone, Debug, Default)]
pub struct Invocation {
    pub program: String,
    pub args: Vec<String>,
    /// The child's working directory; `None` keeps the parent's.
    pub cwd: Option<PathBuf>,
    /// Start the child with an empty environment, then add `env`. An allow-list, not a deny-list.
    pub env_clear: bool,
    /// Added to the child's environment. Not secrets.
    pub env: Vec<(String, String)>,
    /// Removed from the child's environment (when `env_clear` is false).
    pub env_remove: Vec<String>,
}

/// Why no output came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    /// The program is not installed or could not start.
    NotFound(String),
    Timeout,
    /// A stream held more than [`MAX_STREAM_BYTES`].
    TooLarge,
}

/// Runs one child process with `stdin` written to it.
pub trait Runner: Send + Sync {
    fn run(
        &self,
        command: &Invocation,
        stdin: &str,
        timeout: Duration,
    ) -> Result<ProcessOutput, RunError>;
}

/// The real runner: `std::process`. The child leads its own process group. The whole group is
/// killed at the timeout and again when the child exits, so no descendant outlives the call or
/// holds a stream open past the deadline. Each stream is capped at [`MAX_STREAM_BYTES`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemRunner;

/// Sends SIGKILL to the process group `pgid`. `unsafe` is forbidden here, so this uses `kill(1)`.
fn kill_group(pgid: u32) {
    let _ = Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{pgid}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

impl Runner for SystemRunner {
    fn run(
        &self,
        command: &Invocation,
        stdin: &str,
        timeout: Duration,
    ) -> Result<ProcessOutput, RunError> {
        let mut process = Command::new(&command.program);
        process
            .args(&command.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        if let Some(cwd) = &command.cwd {
            process.current_dir(cwd);
        }
        if command.env_clear {
            process.env_clear();
        }
        for name in &command.env_remove {
            process.env_remove(name);
        }
        for (name, value) in &command.env {
            process.env(name, value);
        }
        let mut child = process
            .spawn()
            .map_err(|error| RunError::NotFound(error.kind().to_string()))?;
        let pgid = child.id();
        let deadline = Instant::now() + timeout;

        let mut input = child.stdin.take();
        let bytes = stdin.as_bytes().to_vec();
        let writer = std::thread::spawn(move || {
            if let Some(input) = input.as_mut() {
                let _ = input.write_all(&bytes);
            }
            drop(input);
        });
        let out_rx = drain(child.stdout.take());
        let err_rx = drain(child.stderr.take());

        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() >= deadline => {
                    kill_group(pgid);
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunError::Timeout);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(error) => {
                    kill_group(pgid);
                    return Err(RunError::NotFound(error.kind().to_string()));
                }
            }
        };
        // The child is done. Anything it left running goes now, so the streams reach their end.
        kill_group(pgid);
        let _ = writer.join();
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_secs(1));
        let stdout = out_rx.recv_timeout(wait).map_err(|_| RunError::Timeout)??;
        let stderr = err_rx.recv_timeout(wait).map_err(|_| RunError::Timeout)??;
        Ok(ProcessOutput {
            code: status.code(),
            stdout,
            stderr,
        })
    }
}

/// Reads a child's stream on a thread. Keeps the first [`MAX_STREAM_BYTES`]; the rest is read and
/// dropped so the child never blocks on a full pipe, and the result is [`RunError::TooLarge`].
fn drain<R: Read + Send + 'static>(stream: Option<R>) -> mpsc::Receiver<Result<String, RunError>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let mut too_large = false;
        if let Some(mut stream) = stream {
            let _ = (&mut stream)
                .take(MAX_STREAM_BYTES as u64 + 1)
                .read_to_end(&mut text);
            if text.len() > MAX_STREAM_BYTES {
                too_large = true;
                let _ = std::io::copy(&mut stream, &mut std::io::sink());
            }
        }
        let _ = tx.send(if too_large {
            Err(RunError::TooLarge)
        } else {
            Ok(String::from_utf8_lossy(&text).into_owned())
        });
    });
    rx
}
