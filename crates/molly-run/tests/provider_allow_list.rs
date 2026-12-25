//! `SystemProviders` under `MOLLY_PROVIDERS`: the refusal a route or a Tarpit stage gets.
//!
//! The settings of a process are read once from its environment, so each case runs this test
//! binary again as a child with the variable set. Nothing is contacted: a refused provider is
//! never built, and a built one is asked only for its kind.

use std::path::Path;
use std::process::Command;

use molly_provider::ProviderKind;
use molly_run::wiring::{Providers, Refused, SystemProviders};
use molly_run::workflow::load_workflow_v1;

/// Set in the child, so the test knows it is the one that makes the assertions.
const CHILD: &str = "MOLLY_ALLOW_LIST_TEST_CHILD";

/// The contract's full workflow: `mixed`, listing `ollama`, `claude-code` and `anthropic-api`.
fn workflow() -> molly_run::Workflow {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/wave0/fixtures/workflow/full.json");
    load_workflow_v1(&std::fs::read(file).expect("fixture")).expect("loads")
}

/// What `molly-core run` builds for a routed attempt, without the metered setting.
fn get(kind: ProviderKind) -> Result<ProviderKind, Refused> {
    SystemProviders {
        ollama_url: "http://127.0.0.1:9".to_owned(),
        allow_metered: false,
    }
    .get(&workflow(), kind)
    .map(|provider| provider.kind())
}

/// True in the child. In the parent, runs the test `name` again as a child with
/// `MOLLY_PROVIDERS` as given and an empty Molly home, and checks that it ran and passed.
fn in_child(name: &str, providers: Option<&str>) -> bool {
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let home = std::env::temp_dir().join(format!(
        "molly-allow-list-wiring-{name}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&home).expect("molly home");
    let mut command = Command::new(std::env::current_exe().expect("this test binary"));
    command
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, "1")
        .env_remove("MOLLY_PROVIDERS")
        .env_remove("MOLLY_ENV_FILE")
        .env("MOLLY_HOME", &home);
    if let Some(providers) = providers {
        command.env("MOLLY_PROVIDERS", providers);
    }
    let output = command.output().expect("the child runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"), "{stdout}\n{stderr}");
    let _ = std::fs::remove_dir_all(&home);
    false
}

fn assert_excluded(kind: ProviderKind) {
    let refused = get(kind).expect_err("refused");
    // `provider_refused` is what `next` turns into the exit 5 stop `route_refused`.
    assert_eq!(refused.kind(), "provider_refused");
    let starts = format!(
        "provider_excluded: MOLLY_PROVIDERS in the process environment leaves out provider `{}`",
        kind.as_str()
    );
    assert!(
        refused.detail().starts_with(&starts),
        "{}",
        refused.detail()
    );
}

#[test]
fn claude_only_refuses_ollama_by_name_and_builds_claude() {
    if !in_child(
        "claude_only_refuses_ollama_by_name_and_builds_claude",
        Some("claude"),
    ) {
        return;
    }
    assert_excluded(ProviderKind::Ollama);
    assert_eq!(get(ProviderKind::ClaudeCode), Ok(ProviderKind::ClaudeCode));
    // `claude` allows the metered API, and the metered setting still decides.
    assert_eq!(
        get(ProviderKind::AnthropicApi).expect_err("metered").kind(),
        "metered_not_allowed"
    );
}

#[test]
fn ollama_only_refuses_claude_by_name_and_builds_ollama() {
    if !in_child(
        "ollama_only_refuses_claude_by_name_and_builds_ollama",
        Some("ollama"),
    ) {
        return;
    }
    assert_excluded(ProviderKind::ClaudeCode);
    assert_excluded(ProviderKind::AnthropicApi);
    assert_eq!(get(ProviderKind::Ollama), Ok(ProviderKind::Ollama));
}

#[test]
fn unset_builds_every_provider_the_workflow_lists() {
    if !in_child("unset_builds_every_provider_the_workflow_lists", None) {
        return;
    }
    assert_eq!(get(ProviderKind::Ollama), Ok(ProviderKind::Ollama));
    assert_eq!(get(ProviderKind::ClaudeCode), Ok(ProviderKind::ClaudeCode));
    assert_eq!(
        get(ProviderKind::AnthropicApi).expect_err("metered").kind(),
        "metered_not_allowed"
    );
}
