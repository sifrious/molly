//! `MOLLY_PROVIDERS` and the real `molly-core run`: a provider the list leaves out is refused
//! before anything connects to it, and a list that allows Ollama changes nothing.

mod support;

use std::io::ErrorKind;
use std::net::TcpListener;
use std::process::Output;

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
        stderr.contains("MOLLY_PROVIDERS allows only claude-code, anthropic-api"),
        "{stderr}"
    );
}

#[test]
fn a_value_that_is_not_a_list_stops_the_run_before_it_starts() {
    let stderr = refused("allow-unknown", "claude,gemini");
    assert!(
        stderr.contains("providers_invalid: MOLLY_PROVIDERS names \"gemini\""),
        "{stderr}"
    );
}

#[test]
fn a_list_that_allows_ollama_runs_the_local_model() {
    for (run_id, providers) in [("allow-blank", ""), ("allow-both", "claude,ollama")] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let run = Run::new(run_id, &model.url);
        let output = run_under(&run, providers);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(model.hits(), 1);
        let _ = std::fs::remove_dir_all(&run.root);
    }
}
