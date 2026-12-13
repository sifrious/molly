#[path = "../../tests/support/reworded.rs"]
mod reworded;

use molly_run::command::Command;
use molly_run::entry;
use molly_verify::sha256_hex;

use super::*;

#[test]
fn run_ids_cannot_escape_the_state_root() {
    let sources = Sources {
        state: PathBuf::from("/nonexistent-state"),
        evidence: PathBuf::from("/nonexistent-evidence"),
    };
    assert!(run_view(&sources, "../etc").is_none());
    assert!(run_view(&sources, "a/b").is_none());
    assert!(run_view(&sources, "").is_none());
}

fn scratch(label: &str) -> (Sources, PathBuf) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let root = std::env::temp_dir().join(format!(
        "molly-dash-unit-{label}-{}-{nanos}",
        std::process::id()
    ));
    let state = root.join("state");
    std::fs::create_dir_all(&state).expect("state");
    (
        Sources {
            state,
            evidence: root.join("evidence"),
        },
        root,
    )
}

/// Write a run directory whose journal holds `bodies`, all from epoch 1.
fn plant_run(dir: &Path, bodies: &[Value]) {
    let mut text = String::new();
    let mut previous = String::new();
    for (seq, body) in bodies.iter().enumerate() {
        let line = entry::seal(body.clone(), seq, 1, 1000 + seq as u64, &previous).to_string();
        previous = sha256_hex(line.as_bytes());
        text.push_str(&line);
        text.push('\n');
    }
    std::fs::create_dir_all(dir).expect("run dir");
    std::fs::write(dir.join("journal.jsonl"), text).expect("journal");
}

fn started() -> Value {
    json!({"phase": "started", "task_sha256": "t", "workflow_sha256": "w"})
}

fn frozen() -> Value {
    json!({"phase": "base_frozen", "base": "c1"})
}

fn concluded() -> Value {
    let result = json!({"verdict": "FAIL", "attempts": 2, "failed_attempts": 2, "model_requests": 2, "prompt_tokens": 200, "completion_tokens": 20, "wall_ms": 9});
    entry::result(&Command::Conclude, &result)
}

/// The list of unreadable files with one file in it.
fn unreadable(path: &Path, why: &str) -> Value {
    json!([{"file": path.to_string_lossy(), "why": why}])
}

fn old_layout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/old-layout")
}

/// `output/*.show.json` is what the dashboard's JSON view was when `molly-core` wrote
/// these runs. `unreadable` came later. Every file of these runs can be read.
#[test]
fn an_old_run_still_gives_the_same_view() {
    let root = old_layout();
    let sources = Sources {
        state: root.join("state"),
        evidence: root.join("evidence"),
    };
    for run in ["old-repaired", "old-interrupted"] {
        let path = root.join(format!("output/{run}.show.json"));
        let mut shown = std::fs::read_to_string(path).expect("recorded");
        if run == "old-interrupted" {
            shown = reworded::note(&shown);
        }
        let mut shown: Value = serde_json::from_str(&shown).expect("json");
        shown["unreadable"] = json!([]);
        let view = run_view(&sources, run).expect("view");
        for (stage, value) in shown["stages"].as_object().expect("object") {
            for (field, value) in value.as_object().into_iter().flatten() {
                let found = &view["stages"][stage][field];
                assert!(found == value, "{run}: stages.{stage}.{field} differs");
            }
        }
        for (field, value) in shown.as_object().expect("object") {
            assert!(&view[field] == value, "{run}: {field} differs");
        }
        assert!(view == shown, "{run}: a field was added");
    }

    let listed = list_runs(&sources);
    assert_eq!(listed.len(), 2);
    let repaired = listed
        .iter()
        .find(|run| run["run_id"] == "old-repaired")
        .expect("listed");
    assert_eq!(repaired["status"], "succeeded");
    assert_eq!(repaired["concluded"], true);
    assert_eq!(repaired["verdict"], "PASS");
    assert_eq!(repaired["attempts"], 2);
    assert_eq!(repaired["title"], "Fix add so it returns the sum");
}

#[test]
fn an_old_run_without_a_journal_is_not_listed() {
    let (sources, root) = scratch("pilot");
    let dir = sources.state.join("pilot");
    std::fs::create_dir_all(dir.join("receipts")).expect("dir");
    let state = r#"{"status":"succeeded","concluded":true}"#;
    std::fs::write(dir.join("run.json"), state).expect("run.json");
    assert!(list_runs(&sources).is_empty());
    assert!(run_view(&sources, "pilot").is_none());
    let after = std::fs::read_to_string(dir.join("run.json")).expect("run.json");
    assert_eq!(after, state);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_run_is_listed_from_its_journal() {
    let (sources, root) = scratch("listed");
    plant_run(
        &sources.state.join("done"),
        &[started(), frozen(), concluded()],
    );
    std::fs::write(
        sources.state.join("done/task.json"),
        r#"{"title":"A task"}"#,
    )
    .expect("task");
    plant_run(&sources.state.join("busy"), &[started(), frozen()]);
    // A process has just made the directory and has not written its journal yet.
    std::fs::create_dir_all(sources.state.join("new/work")).expect("dir");
    std::fs::write(sources.state.join("new/task.json"), "{}").expect("task");

    let listed = list_runs(&sources);
    let find = |id: &str| listed.iter().find(|run| run["run_id"] == id);
    assert_eq!(
        find("done"),
        Some(
            &json!({"run_id": "done", "title": "A task", "status": "failed", "concluded": true, "verdict": "FAIL", "attempts": 2, "created_at_ms": 1000, "updated_at_ms": 1002, "unreadable": []})
        )
    );
    assert_eq!(
        find("busy"),
        Some(
            &json!({"run_id": "busy", "title": "", "status": "running", "concluded": false, "verdict": null, "attempts": null, "created_at_ms": 1000, "updated_at_ms": 1001, "unreadable": []})
        )
    );
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(run_view(&sources, "new").is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_unfinished_run_has_stages_and_a_timeline_but_no_result() {
    let (sources, root) = scratch("busy");
    let ask = Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: "p".to_owned(),
    };
    let reply =
        json!({"response": "code", "prompt_tokens": 100, "completion_tokens": 10, "request_ms": 4});
    plant_run(
        &sources.state.join("busy"),
        &[
            started(),
            frozen(),
            entry::intent(&ask),
            entry::result(&ask, &reply),
        ],
    );
    let workflow =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1/workflow.yaml");
    std::fs::copy(workflow, sources.state.join("busy/workflow.yaml")).expect("workflow");

    let view = run_view(&sources, "busy").expect("view");
    assert_eq!(view["status"], "running");
    assert_eq!(view["concluded"], false);
    assert_eq!(view["result"]["verdict"], Value::Null);
    assert_eq!(view["result"]["resumed"], Value::Null);
    assert_eq!(view["stages"]["task"]["base"], "c1");
    assert_eq!(view["stages"]["task"]["workflow"], "m1-bug-repair");
    let attempt = &view["stages"]["model"]["attempts"][0];
    assert_eq!(attempt["model"], "nemotron-3.5-super:120b-a12b-nvfp4");
    assert_eq!(attempt["response"], "code");
    assert_eq!(attempt["prompt_tokens"], 100);
    assert_eq!(
        view["timeline"][0],
        json!({"seq": 0, "epoch": 1, "t_ms": 0, "event": "run.started"})
    );
    let events: Vec<&str> = view["timeline"]
        .as_array()
        .expect("timeline")
        .iter()
        .filter_map(|line| line["event"].as_str())
        .collect();
    assert!(events.contains(&"model.receipt"), "{events:?}");
    assert_eq!(view["evidence"]["present"], false);
    let _ = std::fs::remove_dir_all(root);
}

/// A damaged journal is shown as that. Leaving the run out would hide the damage.
#[test]
fn a_run_with_a_damaged_journal_is_shown_as_damaged() {
    let (sources, root) = scratch("damaged");
    let dir = sources.state.join("damaged");
    plant_run(&dir, &[started(), frozen(), concluded()]);
    let path = dir.join("journal.jsonl");
    let text = std::fs::read_to_string(&path).expect("journal");
    std::fs::write(&path, text.replace("FAIL", "PASS")).expect("edit");
    let named = unreadable(
        &path,
        "journal_corrupt at seq 2: result digest does not match",
    );

    let listed = list_runs(&sources);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["status"], "journal_corrupt");
    assert_eq!(listed[0]["concluded"], false);
    assert_eq!(listed[0]["verdict"], Value::Null);
    assert_eq!(listed[0]["unreadable"], named);
    let view = run_view(&sources, "damaged").expect("view");
    assert_eq!(view["status"], "journal_corrupt");
    assert_eq!(view["concluded"], false);
    assert_eq!(view["result"]["verdict"], Value::Null);
    assert_eq!(view["timeline"], json!([]));
    assert_eq!(view["unreadable"], named);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn list_runs_skips_symlinks_and_matches_ids_case_sensitively() {
    let (sources, root) = scratch("case");
    plant_run(&sources.state.join("good-run"), &[started()]);
    plant_run(&sources.state.join("UPPER"), &[started()]);
    std::os::unix::fs::symlink(
        sources.state.join("good-run"),
        sources.state.join("r-symlink"),
    )
    .expect("symlink");

    let listed = list_runs(&sources);
    let ids: Vec<&str> = listed
        .iter()
        .filter_map(|run| run["run_id"].as_str())
        .collect();
    assert_eq!(ids, ["good-run"], "{ids:?}");
    assert!(run_view(&sources, "good-run").is_some());
    assert!(
        run_view(&sources, "r-symlink").is_none(),
        "a symlinked run dir must not be opened"
    );
    assert!(
        run_view(&sources, "upper").is_none(),
        "upper must not open UPPER on a case-insensitive filesystem"
    );
    assert!(run_view(&sources, "UPPER").is_none());
    let _ = std::fs::remove_dir_all(root);
}

/// A run with two checked patches, the second one by its second process, and the
/// `candidate.diff` that its evidence hands out.
fn plant_patches(sources: &Sources, handed_out: Option<&str>) -> PathBuf {
    let checked = |attempt: usize, diff: &str| {
        let command = Command::Verify {
            attempt,
            diff_sha256: sha256_hex(diff.as_bytes()),
        };
        entry::result(&command, &json!({"diff": diff, "verdict": {}}))
    };
    let dir = sources.state.join("patched");
    plant_run(
        &dir,
        &[started(), checked(1, "first"), checked(2, "second")],
    );
    let work = dir.join("work/verify-002-e1");
    std::fs::create_dir_all(&work).expect("work");
    std::fs::write(work.join("candidate.diff"), "second").expect("exact patch");
    let evidence = sources.evidence.join("patched");
    std::fs::create_dir_all(&evidence).expect("evidence");
    if let Some(diff) = handed_out {
        std::fs::write(evidence.join("candidate.diff"), diff).expect("candidate.diff");
    }
    work.join("candidate.diff")
}

#[test]
fn a_patch_that_is_not_the_checked_one_is_warned_about() {
    let (sources, root) = scratch("patched");
    let exact = plant_patches(&sources, Some("first"));
    let line = |place: &str| {
        Some(format!(
            "evidence.warn: candidate.diff is not the exact patch that was checked: a secret in it was replaced, or the file was changed. Do not apply it. The exact patch is {place}"
        ))
    };
    assert_eq!(
        changed_patch(&sources, "patched"),
        line(&exact.display().to_string())
    );
    let journal = sources.state.join("patched/journal.jsonl");
    let in_the_journal = line(&format!(
        "result.diff of the last \"verify\" result in {}",
        journal.display()
    ));
    std::fs::write(&exact, "another").expect("change");
    assert_eq!(changed_patch(&sources, "patched"), in_the_journal);
    std::fs::remove_file(&exact).expect("remove");
    assert_eq!(changed_patch(&sources, "patched"), in_the_journal);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_checked_patch_is_not_warned_about() {
    for handed_out in [Some("second"), None] {
        let (sources, root) = scratch("checked");
        plant_patches(&sources, handed_out);
        assert_eq!(changed_patch(&sources, "patched"), None);
        let _ = std::fs::remove_dir_all(root);
    }
    let (sources, root) = scratch("unchecked");
    plant_run(&sources.state.join("new"), &[started(), frozen()]);
    for id in ["new", "missing", "../new"] {
        assert_eq!(changed_patch(&sources, id), None, "{id}");
    }
    let _ = std::fs::remove_dir_all(root);
}

/// A finished run with every file that the dashboard reads.
fn plant_whole(label: &str) -> (Sources, PathBuf) {
    let (sources, root) = scratch(label);
    let (run, evidence) = (sources.state.join("whole"), sources.evidence.join("whole"));
    plant_run(&run, &[started(), frozen(), concluded()]);
    std::fs::create_dir_all(&evidence).expect("evidence");
    let workflow =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1/workflow.yaml");
    std::fs::copy(workflow, run.join("workflow.yaml")).expect("workflow");
    for (path, text) in [
        (run.join("task.json"), r#"{"title":"A task"}"#),
        (
            evidence.join("pack.json"),
            r#"{"strategy":"lexical","items":[{"path":"src/lib.rs","reason":"authorized","bytes":9}]}"#,
        ),
        (evidence.join("bundle.sha256"), "ab12  task.json\n"),
        (
            evidence.join("verdict.json"),
            r#"{"outcome":"PASS","status":"succeeded"}"#,
        ),
    ] {
        std::fs::write(path, text).expect("file");
    }
    (sources, root)
}

/// Makes the file longer than `bytes` without writing so much.
fn stretch(path: &Path, bytes: u64) {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .expect("open");
    file.set_len(bytes).expect("length");
}

/// A run whose `file` is missing is normal. One whose `file` is there and cannot be read shows
/// the same, and names the file. The journal alone says how the run ended.
#[test]
fn a_file_that_cannot_be_read_is_named() {
    for file in [
        "state/whole/task.json",
        "state/whole/workflow.yaml",
        "evidence/whole/pack.json",
        "evidence/whole/bundle.sha256",
    ] {
        let (sources, root) = plant_whole("named");
        let path = root.join(file);
        let whole = run_view(&sources, "whole").expect("view");
        assert_eq!(whole["unreadable"], json!([]), "{file}");
        let outside = root.join("outside");
        std::fs::rename(&path, &outside).expect("move");
        let missing = run_view(&sources, "whole").expect("view");
        assert_ne!(missing, whole, "{file} is shown");
        assert_eq!(missing["unreadable"], json!([]), "{file} is missing");
        assert_eq!(missing["status"], "failed");

        let expect = |why: &str| {
            let mut expected = missing.clone();
            expected["unreadable"] = unreadable(&path, why);
            assert_eq!(run_view(&sources, "whole"), Some(expected), "{file}: {why}");
            let listed = &list_runs(&sources)[0];
            assert_eq!(listed["status"], "failed", "{file}: {why}");
            let of_the_run = file.starts_with("state/");
            let names = listed["unreadable"].as_array().map(Vec::len);
            assert_eq!(names, Some(usize::from(of_the_run)), "{file}: {why}");
        };
        for damaged in ["", "{broken", "\u{0}\u{0}"] {
            std::fs::write(&path, damaged).expect("damage");
            expect("it cannot be parsed");
        }
        stretch(&path, 1024 * 1024 + 1);
        expect("too large: 1048577 bytes, the limit is 1048576");
        std::fs::remove_file(&path).expect("remove");
        std::os::unix::fs::symlink(&outside, &path).expect("link");
        expect("not a regular file");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Nothing else says how the run ended, whatever the evidence holds.
#[test]
fn a_journal_that_is_not_read_gives_no_result() {
    let limit = 4 * 1024 * 1024;
    let too_large = format!("too large: {} bytes, the limit is {limit}", limit + 1);
    for (file, linked, status, why) in [
        (
            "journal.jsonl",
            false,
            "journal_too_large",
            too_large.as_str(),
        ),
        (
            "journal.jsonl",
            true,
            "journal_unreadable",
            "not a regular file",
        ),
        (
            "checkpoints.jsonl",
            false,
            "journal_too_large",
            too_large.as_str(),
        ),
        (
            "checkpoints.jsonl",
            true,
            "journal_unreadable",
            "not a regular file",
        ),
    ] {
        let (sources, root) = plant_whole("unread");
        let path = sources.state.join("whole").join(file);
        if linked {
            let outside = root.join("outside");
            std::fs::copy(sources.state.join("whole/journal.jsonl"), &outside).expect("copy");
            let _ = std::fs::remove_file(&path);
            std::os::unix::fs::symlink(&outside, &path).expect("link");
        } else {
            stretch(&path, limit + 1);
        }

        let listed = list_runs(&sources);
        assert_eq!(listed.len(), 1);
        let view = run_view(&sources, "whole").expect("view");
        for shown in [&listed[0], &view] {
            assert_eq!(shown["status"], status, "{file}: {why}");
            assert_eq!(shown["concluded"], false);
            assert_eq!(shown["unreadable"], unreadable(&path, why));
        }
        assert_eq!(listed[0]["title"], "A task");
        assert_eq!(listed[0]["verdict"], Value::Null);
        assert_eq!(view["result"]["verdict"], Value::Null);
        assert_eq!(view["timeline"], json!([]));
        assert_eq!(view["stages"]["patch_and_verdict"], json!([]));
        assert_eq!(view["stages"]["task"]["title"], "A task");
        assert_eq!(view["stages"]["retrieval"]["strategy"], "lexical");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// A reply of the model can be long, so a journal may be longer than the other files. The warning
/// about a changed patch reads a journal of any length.
#[test]
fn a_long_journal_is_read() {
    let long = |megabytes: usize| {
        let reply = json!({"response": "x".repeat(megabytes * 1024 * 1024)});
        let ask = Command::ModelRequest {
            attempt: 1,
            stage: "implement".to_owned(),
            prompt_sha256: "p".to_owned(),
        };
        let check = Command::Verify {
            attempt: 1,
            diff_sha256: sha256_hex(b"exact"),
        };
        let (sources, root) = scratch("long");
        plant_run(
            &sources.state.join("long"),
            &[
                started(),
                frozen(),
                entry::result(&ask, &reply),
                entry::result(&check, &json!({"diff": "exact", "verdict": {}})),
            ],
        );
        let evidence = sources.evidence.join("long");
        std::fs::create_dir_all(&evidence).expect("evidence");
        std::fs::write(evidence.join("candidate.diff"), "another").expect("patch");
        (sources, root)
    };
    let (sources, root) = long(2);
    let view = run_view(&sources, "long").expect("view");
    assert_eq!(view["status"], "running");
    assert_eq!(view["unreadable"], json!([]));
    let _ = std::fs::remove_dir_all(root);

    let (sources, root) = long(4);
    let view = run_view(&sources, "long").expect("view");
    assert_eq!(view["status"], "journal_too_large");
    let warning = changed_patch(&sources, "long").expect("warning");
    assert!(warning.starts_with("evidence.warn: "), "{warning}");
    let _ = std::fs::remove_dir_all(root);
}

/// The folder of a run's evidence has exactly the run's name and is no link, like the run's own.
#[test]
fn a_linked_evidence_folder_is_not_shown() {
    let (sources, root) = plant_whole("linked");
    let folder = sources.evidence.join("whole");
    let nothing_is_shown = || {
        let view = run_view(&sources, "whole").expect("view");
        assert_eq!(view["status"], "failed");
        assert_eq!(view["evidence"]["present"], false);
        assert_eq!(view["evidence"]["files"], json!([]));
        assert_eq!(view["stages"]["retrieval"]["strategy"], Value::Null);
        assert_eq!(view["stages"]["retrieval"]["items"], Value::Null);
    };
    // On a filesystem that ignores case, this name opens the folder too.
    let other_case = sources.evidence.join("WHOLE");
    std::fs::rename(&folder, &other_case).expect("move");
    nothing_is_shown();
    let outside = root.join("outside");
    std::fs::rename(&other_case, &outside).expect("move");
    std::os::unix::fs::symlink(&outside, &folder).expect("link");
    nothing_is_shown();
    std::fs::remove_file(&folder).expect("unlink");
    std::fs::rename(&outside, &folder).expect("move");
    let view = run_view(&sources, "whole").expect("view");
    assert_eq!(view["evidence"]["present"], true);
    assert_eq!(view["stages"]["retrieval"]["strategy"], "lexical");
    let _ = std::fs::remove_dir_all(root);
}
