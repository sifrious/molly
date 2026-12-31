//! `MOLLY_PROVIDERS` and the real `molly-core run`: a provider the list leaves out is refused
//! before anything connects to it, and a list that allows Ollama changes nothing.

mod support;

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::process::{Output, Stdio};

use serde_json::json;
use support::{FIXED, Reply, Run, fake_ollama};

fn run_under(run: &Run, providers: &str) -> Output {
    run.command()
        .env("MOLLY_PROVIDERS", providers)
        .output()
        .expect("molly-core run")
}

/// Runs the local fixture under `providers` against a port that only counts connections, and
/// gives what the refused run wrote to stderr.
fn refused(run_id: &'static str, providers: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let run = Run::new(run_id, &url);

    let output = run_under(&run, providers);

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(output.stdout.is_empty(), "nothing ran");
    let error = listener.accept().expect_err("nothing connected to Ollama");
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    let _ = std::fs::remove_dir_all(&run.root);
    stderr
}

#[test]
fn a_claude_only_list_refuses_the_local_model_and_never_connects_to_ollama() {
    let stderr = refused("allow-claude-only", "claude");
    assert!(
        stderr.contains("provider_not_allowed:ollama: stage implement asks ollama for model"),
        "{stderr}"
    );
    assert!(
        stderr.contains("MOLLY_PROVIDERS allows only claude-code, anthropic"),
        "{stderr}"
    );
}

#[test]
fn a_value_that_is_not_a_list_stops_the_run_before_it_starts() {
    let stderr = refused("allow-unknown", "claude,mistral");
    assert!(
        stderr.contains("providers_invalid: MOLLY_PROVIDERS names \"mistral\""),
        "{stderr}"
    );
}

#[test]
fn a_list_that_allows_ollama_runs_the_local_model() {
    for (run_id, providers) in [
        ("allow-blank", ""),
        ("allow-both", "claude,ollama"),
        ("allow-anthropic-api-ollama", "anthropic-api,ollama"),
    ] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let run = Run::new(run_id, &model.url);
        let output = run_under(&run, providers);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(model.hits(), 1);
        let _ = std::fs::remove_dir_all(&run.root);
    }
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

/// The dashboard lists local models and answers questions about a run. Under a Claude-only list
/// it connects to no model server, whether the request names Ollama or its `/v1` address.
#[test]
fn the_dashboard_asks_no_provider_the_list_leaves_out() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let ollama = format!("http://{}", listener.local_addr().expect("address"));
    let run = Run::new("allow-serve", &ollama);
    let state = run.root.join("serve-state");
    std::fs::create_dir_all(state.join("asked")).expect("run folder");
    let journal = json!({"type": "run_started", "run_id": "asked", "ts_ms": 1,
        "task": {"id": "t", "title": "T", "description": "D", "authorized_files": ["a.rs"]}});
    std::fs::write(state.join("asked/journal.jsonl"), format!("{journal}\n")).expect("journal");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["serve", "--port", "0", "--state"])
        .arg(&state)
        .arg("--evidence")
        .arg(run.root.join("evidence"))
        .env("MOLLY_HOME", run.molly_home())
        .env("MOLLY_PROVIDERS", "claude")
        .env("OPENAI_API_KEY", "not-a-key")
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

    let models = request(&address, "GET", "/api/models", "");
    assert!(models.contains("\"not_allowed\""), "{models}");

    for (body, provider) in [
        (
            json!({"question": "Why?", "provider": "ollama", "endpoint": ollama}),
            "ollama",
        ),
        (
            json!({"question": "Why?", "provider": "openai_compat", "endpoint": format!("{ollama}/v1/chat/completions")}),
            "ollama",
        ),
        (
            json!({"question": "Why?", "provider": "openai_compat", "endpoint": "https://api.openai.com/v1/chat/completions", "api_key_env": "OPENAI_API_KEY"}),
            "OPENAI_API_KEY",
        ),
    ] {
        let reply = request(&address, "POST", "/api/runs/asked/ask", &body.to_string());
        assert!(
            reply.contains(&format!("provider_not_allowed:{provider}")),
            "{reply}"
        );
    }
    let error = listener.accept().expect_err("nothing connected to Ollama");
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    let _ = std::fs::remove_dir_all(&run.root);
}
