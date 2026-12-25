//! Runs of the standalone Rust fixtures in `molly-run/fixtures/standalone`, each an atomic task
//! with RED, a test lock and an independent GREEN.

use std::path::{Path, PathBuf};

use molly_run::standalone_suite::{Fixture, fixtures};

use super::files::copy;
use super::{Reply, Run};

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/standalone")
}

pub fn fixture(name: &str) -> Fixture {
    fixtures(&root())
        .expect("the standalone fixtures")
        .into_iter()
        .find(|fixture| fixture.manifest.name == name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
}

/// The answer of a model that sends the reference implementation of the fixture.
pub fn reference(name: &str) -> Reply {
    answer(fixture(name).reply().expect("the reply"))
}

/// A scripted answer. The fake model keeps answers for the whole test process.
pub fn answer(text: String) -> Reply {
    Reply::Answer(Box::leak(text.into_boxed_str()))
}

/// A run of the fixture, with a base commit that has a fixed date.
pub fn run_of(name: &str, run_id: &'static str, ollama: &str) -> Run {
    let fixture = fixture(name);
    let mut run = Run::new(run_id, ollama);
    run.task = fixture.task();
    run.workflow = fixture.workflow();
    for date in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
        run.env
            .push((date.to_owned(), "2026-12-12T12:00:00Z".to_owned()));
    }
    run
}

/// A run of its own copy of the fixture, so a test can change its files or its workflow.
pub fn own_copy(name: &str, run_id: &'static str, ollama: &str) -> Run {
    let mut run = run_of(name, run_id, ollama);
    let dir = run.root.join("fixture");
    copy(&fixture(name).dir, &dir);
    run.task = dir.join("task.json");
    run.workflow = dir.join("workflow.yaml");
    run
}

/// Replace text in a file of a run's own copy of a fixture.
pub fn edit(run: &Run, file: &str, from: &str, to: &str) {
    let path = run.task.with_file_name(file);
    let text = std::fs::read_to_string(&path).expect("the file");
    assert!(text.contains(from), "{file} has no {from:?}");
    std::fs::write(&path, text.replacen(from, to, 1)).expect("write");
}

/// The bundle of a run.
pub fn bundle(run: &Run) -> PathBuf {
    run.root.join("evidence").join(run.run_id)
}

/// A JSON file of the bundle.
pub fn document(run: &Run, path: &str) -> serde_json::Value {
    let bytes = std::fs::read(bundle(run).join(path)).unwrap_or_else(|_| panic!("{path}"));
    serde_json::from_slice(&bytes).expect("json")
}

/// A model server that accepts every connection and never answers, not even a warm-up. It
/// gives no list of models either, like a scripted model.
pub fn silent_model() -> String {
    use std::io::{BufRead as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    std::thread::spawn(move || {
        let held = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        for mut stream in listener.incoming().flatten() {
            let held = std::sync::Arc::clone(&held);
            std::thread::spawn(move || {
                let mut first = String::new();
                let reader = stream.try_clone().map(std::io::BufReader::new);
                if let Ok(mut reader) = reader {
                    let _ = reader.read_line(&mut first);
                }
                if super::is_list(&first) {
                    let _ = write!(stream, "{}", super::list_answer(None));
                    return;
                }
                held.lock().expect("lock").push(stream);
            });
        }
    });
    url
}

/// The journal entries of a run in this phase, with this command when one is named.
pub fn count(journal: &[serde_json::Value], phase: &str, command: Option<&str>) -> usize {
    journal
        .iter()
        .filter(|entry| entry["phase"] == phase)
        .filter(|entry| command.is_none_or(|command| entry["command"] == command))
        .count()
}

/// The stage of a receipt by its name.
pub fn stage<'a>(receipt: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    receipt["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .find(|stage| stage["stage"] == name)
        .unwrap_or_else(|| panic!("no stage {name}"))
}

/// The run as it was when its process died just after the first journal entry that `last`
/// picks: a copy of its state, with the journal cut there and the lease of a dead holder.
pub fn crashed_after(
    name: &str,
    whole: &Run,
    last: impl Fn(&serde_json::Value) -> bool,
    ollama: &str,
) -> Run {
    let mut run = run_of(name, whole.run_id, ollama);
    run.task.clone_from(&whole.task);
    run.workflow.clone_from(&whole.workflow);
    copy(&whole.state(), &run.state());
    let text = std::fs::read_to_string(whole.state().join("journal.jsonl")).expect("journal");
    let mut kept = String::new();
    for line in text.lines() {
        kept.push_str(line);
        kept.push('\n');
        if last(&serde_json::from_str(line).expect("json line")) {
            break;
        }
    }
    assert!(kept.len() < text.len(), "the journal was not cut");
    std::fs::write(run.state().join("journal.jsonl"), kept).expect("journal");
    let path = run.state().join("lease.json");
    let mut lease: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("lease.json")).expect("json");
    lease["released"] = serde_json::Value::Bool(false);
    std::fs::write(&path, lease.to_string()).expect("lease.json");
    run.expire_lease();
    run
}

/// Whether an entry is the `phase` entry of `command`, in `epoch` when one is named.
pub fn is(entry: &serde_json::Value, phase: &str, command: &str, epoch: Option<u64>) -> bool {
    entry["phase"] == phase
        && entry["command"] == command
        && epoch.is_none_or(|epoch| entry["epoch"] == epoch)
}
