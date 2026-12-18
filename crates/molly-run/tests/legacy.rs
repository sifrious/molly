//! Run directories from before the journal was the only record can still be read. The two
//! runs under `fixtures/old-layout/` were written by `molly-core` at that time.

mod reworded;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use molly_run::durable::now_ms;
use molly_run::{entry, legacy, view};
use serde_json::{Value, json};

const RUNS: [&str; 2] = ["old-repaired", "old-interrupted"];

fn fixture(run: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/old-layout/state")
        .join(run)
}

fn json_file(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("file")).expect("json")
}

/// Every file under `dir` with its bytes.
fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(contents(&path));
        } else {
            found.insert(path.clone(), std::fs::read(&path).expect("bytes"));
        }
    }
    found
}

/// A copy of one fixture, in a directory with the run's own name, for a test to change.
struct Copy(PathBuf);

impl Copy {
    fn new(run: &str, label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "molly-legacy-{label}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        for (path, bytes) in contents(&fixture(run)) {
            let to = root
                .join(run)
                .join(path.strip_prefix(fixture(run)).expect("inside"));
            std::fs::create_dir_all(to.parent().expect("parent")).expect("dir");
            std::fs::write(to, bytes).expect("copy");
        }
        Self(root)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_concluded_old_run_gives_the_view_that_its_files_gave() {
    for run in RUNS {
        let dir = fixture(run);
        let before = contents(&dir);
        let old = legacy::read(&dir, run).expect("reads").expect("old layout");
        let state = json_file(&dir.join("run.json"));

        assert_eq!(view::status(&old.entries), state["status"], "{run}");
        assert_eq!(
            view::conclusion(&old.entries),
            Some(state["result"].clone())
        );
        let started = view::started(&old.entries).expect("started");
        assert_eq!(started["task_sha256"], state["task_sha256"]);
        assert_eq!(started["workflow_sha256"], state["workflow_sha256"]);
        let (base, trusted) = view::base(&old.entries).expect("base");
        assert_eq!(base, state["base"]);
        assert_eq!(trusted, state["trusted"]);

        let receipts = view::receipts(&old.entries);
        for (name, receipt) in &receipts {
            let path = dir.join("receipts").join(format!("{name}.json"));
            let mut written = json_file(&path);
            if name.starts_with("interrupted-") {
                let text = std::fs::read_to_string(&path).expect("receipt");
                written = serde_json::from_str(&reworded::note(&text)).expect("json");
                // The model is the workflow's, so the record no longer repeats it.
                written.as_object_mut().expect("object").remove("model");
            }
            assert_eq!(receipt, &written, "{run} {name}");
        }
        let files = std::fs::read_dir(dir.join("receipts")).expect("receipts");
        assert_eq!(receipts.len(), files.count(), "{run}");

        let checkpoints = std::fs::read_to_string(dir.join("checkpoints.jsonl")).expect("log");
        let lines: Vec<Value> = checkpoints
            .lines()
            .map(|line| serde_json::from_str(line).expect("json"))
            .collect();
        assert_eq!(old.timeline, lines, "{run}");
        assert_eq!(contents(&dir), before, "{run}: reading changed a file");
    }
}

/// A crash between the journal's conclusion and the next save of `run.json` left the two
/// files disagreeing.
#[test]
fn the_journal_is_right_when_run_json_still_says_running() {
    let copy = Copy::new("old-repaired", "disagree");
    let dir = copy.0.join("old-repaired");
    let mut state = json_file(&dir.join("run.json"));
    state["status"] = json!("running");
    state["concluded"] = json!(false);
    state.as_object_mut().expect("object").remove("result");
    std::fs::write(dir.join("run.json"), state.to_string()).expect("edit");

    let old = legacy::read(&dir, "old-repaired")
        .expect("reads")
        .expect("old layout");
    assert_eq!(view::status(&old.entries), "succeeded");
    assert_eq!(
        view::conclusion(&old.entries).expect("concluded")["verdict"],
        "PASS"
    );
}

#[test]
fn an_unfinished_old_run_has_no_conclusion() {
    let copy = Copy::new("old-interrupted", "unfinished");
    let dir = copy.0.join("old-interrupted");
    let journal = std::fs::read_to_string(dir.join("journal.jsonl")).expect("journal");
    let sent: String = journal.split_inclusive('\n').take(2).collect();
    std::fs::write(dir.join("journal.jsonl"), sent).expect("cut");

    let old = legacy::read(&dir, "old-interrupted")
        .expect("reads")
        .expect("old layout");
    assert_eq!(view::conclusion(&old.entries), None);
    assert_eq!(view::status(&old.entries), "running");
}

#[test]
fn an_old_directory_without_a_journal_is_named_and_left_alone() {
    let copy = Copy::new("old-repaired", "pilot");
    let dir = copy.0.join("old-repaired");
    std::fs::remove_file(dir.join("journal.jsonl")).expect("remove");
    let before = contents(&dir);

    let error = legacy::read(&dir, "old-repaired").expect_err("holds no run");
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    let text = error.to_string();
    assert!(text.contains(&*dir.to_string_lossy()), "{text}");
    assert!(text.contains("has no journal.jsonl"), "{text}");
    assert_eq!(contents(&dir), before);
}

#[test]
fn a_damaged_old_journal_is_refused() {
    let copy = Copy::new("old-repaired", "damaged");
    let dir = copy.0.join("old-repaired");
    let path = dir.join("journal.jsonl");
    let text = std::fs::read_to_string(&path).expect("journal");
    std::fs::write(
        &path,
        text.replace("\"verdict\":\"PASS\"", "\"verdict\":\"FAIL\""),
    )
    .expect("edit");
    let error = legacy::read(&dir, "old-repaired").expect_err("edited");
    assert!(error.to_string().contains("journal_corrupt"), "{error}");
}

#[test]
fn a_directory_without_any_old_file_is_not_an_old_run() {
    let copy = Copy::new("old-repaired", "new");
    let dir = copy.0.join("old-repaired");
    std::fs::remove_file(dir.join("run.json")).expect("remove");
    std::fs::remove_file(dir.join("checkpoints.jsonl")).expect("remove");
    assert!(
        legacy::read(&dir, "old-repaired").expect("reads").is_some(),
        "receipts/ alone marks an old run"
    );
    std::fs::remove_dir_all(dir.join("receipts")).expect("remove");
    assert!(legacy::read(&dir, "old-repaired").expect("reads").is_none());
    assert!(
        legacy::read(&dir.join("missing"), "missing")
            .expect("reads")
            .is_none()
    );
}

#[test]
fn an_old_file_next_to_a_new_journal_does_not_make_the_run_old() {
    let copy = Copy::new("old-repaired", "stray");
    let dir = copy.0.join("old-repaired");
    for phase in ["lease_acquired", "lease_recovered"] {
        let line = entry::seal(json!({"phase": phase}), 0, 1, 1000, "");
        std::fs::write(dir.join("journal.jsonl"), format!("{line}\n")).expect("journal");
        assert!(
            legacy::read(&dir, "old-repaired").expect("reads").is_none(),
            "{phase}"
        );
    }
}
