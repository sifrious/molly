//! `molly-core run` under `MOLLY_PROVIDERS` and the Molly env file.
//!
//! The real binary runs on the Milestone 1 fixture, whose workflow is `local-only`: the one
//! provider it can ask is Ollama. The "Ollama" here is a listener that counts connections and
//! answers nothing, so a test can say that Molly never contacted it.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const SECRET: &str = "sk-ant-e2e-secret-0001";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1")
}

fn temp(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "molly-allow-list-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A loopback address that counts the connections made to it and closes each one.
fn counting_listener() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let connections = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&connections);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            counter.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    (url, connections)
}

/// Runs the fixture task from `root` with an empty Molly home, so no env file of this machine
/// is read, and with `MOLLY_PROVIDERS` and `MOLLY_ENV_FILE` as `env` gives them.
fn run(root: &Path, ollama: &str, env: &[(&str, &str)], cwd: Option<&Path>) -> Output {
    let home = root.join("molly-home");
    std::fs::create_dir_all(&home).expect("molly home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_molly-core"));
    command
        .args(["run", "--task"])
        .arg(fixtures().join("task.json"))
        .arg("--workflow")
        .arg(fixtures().join("workflow.yaml"))
        .arg("--evidence")
        .arg(root.join("evidence"))
        .arg("--state")
        .arg(root.join("state"))
        .args(["--ollama", ollama])
        .env_remove("MOLLY_PROVIDERS")
        .env_remove("MOLLY_ENV_FILE")
        .env("MOLLY_HOME", &home);
    for (name, value) in env {
        command.env(name, value);
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    command.output().expect("molly-core runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The run was refused before it started: exit 1, nothing on stdout, no state, no contact.
fn assert_refused(output: &Output, root: &Path, connections: &AtomicUsize, starts: &str) {
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert_eq!(text(&output.stdout).trim(), "", "{stderr}");
    assert!(stderr.starts_with(starts), "{stderr}");
    assert_eq!(connections.load(Ordering::SeqCst), 0, "{stderr}");
    assert!(
        !root.join("state").exists(),
        "a refused run writes no state"
    );
    assert!(!stderr.contains(SECRET), "{stderr}");
}

/// The run started and asked its local model: the listener was contacted and, because it
/// answers nothing, the run ends NOT_RUN (exit 3) as an unreachable Ollama always did.
fn assert_asked_ollama(output: &Output, connections: &AtomicUsize) {
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "{stderr}");
    assert!(connections.load(Ordering::SeqCst) >= 1, "{stderr}");
    assert!(!stderr.contains("provider_excluded"), "{stderr}");
}

#[test]
fn claude_only_refuses_a_local_only_workflow_and_never_contacts_ollama() {
    let root = temp("claude-only");
    let (ollama, connections) = counting_listener();
    let output = run(&root, &ollama, &[("MOLLY_PROVIDERS", "claude")], None);
    assert_refused(
        &output,
        &root,
        &connections,
        "provider_excluded: MOLLY_PROVIDERS in the process environment leaves out provider `ollama` and allows claude-code, anthropic-api.",
    );
}

#[test]
fn unset_and_ollama_only_run_the_local_model_as_before() {
    for (label, env) in [
        ("unset", vec![]),
        ("empty", vec![("MOLLY_PROVIDERS", "")]),
        ("ollama", vec![("MOLLY_PROVIDERS", "ollama")]),
        ("mixed", vec![("MOLLY_PROVIDERS", "claude-code,ollama")]),
    ] {
        let root = temp(label);
        let (ollama, connections) = counting_listener();
        let output = run(&root, &ollama, &env, None);
        assert_asked_ollama(&output, &connections);
    }
}

#[test]
fn an_unknown_provider_id_is_a_named_error_before_anything_runs() {
    let root = temp("unknown");
    let (ollama, connections) = counting_listener();
    let output = run(&root, &ollama, &[("MOLLY_PROVIDERS", SECRET)], None);
    assert_refused(
        &output,
        &root,
        &connections,
        "providers_setting_invalid: entry 1 of MOLLY_PROVIDERS is not a provider id.",
    );
}

#[test]
fn the_env_file_is_read_and_its_values_are_never_printed() {
    let root = temp("env-file");
    let file = root.join("molly.env");
    std::fs::write(
        &file,
        format!("# Claude only\nMOLLY_PROVIDERS=claude\nANTHROPIC_API_KEY={SECRET}\n"),
    )
    .expect("env file");
    let file = file.to_string_lossy().into_owned();
    let (ollama, connections) = counting_listener();
    let output = run(&root, &ollama, &[("MOLLY_ENV_FILE", &file)], None);
    assert_refused(
        &output,
        &root,
        &connections,
        "provider_excluded: MOLLY_PROVIDERS in the Molly env file leaves out provider `ollama`",
    );

    // The same file as `.env` in the Molly home, with no MOLLY_ENV_FILE.
    let root = temp("env-file-home");
    std::fs::create_dir_all(root.join("molly-home")).expect("molly home");
    std::fs::write(root.join("molly-home/.env"), "MOLLY_PROVIDERS=claude\n").expect("env file");
    let (ollama, connections) = counting_listener();
    let output = run(&root, &ollama, &[], None);
    assert_refused(
        &output,
        &root,
        &connections,
        "provider_excluded: MOLLY_PROVIDERS in the Molly env file leaves out provider `ollama`",
    );
}

#[test]
fn the_process_environment_wins_over_the_env_file() {
    let root = temp("process-wins");
    let file = root.join("molly.env");
    std::fs::write(&file, "MOLLY_PROVIDERS=claude\n").expect("env file");
    let file = file.to_string_lossy().into_owned();
    let (ollama, connections) = counting_listener();
    let env = [
        ("MOLLY_ENV_FILE", file.as_str()),
        ("MOLLY_PROVIDERS", "ollama"),
    ];
    let output = run(&root, &ollama, &env, None);
    assert_asked_ollama(&output, &connections);
}

#[test]
fn the_env_file_of_the_workspace_is_never_read() {
    // The current directory is a project with its own `.env`. It says Claude only, and it is
    // not Molly's file: the run starts and asks its local model.
    let root = temp("workspace");
    let workspace = root.join("workspace");
    std::fs::create_dir_all(&workspace).expect("workspace");
    std::fs::write(
        workspace.join(".env"),
        format!("MOLLY_PROVIDERS=claude\nANTHROPIC_API_KEY={SECRET}\n"),
    )
    .expect("workspace .env");
    let (ollama, connections) = counting_listener();
    let output = run(&root, &ollama, &[], Some(&workspace));
    assert_asked_ollama(&output, &connections);

    // Naming it with a relative path is refused, and it is still not read.
    let (ollama, connections) = counting_listener();
    let root = temp("workspace-relative");
    let output = run(
        &root,
        &ollama,
        &[("MOLLY_ENV_FILE", ".env")],
        Some(&workspace),
    );
    assert_refused(
        &output,
        &root,
        &connections,
        "env_file_unreadable: MOLLY_ENV_FILE must be an absolute path.",
    );
}

#[test]
fn a_named_env_file_that_is_missing_stops_the_run() {
    let root = temp("missing-file");
    let missing = root.join("nowhere.env").to_string_lossy().into_owned();
    let (ollama, connections) = counting_listener();
    let output = run(&root, &ollama, &[("MOLLY_ENV_FILE", &missing)], None);
    assert_refused(
        &output,
        &root,
        &connections,
        "env_file_unreadable: the Molly env file could not be read",
    );
    assert!(!text(&output.stderr).contains("nowhere.env"));
}
