//! A journal holds the exact reply and the exact diff of a run, with the secrets in them.
//! So whatever prints something from a journal has to go through the redactor. This test
//! puts secrets into every text of a journal and runs every command and every page.

mod support;

use std::io::Write as _;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use support::dashboard::Dashboard;
use support::files::{with_own_files, write_journal};
use support::secrets::{
    PASSWORD_VARIABLE, assert_clean, assert_no_piece, finished, password, token,
};
use support::{Reply, Run, fake_linear, fake_ollama};

const MAIN: &str = include_str!("../src/main.rs");
const RUN: &str = "secret-run";

/// The commands that `main.rs` knows: the first word of every pattern in its `run`.
fn commands() -> Vec<&'static str> {
    let (_, rest) = MAIN.split_once("\nfn run(args: &[&str])").expect("fn run");
    let (body, _) = rest.split_once("\n}\n").expect("its end");
    body.lines()
        .filter_map(|line| line.trim_start().strip_prefix("[\"")?.split('"').next())
        .collect()
}

/// A finished run with both secrets in every text that a model, a command or a person wrote.
fn secret_run(ollama: &str) -> Run {
    let run = with_own_files(Run::new(RUN, ollama));
    let text = format!("first line\n{}\n{}", token(), password());
    let diff = format!("diff --git a/a b/a\n--- a/a\n+++ b/{text}\n+{text}\n");
    let verdict = json!({
        "outcome": "FAIL",
        "blockers": [text],
        "uncertainty": [text],
        "checks": [
            {"check": text, "result": text},
            {"check": "commands", "detail": {"protected_tests_confirmed": [text]}},
        ],
        "commands": [{"cmd": ["sh", "-c", text], "stdout_tail": text, "stderr_tail": text}],
    });
    write_journal(
        &run,
        &finished(&json!({"response": text, "error": text}), &diff, &verdict),
    );
    let task = std::fs::read(&run.task).expect("task.json");
    let mut task: Value = serde_json::from_slice(&task).expect("json");
    for field in ["title", "description"] {
        task[field] = json!(text);
    }
    std::fs::write(run.state().join("task.json"), task.to_string()).expect("task.json");
    run
}

/// Everything that a command writes to its terminal. The process has `environment`.
fn printed(command: &mut Command, environment: &[(&str, String)]) -> String {
    let output = command
        .envs(environment.iter().cloned())
        .output()
        .expect("molly-core");
    let text = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
    assert!(
        text.contains(RUN),
        "the command did not read the run: {text}"
    );
    text
}

/// What `command` prints about the run, in each of its forms.
fn forms(command: &str, run: &Run, environment: &[(&str, String)]) -> Vec<String> {
    match command {
        // These read no run. `verify` is the program that a run asks for a verdict. `seams` reads
        // the seam catalogue and instruction packs, which hold no journal. `settings` and
        // `settings-set` use the settings file, and `journal` reads the saved tasks of an
        // application database and redacts them (`journal_parity.rs` and `journal_golden.rs`).
        // `demo` prints its own fixed text and paths. `bloom-contract` reads a saved task and
        // redacts its prompt and every failure (`bloom_contract.rs`). `turn` refuses every
        // request, and `state quarantine` moves a folder and prints only its paths. `loop` answers from the
        // document on its standard input.
        "--version" | "capabilities" | "call" | "clever" | "verify" | "knowledge" | "ask"
        | "seams" | "settings" | "settings-set" | "journal" | "workspace" | "render" | "demo"
        | "bloom-contract" | "swarf-handoff" | "turn" | "state" | "loop" => Vec::new(),
        // Dry capability discovery and an actual native SQLite transaction do not open a
        // model's run journal. Still exercise their output with the secret environment.
        "pipeline-capabilities" => {
            let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
                .arg(command)
                .envs(environment.iter().cloned())
                .output()
                .expect("pipeline capabilities");
            assert!(
                output.status.success(),
                "capabilities command did not succeed"
            );
            let body: Value = serde_json::from_slice(&output.stdout).expect("capabilities JSON");
            assert_eq!(body["ci_batch"], true);
            assert_eq!(body["review_send_back"], true);
            vec![String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned()]
        }
        "pipeline" => {
            let mut process = Command::new(env!("CARGO_BIN_EXE_molly-core"))
                .arg(command)
                .arg(run.root.join("pipeline-privacy.sqlite"))
                .envs(environment.iter().cloned())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("pipeline");
            process
                .stdin
                .take()
                .expect("pipeline stdin")
                .write_all(br#"{"event":{"event":"claim","worker":"redaction-test"}}"#)
                .expect("write the pipe");
            let output = process.wait_with_output().expect("pipeline exits");
            assert!(output.status.success(), "pipeline did not succeed");
            let body: Value = serde_json::from_slice(&output.stdout).expect("pipeline JSON");
            assert_eq!(body["changed"], false);
            assert!(body["claim"].is_null());
            vec![String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned()]
        }
        // Both read a fixed receipt from an owner-only workspace and never a run journal.
        // A missing workspace is refused, and the refusal is what gets checked here.
        "pipeline-review-hold" | "pipeline-review-send-back" => {
            let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
                .arg(command)
                .arg(run.root.join("no-private-review-workspace"))
                .envs(environment.iter().cloned())
                .stdin(Stdio::null())
                .output()
                .expect("private review command");
            assert!(
                !output.status.success(),
                "{command} accepted a missing workspace"
            );
            assert!(output.stdout.is_empty(), "{command} printed an outcome");
            vec![String::from_utf8_lossy(&output.stderr).into_owned()]
        }
        "run" => vec![
            printed(&mut run.command(), environment),
            printed(run.command().arg("--demo"), environment),
        ],
        "show" => vec![
            printed(&mut run.reader(&["show", RUN]), environment),
            printed(&mut run.reader(&["show", RUN, "--json"]), environment),
        ],
        "serve" => {
            let mut serve = run.reader(&["serve"]);
            let dashboard = Dashboard::start(serve.envs(environment.iter().cloned()));
            let one = [format!("/runs/{RUN}"), format!("/api/runs/{RUN}")];
            let pages = ["/".to_owned(), "/api/runs".to_owned()];
            let answers = pages.iter().chain(&one).map(|path| {
                let answer = dashboard.get(path);
                assert!(answer.starts_with("HTTP/1.1 200 "), "{path}: {answer}");
                assert!(answer.contains(RUN), "{path}: {answer}");
                answer
            });
            answers.collect()
        }
        other => panic!("say in this test how `{other}` prints a run, or that it reads none"),
    }
}

#[test]
fn no_command_and_no_page_prints_a_secret_of_a_journal() {
    let model = fake_ollama(vec![Reply::Hang]);
    let run = secret_run(&model.url);
    let known = [(PASSWORD_VARIABLE, password())];
    for command in commands() {
        for text in forms(command, &run, &known) {
            assert_clean(&text);
        }
        // A process that does not have the variable still finds the token by its shape.
        for text in forms(command, &run, &[]) {
            assert_no_piece(&text, &token());
        }
    }
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn main_still_has_the_commands_that_read_a_run() {
    for command in ["run", "show", "serve"] {
        assert!(commands().contains(&command), "{:?}", commands());
    }
}

/// A comment in a tracker leaves this machine.
#[test]
fn no_comment_shows_a_secret_of_a_journal() {
    let model = fake_ollama(vec![Reply::Hang]);
    let linear = fake_linear(false);
    let mut run = secret_run(&model.url).with_tracker(&linear.url, "tracker-test-key");
    run.env.push((PASSWORD_VARIABLE.to_owned(), password()));
    let (code, summary) = run.once();
    assert_eq!(code, 1, "{summary}");
    let bodies = linear.bodies();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    assert!(bodies[0].contains("[redacted:github_token]"), "{bodies:?}");
    bodies.iter().for_each(|body| assert_clean(body));
    let _ = std::fs::remove_dir_all(&run.root);
}

/// A person copies a request with its header into a task. The word before the token stays.
#[test]
fn a_bearer_token_in_a_task_is_not_shown() {
    let model = fake_ollama(vec![Reply::Hang]);
    let run = secret_run(&model.url);
    let bearer = format!(
        "eyJ{}.{}.{}",
        "a1".repeat(9),
        "b2".repeat(9),
        "c3".repeat(9)
    );
    let task = json!({
        "title": format!("Call it with Bearer {bearer}"),
        "description": format!("Authorization: Bearer {bearer}, and no more"),
    });
    std::fs::write(run.state().join("task.json"), task.to_string()).expect("task.json");
    for command in ["show", "serve"] {
        for text in forms(command, &run, &[]) {
            assert!(
                text.contains("Call it with Bearer [redacted:jwt]"),
                "{text}"
            );
            assert_no_piece(&text, &bearer);
        }
    }
    let view = run.view();
    assert_eq!(
        view["stages"]["task"]["description"],
        "Authorization: Bearer [redacted:jwt], and no more"
    );
    let _ = std::fs::remove_dir_all(&run.root);
}
