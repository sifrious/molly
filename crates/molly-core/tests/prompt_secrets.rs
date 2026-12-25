//! What a model is sent holds no secret, and a run stops before it sends a file that would lose
//! one.

mod support;

use serde_json::{Value, json};
use support::files::with_own_files;
use support::secrets::{assert_clean, password, token};
use support::{Reply, Run, fake_ollama};

/// A run whose repository has the password in its `.env`, and both secrets in `file`.
fn run_with_secrets(run_id: &'static str, ollama: &str, file: &str) -> Run {
    let run = with_own_files(Run::new(run_id, ollama));
    let repository = run.task.with_file_name("calc");
    std::fs::write(
        repository.join(".env"),
        format!("STORE_PASSWORD={}\n", password()),
    )
    .expect(".env");
    let path = repository.join(file);
    let source = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(&path, format!("{source}// {} {}\n", token(), password())).expect("secrets");
    run
}

/// The name of the test file that the prompt of this task shows.
fn shown_test(run: &Run) -> String {
    let tests = run.task.with_file_name("calc/tests");
    let entry = std::fs::read_dir(tests)
        .expect("tests")
        .next()
        .expect("a test");
    format!(
        "tests/{}",
        entry.expect("entry").file_name().to_string_lossy()
    )
}

#[test]
fn a_prompt_masks_the_secrets_of_the_repository() {
    let ollama = fake_ollama(vec![Reply::Answer("no code")]);
    let test = shown_test(&with_own_files(Run::new("prompt-names", &ollama.url)));
    let run = run_with_secrets("prompt-masked", &ollama.url, &test);
    run.once();
    let prompts = ollama.prompts.lock().expect("lock").clone();
    assert!(!prompts.is_empty());
    for prompt in &prompts {
        assert!(
            prompt.contains("// [redacted:github_token] [redacted:STORE_PASSWORD]\n"),
            "{prompt}"
        );
        assert_clean(prompt);
    }
    let recorded = std::fs::read_to_string(run.state().join("prompts.jsonl")).expect("prompts");
    assert_clean(&recorded);
    let attempts = prompts.len();
    // The digest is of the prompt as composed, so the same run is found again and asks nothing.
    run.once();
    assert_eq!(ollama.hits(), attempts);
}

#[test]
fn a_file_that_would_lose_a_secret_is_never_sent() {
    let ollama = fake_ollama(vec![Reply::Answer("no code")]);
    let run = run_with_secrets("prompt-refused", &ollama.url, "src/lib.rs");
    let (code, document) = run.once();
    let error = document["stderr"].as_str().unwrap_or_default();
    assert_ne!(code, 0);
    assert!(
        error.contains("authorized_file_has_secret: src/lib.rs"),
        "{document}"
    );
    assert_clean(error);
    assert_eq!(ollama.hits() + ollama.warmups(), 0);
}

#[test]
fn every_file_that_the_model_may_change_is_checked() {
    let ollama = fake_ollama(vec![Reply::Answer("no code")]);
    let run = run_with_secrets("prompt-second", &ollama.url, "src/extra.rs");
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&run.task).expect("task")).expect("json");
    task["authorized_files"] = json!(["src/lib.rs", "src/extra.rs"]);
    std::fs::write(&run.task, task.to_string()).expect("task");
    let (code, document) = run.once();
    let error = document["stderr"].as_str().unwrap_or_default();
    assert_ne!(code, 0);
    assert!(
        error.contains("authorized_file_has_secret: src/extra.rs"),
        "{document}"
    );
    assert_clean(error);
    assert_eq!(ollama.hits() + ollama.warmups(), 0);
}
