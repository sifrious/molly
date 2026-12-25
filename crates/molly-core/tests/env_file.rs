//! The Molly env file and the real `molly-core`: `MOLLY_PROVIDERS` as a line of `.env` in
//! Molly's home, or of the file `MOLLY_ENV_FILE` names. A variable of the process wins, a file
//! that cannot be read stops everything before a provider is contacted, and a `.env` of the
//! working directory or of the repository is never read.
//!
//! Every test gives the binary a home of its own in the temp directory. None reads or writes
//! the home of the account that runs it.

mod support;

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::json;
use support::files::with_own_files;
use support::{FIXED, Reply, Run, fake_ollama};

/// A file that Molly cannot read as a whole: its second line is not `NAME=value`.
const NOT_AN_ENV_FILE: &str = "MOLLY_PROVIDERS=claude\nthis is not a line\n";

/// An empty home for this run, with `file` as its `.env` when there is one.
fn home(run: &Run, file: Option<&str>) -> PathBuf {
    let home = run.root.join("molly-home");
    std::fs::create_dir_all(&home).expect("home");
    if let Some(text) = file {
        std::fs::write(home.join(".env"), text).expect(".env");
    }
    home
}

/// `molly-core run` of the local fixture with this home, and with neither setting in its
/// environment unless the test adds one.
fn command(run: &Run, home: &Path) -> Command {
    let mut command = run.command();
    command
        .env_remove("MOLLY_PROVIDERS")
        .env_remove("MOLLY_ENV_FILE")
        .env("MOLLY_HOME", home);
    command
}

/// What a refused run wrote to stderr. It exits 1, prints nothing on stdout and connects to
/// nothing: its Ollama is a port that only counts connections.
fn refused(run_id: &'static str, prepare: impl FnOnce(&Run) -> Command) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let run = Run::new(run_id, &url);

    let output = prepare(&run).output().expect("molly-core run");

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(output.stdout.is_empty(), "nothing ran");
    let error = listener.accept().expect_err("nothing connected to Ollama");
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    let _ = std::fs::remove_dir_all(&run.root);
    stderr
}

fn finished(output: &Output) -> String {
    format!(
        "{:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn one_line_in_the_file_of_the_home_makes_a_run_claude_only() {
    let stderr = refused("env-file-claude", |run| {
        command(run, &home(run, Some("MOLLY_PROVIDERS=claude\n")))
    });
    assert!(
        stderr.contains("provider_not_allowed:ollama: stage implement asks ollama for model"),
        "{stderr}"
    );
    assert!(
        stderr.contains("MOLLY_PROVIDERS allows only claude-code, anthropic-api"),
        "{stderr}"
    );
}

/// The local model runs as before when nothing is set. The run starts in a folder that has a
/// `.env`, and its repository has one too. Each says `claude` and then has a line that is not
/// a line, so reading either would refuse the run one way or the other.
#[test]
fn with_no_file_and_no_variable_the_local_model_runs_whatever_a_project_env_file_says() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = with_own_files(Run::new("env-file-none", &model.url));
    let project = run.root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    std::fs::write(project.join(".env"), NOT_AN_ENV_FILE).expect(".env");
    std::fs::write(run.task.with_file_name("calc/.env"), NOT_AN_ENV_FILE).expect(".env");

    let output = command(&run, &home(&run, None))
        .current_dir(&project)
        .output()
        .expect("molly-core run");

    assert_eq!(output.status.code(), Some(0), "{}", finished(&output));
    assert_eq!(model.hits(), 1);
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn a_variable_of_the_process_wins_over_the_file() {
    // The file says Claude only and the process allows Ollama: the local model runs.
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("env-file-process-allows", &model.url);
    let output = command(&run, &home(&run, Some("MOLLY_PROVIDERS=claude\n")))
        .env("MOLLY_PROVIDERS", "ollama")
        .output()
        .expect("molly-core run");
    assert_eq!(output.status.code(), Some(0), "{}", finished(&output));
    assert_eq!(model.hits(), 1);
    let _ = std::fs::remove_dir_all(&run.root);

    // The file allows Ollama and the process says Claude only: the run is refused.
    let stderr = refused("env-file-process-refuses", |run| {
        let mut command = command(run, &home(run, Some("MOLLY_PROVIDERS=ollama\n")));
        command.env("MOLLY_PROVIDERS", "claude");
        command
    });
    assert!(stderr.contains("provider_not_allowed:ollama"), "{stderr}");
}

#[test]
fn the_file_molly_env_file_names_is_read_in_place_of_the_one_in_the_home() {
    let stderr = refused("env-file-named", |run| {
        let named = run.root.join("named.env");
        let mut command = command(run, &home(run, Some("MOLLY_PROVIDERS=ollama\n")));
        std::fs::write(&named, "export MOLLY_PROVIDERS=\"claude\" # this account\n")
            .expect("named file");
        command.env("MOLLY_ENV_FILE", named);
        command
    });
    assert!(stderr.contains("provider_not_allowed:ollama"), "{stderr}");
}

#[test]
fn a_file_that_cannot_be_read_stops_the_run_before_it_contacts_a_provider() {
    // A line that is not `NAME=value`, also when the process sets the list itself.
    for (run_id, providers) in [
        ("env-file-invalid", None),
        ("env-file-invalid-set", Some("ollama")),
    ] {
        let stderr = refused(run_id, |run| {
            let mut command = command(run, &home(run, Some(NOT_AN_ENV_FILE)));
            if let Some(providers) = providers {
                command.env("MOLLY_PROVIDERS", providers);
            }
            command
        });
        assert!(
            stderr.starts_with("env_file_invalid: line 2 of the Molly env file has no `=`."),
            "{stderr}"
        );
    }

    // A list in the file that is not a list of providers.
    let stderr = refused("env-file-unknown", |run| {
        command(run, &home(run, Some("MOLLY_PROVIDERS=claude,gemini\n")))
    });
    assert!(
        stderr.starts_with("providers_invalid: MOLLY_PROVIDERS names \"gemini\""),
        "{stderr}"
    );
    assert!(
        stderr.contains("The value is a line of the Molly env file."),
        "{stderr}"
    );

    // MOLLY_ENV_FILE names a file that is not there. The file of the home is not used instead.
    let stderr = refused("env-file-missing", |run| {
        let mut command = command(run, &home(run, Some("MOLLY_PROVIDERS=ollama\n")));
        command.env("MOLLY_ENV_FILE", run.root.join("missing.env"));
        command
    });
    assert!(
        stderr.starts_with("env_file_unreadable: the file MOLLY_ENV_FILE names could not be read"),
        "{stderr}"
    );
    assert!(!stderr.contains("missing.env"), "{stderr}");

    // MOLLY_ENV_FILE is relative, so it would be read from the working directory.
    let stderr = refused("env-file-relative", |run| {
        let mut command = command(run, &home(run, None));
        std::fs::write(run.root.join(".env"), "MOLLY_PROVIDERS=ollama\n").expect(".env");
        command.current_dir(&run.root).env("MOLLY_ENV_FILE", ".env");
        command
    });
    assert!(
        stderr.starts_with("env_file_unreadable: MOLLY_ENV_FILE is not an absolute path."),
        "{stderr}"
    );

    // `.env` in the home is there and is not a file.
    let stderr = refused("env-file-folder", |run| {
        let home = home(run, None);
        std::fs::create_dir(home.join(".env")).expect("a folder");
        command(run, &home)
    });
    assert!(
        stderr.starts_with("env_file_unreadable: .env in Molly's home could not be read"),
        "{stderr}"
    );
}

/// `molly-core serve`, killed when the test ends.
struct Server(std::process::Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn request(address: &str, method: &str, path: &str, body: &str) -> String {
    let mut stream = std::net::TcpStream::connect(address).expect("connect");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("request");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("reply");
    reply
}

/// The dashboard reads the file for each request. Under a file that says Claude only, and then
/// under one it cannot read, it lists no local model and asks none.
#[test]
fn the_dashboard_follows_the_file_and_asks_nothing_under_one_it_cannot_read() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let ollama = format!("http://{}", listener.local_addr().expect("address"));
    let run = Run::new("env-file-serve", &ollama);
    let home = home(&run, Some("MOLLY_PROVIDERS=claude\n"));
    let state = run.root.join("serve-state");
    std::fs::create_dir_all(state.join("asked")).expect("run folder");
    let journal = json!({"type": "run_started", "run_id": "asked", "ts_ms": 1,
        "task": {"id": "t", "title": "T", "description": "D", "authorized_files": ["a.rs"]}});
    std::fs::write(state.join("asked/journal.jsonl"), format!("{journal}\n")).expect("journal");
    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["serve", "--port", "0", "--state"])
        .arg(&state)
        .arg("--evidence")
        .arg(run.root.join("evidence"))
        .env_remove("MOLLY_PROVIDERS")
        .env_remove("MOLLY_ENV_FILE")
        .env("MOLLY_HOME", &home)
        .stdout(Stdio::piped())
        .spawn()
        .expect("serve");
    let mut banner = String::new();
    BufReader::new(child.stdout.take().expect("stdout"))
        .read_line(&mut banner)
        .expect("banner");
    let _server = Server(child);
    let address = banner
        .trim()
        .rsplit("http://")
        .next()
        .expect("address")
        .trim_end_matches('/')
        .to_owned();
    let ask = json!({"question": "Why?", "provider": "ollama", "endpoint": ollama}).to_string();

    let models = request(&address, "GET", "/api/models", "");
    assert!(models.contains("\"not_allowed\""), "{models}");
    assert!(models.contains("provider_not_allowed:ollama"), "{models}");
    let reply = request(&address, "POST", "/api/runs/asked/ask", &ask);
    assert!(reply.contains("provider_not_allowed:ollama"), "{reply}");

    // The file changes while the dashboard runs. The next request reads it again.
    std::fs::write(home.join(".env"), NOT_AN_ENV_FILE).expect(".env");
    let models = request(&address, "GET", "/api/models", "");
    assert!(models.contains("\"not_allowed\""), "{models}");
    assert!(models.contains("env_file_invalid: line 2"), "{models}");
    let reply = request(&address, "POST", "/api/runs/asked/ask", &ask);
    assert!(reply.contains("env_file_invalid: line 2"), "{reply}");

    let error = listener.accept().expect_err("nothing connected to Ollama");
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    let _ = std::fs::remove_dir_all(&run.root);
}
