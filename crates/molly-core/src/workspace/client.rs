//! The `workspace` subcommands. Each one but `daemon` sends one request to the authority and
//! prints its answer: plain text, or the authority's JSON with `--json`.
//!
//! Exit 0 when the authority did what was asked, 1 when it refused or cannot be reached, and 2
//! for a usage error.

use std::io::{self, BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::journal;
use super::lock;
use super::model::{self, DEFAULT_READY_TIMEOUT_MS, SessionKind, SessionSpec};
use super::protocol::{Command, ErrorCode, Rejection};
use super::pty_posix;
use super::scrollback::DEFAULT_CAPACITY;
use super::{Paths, daemon, read_json};

/// Time a reply may take beyond what the request itself waits for.
const REPLY_MARGIN: Duration = Duration::from_secs(10);

pub fn run(args: &[&str]) -> Result<(String, u8), String> {
    let Some((command, rest)) = args.split_first() else {
        return Err(
            "workspace needs a command: daemon, start, attach, input, resize, signal, \
                    restart, cancel, status, journal or shutdown."
                .to_owned(),
        );
    };
    match *command {
        "daemon" => {
            let options = Options::parse(rest, &["--state"], &[], &[], false)?;
            let state = options.state()?;
            // A daemon that cannot start is not a usage error: say why and exit 1.
            Ok(daemon::serve(&state).map_or_else(
                |message| {
                    eprintln!("{message}");
                    (String::new(), 1)
                },
                |code| (String::new(), code),
            ))
        }
        "start" => start(rest),
        "attach" => attach(rest),
        "input" => {
            let options = Options::parse(
                rest,
                &["--state", "--name", "--data", "--token"],
                &["--json"],
                &[],
                false,
            )?;
            let command = Command::Input {
                name: options.name()?,
                data: options.required("--data")?.to_owned(),
            };
            simple(&options, &command, Duration::ZERO, |answer| {
                format!(
                    "Sent {} bytes to {}.",
                    answer["bytes"],
                    plain(&answer["session"])
                )
            })
        }
        "resize" => {
            let options = Options::parse(
                rest,
                &["--state", "--name", "--cols", "--rows", "--token"],
                &["--json"],
                &[],
                false,
            )?;
            let command = Command::Resize {
                name: options.name()?,
                cols: options.number("--cols")?.ok_or("Missing --cols.")?,
                rows: options.number("--rows")?.ok_or("Missing --rows.")?,
            };
            simple(&options, &command, Duration::ZERO, |answer| {
                let window = &answer["window"];
                format!(
                    "Resized {} to {} columns by {} rows.",
                    plain(&answer["session"]),
                    window["cols"],
                    window["rows"]
                )
            })
        }
        "signal" => {
            let options = Options::parse(
                rest,
                &["--state", "--name", "--signal", "--token"],
                &["--json"],
                &[],
                false,
            )?;
            let signal = options.required("--signal")?;
            if !matches!(signal.trim_start_matches("SIG"), "INT" | "TERM" | "KILL") {
                return Err("--signal must be INT, TERM or KILL.".to_owned());
            }
            let command = Command::Signal {
                name: options.name()?,
                signal: signal.to_owned(),
            };
            simple(&options, &command, Duration::ZERO, |answer| {
                format!(
                    "Sent {} to process group {} of {}.",
                    plain(&answer["signal"]),
                    answer["pgid"],
                    plain(&answer["session"])
                )
            })
        }
        "restart" => {
            let options = Options::parse(
                rest,
                &["--state", "--name", "--ready-timeout-ms", "--token"],
                &["--json"],
                &[],
                false,
            )?;
            let ready_timeout_ms: Option<u64> = options.number("--ready-timeout-ms")?;
            let command = Command::Restart {
                name: options.name()?,
                ready_timeout_ms,
            };
            let wait =
                Duration::from_millis(ready_timeout_ms.unwrap_or(model::MAX_READY_TIMEOUT_MS));
            simple(&options, &command, wait, |answer| {
                let session = &answer["session"];
                let previous = &answer["previous"];
                format!(
                    "Restarted {}: pid {} -> {}, instance {} -> {}, state {}.",
                    plain(&session["name"]),
                    previous["pid"],
                    session["pid"],
                    plain(&previous["instance_id"]),
                    plain(&session["instance_id"]),
                    plain(&session["state"])
                )
            })
        }
        "cancel" => {
            let options = Options::parse(
                rest,
                &["--state", "--name", "--token"],
                &["--json"],
                &[],
                false,
            )?;
            let command = Command::Cancel {
                name: options.name()?,
            };
            simple(&options, &command, Duration::ZERO, |answer| {
                format!(
                    "Canceled {}: process group {} ended{}.",
                    plain(&answer["session"]["name"]),
                    answer["pgid"],
                    if answer["escalated_to_kill"] == true {
                        " after SIGKILL"
                    } else {
                        " after SIGTERM"
                    }
                )
            })
        }
        "status" => {
            let options = Options::parse(
                rest,
                &["--state", "--name", "--token"],
                &["--json"],
                &[],
                false,
            )?;
            let name = options.value("--name").map(str::to_owned);
            simple(
                &options,
                &Command::Status { name },
                Duration::ZERO,
                status_text,
            )
        }
        "journal" => {
            let options = Options::parse(
                rest,
                &["--state", "--name", "--token"],
                &["--json"],
                &[],
                false,
            )?;
            let name = options.value("--name").map(str::to_owned);
            simple(
                &options,
                &Command::Journal { name },
                Duration::ZERO,
                journal_text,
            )
        }
        "shutdown" => {
            let options = Options::parse(rest, &["--state", "--token"], &["--json"], &[], false)?;
            simple(
                &options,
                &Command::Shutdown,
                Duration::from_secs(30),
                |answer| {
                    let stopped = answer["stopped"].as_array().map_or(0, Vec::len);
                    format!("Stopped the workspace authority and {stopped} running sessions.")
                },
            )
        }
        other => Err(format!("Unknown workspace command {}.", flag_name(other))),
    }
}

fn start(args: &[&str]) -> Result<(String, u8), String> {
    let options = Options::parse(
        args,
        &[
            "--state",
            "--name",
            "--kind",
            "--cwd",
            "--worktree",
            "--cols",
            "--rows",
            "--max-scrollback-bytes",
            "--ready-pattern",
            "--ready-timeout-ms",
            "--depends-on",
            "--token",
        ],
        &["--json"],
        &["--depends-on"],
        true,
    )?;
    if options.command.is_empty() {
        return Err("Give the command to run after --.".to_owned());
    }
    let kind = match options.value("--kind") {
        None => SessionKind::Terminal,
        Some(kind) => {
            SessionKind::parse(kind).ok_or("--kind must be terminal, task or service.")?
        }
    };
    let worktree = options.value("--worktree").map(absolute).transpose()?;
    let cwd = match (options.value("--cwd"), &worktree) {
        (Some(cwd), _) => absolute(cwd)?,
        (None, Some(worktree)) => worktree.clone(),
        (None, None) => {
            std::env::current_dir().map_err(|error| format!("No working directory: {error}"))?
        }
    };
    let ready_timeout_ms = options
        .number("--ready-timeout-ms")?
        .unwrap_or(DEFAULT_READY_TIMEOUT_MS);
    let spec = SessionSpec {
        name: options.name()?,
        kind,
        cwd,
        worktree,
        command: options
            .command
            .iter()
            .map(|&part| part.to_owned())
            .collect(),
        cols: options.number("--cols")?.unwrap_or(80),
        rows: options.number("--rows")?.unwrap_or(24),
        max_scrollback_bytes: options
            .number("--max-scrollback-bytes")?
            .unwrap_or(DEFAULT_CAPACITY),
        ready_pattern: options.value("--ready-pattern").map(str::to_owned),
        ready_timeout_ms,
        depends_on: options
            .all("--depends-on")
            .into_iter()
            .map(str::to_owned)
            .collect(),
    };
    // The dependencies and then the readiness pattern may each take the whole timeout.
    let wait = Duration::from_millis(ready_timeout_ms.saturating_mul(2));
    simple(&options, &Command::Start { spec }, wait, |answer| {
        let session = &answer["session"];
        format!(
            "Started {} ({}): pid {}, instance {}, state {}.",
            plain(&session["name"]),
            plain(&session["kind"]),
            session["pid"],
            plain(&session["instance_id"]),
            plain(&session["state"])
        )
    })
}

fn attach(args: &[&str]) -> Result<(String, u8), String> {
    let options = Options::parse(
        args,
        &["--state", "--name", "--follow-ms", "--token"],
        &["--json", "--snapshot"],
        &[],
        false,
    )?;
    let follow_ms: u64 = options.number("--follow-ms")?.unwrap_or(0);
    let command = Command::Attach {
        name: options.name()?,
        follow_ms,
    };
    let paths = Paths::new(&options.state()?);
    let json_output = options.switch("--json");
    let (mut reader, first) =
        match exchange(&paths, &options, &command, Duration::from_millis(follow_ms)) {
            Ok(exchange) => exchange,
            Err(rejection) => return Ok(refused(json_output, &rejection.to_json())),
        };
    if first["ok"] != true {
        return Ok(refused(json_output, &first));
    }
    let show_snapshot = options.switch("--snapshot") || follow_ms == 0;
    let mut stdout = io::stdout();
    if show_snapshot && !json_output {
        let _ = write!(
            stdout,
            "{}",
            first["scrollback"]["text"].as_str().unwrap_or("")
        );
        let _ = stdout.flush();
    }
    let mut followed = String::new();
    let mut detached = Value::Null;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            break;
        };
        if event["event"] == "detached" {
            detached = event;
            break;
        }
        let text = event["text"].as_str().unwrap_or("");
        if json_output {
            followed.push_str(text);
        } else {
            let _ = write!(stdout, "{text}");
            let _ = stdout.flush();
        }
    }
    if !json_output {
        return Ok((String::new(), 0));
    }
    let mut answer = first;
    answer["follow"] = json!({
        "follow_ms": follow_ms,
        "text": followed,
        "reason": detached["reason"],
        "skipped_bytes": detached["skipped_bytes"],
    });
    Ok((answer.to_string(), 0))
}

/// Send one request and print the one answer.
fn simple(
    options: &Options<'_>,
    command: &Command,
    wait: Duration,
    human: impl FnOnce(&Value) -> String,
) -> Result<(String, u8), String> {
    let paths = Paths::new(&options.state()?);
    let json_output = options.switch("--json");
    let answer = match exchange(&paths, options, command, wait) {
        Ok((_, answer)) => answer,
        Err(rejection) => rejection.to_json(),
    };
    if answer["ok"] != true {
        return Ok(refused(json_output, &answer));
    }
    if json_output {
        Ok((answer.to_string(), 0))
    } else {
        Ok((human(&answer), 0))
    }
}

/// A refusal: the JSON on stdout with `--json`, a message on stderr without it. Exit 1.
fn refused(json_output: bool, answer: &Value) -> (String, u8) {
    if json_output {
        (answer.to_string(), 1)
    } else {
        eprintln!("{}: {}", plain(&answer["error"]), plain(&answer["message"]));
        (String::new(), 1)
    }
}

/// Connect, send the request, and read the first answer line.
fn exchange(
    paths: &Paths,
    options: &Options<'_>,
    command: &Command,
    wait: Duration,
) -> Result<(BufReader<UnixStream>, Value), Rejection> {
    let stream = UnixStream::connect(&paths.socket).map_err(|error| unreachable(paths, &error))?;
    let io_error = |error: io::Error| Rejection::new(ErrorCode::Io, error.to_string());
    stream
        .set_read_timeout(Some(wait + REPLY_MARGIN))
        .map_err(io_error)?;
    let token = match options.value("--token") {
        Some(token) => Some(token.to_owned()),
        None => std::fs::read_to_string(&paths.token)
            .ok()
            .map(|token| token.trim().to_owned()),
    };
    (&stream)
        .write_all(command.to_line(token.as_deref()).as_bytes())
        .map_err(io_error)?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(io_error)?;
    let answer = serde_json::from_str(&line).map_err(|_| {
        Rejection::new(
            ErrorCode::Io,
            "The authority closed the connection without an answer.",
        )
    })?;
    Ok((reader, answer))
}

/// Why no authority answered. When `authority.json` names one that no longer holds
/// `authority.lock`, the record is stale: it is rejected and journaled, never trusted.
fn unreachable(paths: &Paths, error: &io::Error) -> Rejection {
    let state = paths.state.display();
    let Some(previous) = read_json(&paths.authority) else {
        return Rejection::new(
            ErrorCode::NoAuthority,
            format!(
                "No workspace authority is running for {state}. Start one with: \
                 molly-core workspace daemon --state {state}"
            ),
        );
    };
    let pid = previous["pid"].as_i64();
    match lock::authority_is_held(&paths.lock) {
        Ok(false) => {
            let pid_running = pid
                .and_then(|pid| i32::try_from(pid).ok())
                .is_some_and(pty_posix::process_exists);
            let _ = journal::append_without_authority(
                &paths.journal,
                "stale_pid_rejected",
                json!({
                    "source": "client",
                    "pid": pid,
                    "previous_authority": previous["instance_id"],
                    "pid_running": pid_running,
                }),
            );
            Rejection::new(
                ErrorCode::StaleAuthority,
                format!(
                    "authority.json in {state} names pid {} (instance {}), and that authority is \
                     not running{}. No session in this workspace is live. Start a new authority \
                     with: molly-core workspace daemon --state {state}",
                    previous["pid"],
                    plain(&previous["instance_id"]),
                    if pid_running {
                        "; the pid now belongs to another process"
                    } else {
                        ""
                    }
                ),
            )
        }
        Ok(true) => Rejection::new(
            ErrorCode::AuthorityUnreachable,
            format!(
                "The authority (pid {}) holds the lock, but its socket refused the connection: {error}",
                previous["pid"]
            ),
        ),
        Err(lock_error) => Rejection::new(
            ErrorCode::Io,
            format!("Cannot check authority.lock: {lock_error}"),
        ),
    }
}

fn status_text(answer: &Value) -> String {
    let one = [answer["session"].clone()];
    let sessions = match answer["sessions"].as_array() {
        Some(sessions) => sessions.as_slice(),
        None => &one,
    };
    let mut lines = vec![format!(
        "Authority {} (pid {}).",
        plain(&answer["authority"]["instance_id"]),
        answer["authority"]["pid"]
    )];
    if sessions.is_empty() {
        lines.push("No sessions.".to_owned());
    }
    for session in sessions {
        let ended = match (&session["exit_code"], &session["exit_signal"]) {
            (Value::Number(code), _) => format!(", exit code {code}"),
            (_, Value::Number(signal)) => format!(", signal {signal}"),
            _ => String::new(),
        };
        let scrollback = &session["scrollback"];
        lines.push(format!(
            "{} ({}): {}{ended}, pid {}, instance {}, scrollback {} of {} bytes, {} dropped.",
            plain(&session["name"]),
            plain(&session["kind"]),
            plain(&session["state"]),
            session["pid"],
            plain(&session["instance_id"]),
            scrollback["retained_bytes"],
            scrollback["capacity_bytes"],
            scrollback["dropped_bytes"]
        ));
    }
    lines.join("\n")
}

fn journal_text(answer: &Value) -> String {
    let events = answer["events"].as_array().map_or(&[][..], Vec::as_slice);
    events
        .iter()
        .map(|event| {
            let mut details = event.clone();
            if let Value::Object(fields) = &mut details {
                for key in ["at_ms", "event", "authority", "session"] {
                    fields.remove(key);
                }
            }
            format!(
                "{} {} {} {details}",
                event["at_ms"],
                plain(&event["event"]),
                plain(&event["session"])
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A JSON string without its quotes; anything else as JSON.
fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// A path as the authority must see it: the authority's working directory is not the client's.
fn absolute(path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|error| format!("No working directory: {error}"))
}

/// The flag as typed, without a value after `=`, which could hold a token.
fn flag_name(arg: &str) -> &str {
    arg.split('=').next().unwrap_or(arg)
}

/// The flags of one subcommand. Every value flag takes the next argument; a switch takes none.
struct Options<'a> {
    values: Vec<(&'a str, &'a str)>,
    switches: Vec<&'a str>,
    command: Vec<&'a str>,
}

impl<'a> Options<'a> {
    fn parse(
        args: &[&'a str],
        values: &[&str],
        switches: &[&str],
        repeatable: &[&str],
        takes_command: bool,
    ) -> Result<Self, String> {
        let mut options = Self {
            values: Vec::new(),
            switches: Vec::new(),
            command: Vec::new(),
        };
        let mut rest = args.iter();
        while let Some(&arg) = rest.next() {
            if arg == "--" && takes_command {
                options.command = rest.copied().collect();
                break;
            }
            if switches.contains(&arg) {
                if options.switches.contains(&arg) {
                    return Err(format!("{arg} is given twice."));
                }
                options.switches.push(arg);
            } else if values.contains(&arg) {
                let Some(&value) = rest.next() else {
                    return Err(format!("{arg} needs a value."));
                };
                if !repeatable.contains(&arg) && options.value(arg).is_some() {
                    return Err(format!("{arg} is given twice."));
                }
                options.values.push((arg, value));
            } else {
                return Err(format!("Unexpected argument {}.", flag_name(arg)));
            }
        }
        Ok(options)
    }

    fn value(&self, name: &str) -> Option<&'a str> {
        self.values
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| *value)
    }

    fn all(&self, name: &str) -> Vec<&'a str> {
        self.values
            .iter()
            .filter(|(known, _)| *known == name)
            .map(|(_, value)| *value)
            .collect()
    }

    fn required(&self, name: &str) -> Result<&'a str, String> {
        self.value(name).ok_or_else(|| format!("Missing {name}."))
    }

    fn switch(&self, name: &str) -> bool {
        self.switches.contains(&name)
    }

    fn state(&self) -> Result<PathBuf, String> {
        absolute(self.required("--state")?)
    }

    fn name(&self) -> Result<String, String> {
        let name = self.required("--name")?;
        if model::valid_name(name) {
            Ok(name.to_owned())
        } else {
            Err(format!(
                "--name must be 1 to {} letters, digits, '.', '_' or '-', and not start with '.'.",
                model::NAME_MAX
            ))
        }
    }

    fn number<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>, String> {
        self.value(name)
            .map(|value| {
                value
                    .parse()
                    .map_err(|_| format!("{name} must be a whole number, not {value}."))
            })
            .transpose()
    }
}
