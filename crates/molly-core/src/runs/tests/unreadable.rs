//! Files of a run that are there and cannot be read.

use super::*;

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
        stretch(&path, 512 * 1024 + 1);
        expect("too large: 524289 bytes, the limit is 524288");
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
            tier: None,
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
