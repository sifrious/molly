//! MME-9526: the typed command journal under `kill -9`. Recovery replays the journal,
//! which is the only record of the run.

mod support;

use support::{FIXED, Reply, Run, fake_ollama, kill_9, wait_until};

use std::path::PathBuf;

use serde_json::{Value, json};

fn sha256(bytes: &[u8]) -> String {
    molly_verify::sha256_hex(bytes)
}

/// Check the hash chain without trusting the implementation's own reader.
fn assert_chain(run: &Run) {
    let text = std::fs::read_to_string(run.state().join("journal.jsonl")).expect("journal");
    let mut previous = String::new();
    for (index, line) in text.lines().enumerate() {
        let entry: Value = serde_json::from_str(line).expect("json");
        assert_eq!(entry["seq"], index, "sequence");
        assert_eq!(entry["prev_sha256"], previous.as_str(), "chain at {index}");
        previous = sha256(line.as_bytes());
    }
}

/// What every run journals before its first model request.
const OPENING: [&str; 4] = ["lease_acquired:-", "started:-", "base_frozen:-", "warmup:-"];

fn phases(run: &Run) -> Vec<String> {
    run.journal()
        .iter()
        .map(|entry| {
            format!(
                "{}:{}",
                entry["phase"].as_str().unwrap_or("?"),
                entry["command"].as_str().unwrap_or("-")
            )
        })
        .collect()
}

#[test]
fn kill_9_during_a_request_replays_the_journal_and_settles_the_lost_request() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED)]);
    let run = Run::new("journal-kill-request", &model.url);
    let mut child = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut child);

    // The intent was journaled before the request went out; there is no result.
    let opened = phases(&run);
    assert_eq!(opened[..4], OPENING);
    assert_eq!(opened[4..], ["intent:model_request"]);
    let intent = run.journal().remove(4);
    assert_eq!(intent["epoch"], 1);
    assert_eq!(intent["inputs"]["attempt"], 1);
    run.expire_lease();

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["model_requests"], 2, "the lost request is counted");
    assert_eq!(model.hits(), 2);

    assert_eq!(
        phases(&run)[5..],
        [
            "lease_recovered:-",
            "warmup:-",
            "interrupted:model_request",
            "intent:model_request",
            "result:model_request",
            "intent:verify",
            "result:verify",
            "intent:conclude",
            "result:conclude",
        ]
    );
    assert_chain(&run);
    let journal = run.journal();
    // Each process says which program it is, and the evidence says it too.
    let program = std::fs::read(env!("CARGO_BIN_EXE_molly-core")).expect("molly-core");
    let program = sha256(&program);
    for lease in [&journal[0], &journal[5]] {
        assert_eq!(lease["program_sha256"], program.as_str(), "{lease}");
    }
    let evidence = run.root.join("evidence").join(run.run_id);
    let events = std::fs::read_to_string(evidence.join("events.jsonl")).expect("events.jsonl");
    let named = format!(r#""program_sha256":"{program}""#);
    assert_eq!(events.matches(&named).count(), 2, "{events}");
    assert_eq!(journal[7]["lost_epoch"], 1);
    for entry in [&journal[7], &journal[8]] {
        assert_eq!(
            entry["inputs"], intent["inputs"],
            "the retry is the same command"
        );
        assert_eq!(entry["epoch"], 2);
    }
    assert_eq!(
        journal[9]["result_sha256"],
        sha256(journal[9]["result"].to_string().as_bytes())
    );
    // What follows from the command is computed and not stored.
    for entry in &journal {
        for field in ["key", "inputs_sha256", "receipt"] {
            assert!(entry.get(field).is_none(), "{field} in {entry}");
        }
    }
}

/// Wait until the journal holds the first model reply, then kill the run.
fn killed_after_the_reply(run_id: &'static str) -> (support::FakeOllama, Run) {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new(run_id, &model.url);
    let mut child = run.spawn();
    wait_until("the model result", || {
        phases(&run).contains(&"result:model_request".to_owned())
    });
    kill_9(&mut child);
    run.expire_lease();
    (model, run)
}

#[test]
fn kill_9_after_a_result_reuses_it_from_the_journal() {
    let (model, run) = killed_after_the_reply("journal-reuse");

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(
        model.hits(),
        1,
        "the journal had the result, so the model was not asked again"
    );
    let results = phases(&run)
        .iter()
        .filter(|phase| *phase == "result:model_request")
        .count();
    assert_eq!(results, 1, "and it was not journaled again");
    let events = run.events();
    assert!(
        events.contains(&"model.receipt_reused".to_owned()),
        "{events:?}"
    );
    assert_chain(&run);
}

/// A receipt is worked out from the journal, and receipt files are no part of a run. A
/// directory that holds one is not only a run, so nothing is done with it.
#[test]
fn a_forged_receipt_file_stops_the_run_and_is_not_used() {
    let (model, run) = killed_after_the_reply("journal-forged-receipt");
    let journal = std::fs::read(run.state().join("journal.jsonl")).expect("journal");
    std::fs::create_dir(run.state().join("receipts")).expect("receipts");
    let forged = json!({"response": "```rust\npub fn add(a: i64, b: i64) -> i64 { a * b }\n```"});
    std::fs::write(
        run.state().join("receipts/model-001.json"),
        forged.to_string(),
    )
    .expect("forge");

    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    assert!(
        document.to_string().contains("refusing to use it"),
        "{document}"
    );
    assert_eq!(model.hits(), 1);
    assert_eq!(
        std::fs::read(run.state().join("journal.jsonl")).expect("journal"),
        journal
    );
}

#[test]
fn a_tampered_journal_stops_the_run_instead_of_guessing() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-tampered", &model.url);
    let mut child = run.spawn();
    wait_until("the model result", || {
        phases(&run).contains(&"result:model_request".to_owned())
    });
    kill_9(&mut child);
    run.expire_lease();

    let path = run.state().join("journal.jsonl");
    let text = std::fs::read_to_string(&path).expect("journal");
    std::fs::write(&path, text.replacen("a + b", "a * b", 1)).expect("tamper");

    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    assert!(
        document.to_string().contains("journal_corrupt"),
        "{document}"
    );
    assert_eq!(
        model.hits(),
        1,
        "nothing ran after the corruption was found"
    );
}

#[test]
fn kill_9_during_verification_reuses_the_model_result_and_verifies_once() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-kill-verify", &model.url);
    let mut child = run.spawn();
    wait_until("verification to start", || {
        phases(&run).contains(&"intent:verify".to_owned())
    });
    kill_9(&mut child);
    assert!(!phases(&run).contains(&"result:verify".to_owned()));
    run.expire_lease();

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(model.hits(), 1);
    let verifies = phases(&run)
        .iter()
        .filter(|phase| *phase == "result:verify")
        .count();
    assert_eq!(verifies, 1);
    assert_chain(&run);
}

#[test]
fn a_finished_run_replays_without_touching_the_journal() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let mut run = Run::new("journal-replay", &model.url);
    // Explicit long lease so the replay never depends on machine load (MME-9608).
    run.lease_ttl_ms = 60_000;
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let before = std::fs::read(run.state().join("journal.jsonl")).expect("journal");

    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(
        std::fs::read(run.state().join("journal.jsonl")).expect("journal"),
        before
    );
    assert_eq!(model.hits(), 1);
}

#[test]
fn a_corrupt_middle_journal_line_stops_the_run_and_is_not_rewritten() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-mid-corrupt", &model.url);
    let mut child = run.spawn();
    wait_until("the model result is in the journal", || {
        phases(&run).contains(&"result:model_request".to_owned())
            && phases(&run).contains(&"intent:verify".to_owned())
    });
    kill_9(&mut child);
    run.expire_lease();

    let path = run.state().join("journal.jsonl");
    let original = std::fs::read(&path).expect("journal");
    let lines: Vec<&[u8]> = original.split_inclusive(|byte| *byte == b'\n').collect();
    assert!(lines.len() >= 3, "need intent, result, and a later line");
    let mut damaged = Vec::from(b"{{{garbage\n".as_slice());
    for line in &lines[1..] {
        damaged.extend_from_slice(line);
    }
    std::fs::write(&path, &damaged).expect("plant");

    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    assert!(
        document.to_string().contains("journal_corrupt"),
        "{document}"
    );
    assert_eq!(
        std::fs::read(&path).expect("unchanged"),
        damaged,
        "mid-file garbage must not be treated as a torn tail"
    );
    assert_eq!(model.hits(), 1, "the model must not be asked again");
}

#[test]
fn a_blank_line_in_the_journal_stops_the_run_and_is_not_rewritten() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-blank", &model.url);
    let mut child = run.spawn();
    wait_until("the model result is in the journal", || {
        phases(&run).contains(&"result:model_request".to_owned())
    });
    kill_9(&mut child);
    run.expire_lease();

    let path = run.state().join("journal.jsonl");
    let original = std::fs::read_to_string(&path).expect("journal");
    let mut parts: Vec<&str> = original.split_inclusive('\n').collect();
    assert!(parts.len() >= 2);
    parts.insert(1, "\n");
    let damaged = parts.concat();
    std::fs::write(&path, &damaged).expect("plant");

    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    assert!(
        document.to_string().contains("journal_corrupt"),
        "{document}"
    );
    assert_eq!(std::fs::read_to_string(&path).expect("unchanged"), damaged);
    assert_eq!(model.hits(), 1, "the model must not be asked again");
}

#[test]
fn a_hostile_journal_receipt_name_stops_the_run_and_writes_nothing_outside() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-receipt-escape", &model.url);
    let mut child = run.spawn();
    wait_until("the model result is in the journal", || {
        phases(&run).contains(&"result:model_request".to_owned())
    });
    kill_9(&mut child);
    run.expire_lease();

    let path = run.state().join("journal.jsonl");
    let original = std::fs::read_to_string(&path).expect("journal");
    let stem = format!("escape-175-{}", std::process::id());
    let outside = run
        .state()
        .parent()
        .expect("state root")
        .join(format!("{stem}.json"));
    let abs = std::env::temp_dir().join(format!("ABS-ESCAPE-175-{}", std::process::id()));

    for planted in [format!("../../{stem}"), abs.to_string_lossy().into_owned()] {
        let mut edited = String::new();
        for line in original.lines() {
            let mut entry: Value = serde_json::from_str(line).expect("json");
            if entry["phase"] == "result" && entry["command"] == "model_request" {
                entry["receipt"] = json!(planted);
            }
            edited.push_str(&entry.to_string());
            edited.push('\n');
        }
        // Re-chain so only the receipt name is hostile.
        let mut previous = String::new();
        let mut chained = String::new();
        for (index, line) in edited.lines().enumerate() {
            let mut entry: Value = serde_json::from_str(line).expect("json");
            entry["seq"] = json!(index);
            entry["prev_sha256"] = json!(previous);
            let line = entry.to_string();
            previous = sha256(line.as_bytes());
            chained.push_str(&line);
            chained.push('\n');
        }
        std::fs::write(&path, &chained).expect("plant");

        let (code, document) = run.once();
        assert_eq!(code, 1, "{planted}: {document}");
        assert!(
            document.to_string().contains("journal_corrupt"),
            "{planted}: {document}"
        );
        assert_eq!(std::fs::read_to_string(&path).expect("unchanged"), chained);
        assert!(!outside.exists(), "{planted}: wrote {outside:?}");
        assert!(
            !PathBuf::from(format!("{}.json", abs.display())).exists(),
            "{planted}: wrote an absolute receipt"
        );
        assert_eq!(
            model.hits(),
            1,
            "{planted}: the model must not be asked again"
        );
    }
}

#[test]
fn a_finished_run_replay_detects_a_tampered_journal() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let mut run = Run::new("journal-replay-tamper", &model.url);
    // Explicit long lease so the replay never depends on machine load (MME-9608).
    run.lease_ttl_ms = 60_000;
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let path = run.state().join("journal.jsonl");
    let before = std::fs::read_to_string(&path).expect("journal");
    std::fs::write(&path, before.replacen("a + b", "a * b", 1)).expect("tamper");

    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    assert!(
        document.to_string().contains("journal_corrupt"),
        "{document}"
    );
    assert_eq!(model.hits(), 1, "replay must not ask the model");
}

#[cfg(unix)]
#[test]
fn a_symlinked_journal_stops_the_run_and_writes_nothing_outside() {
    // Empty target, dangling target, and a target with content: none is followed.
    for (label, content) in [
        ("empty", Some("")),
        ("dangling", None),
        ("content", Some("{}\n")),
    ] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let id: &'static str = Box::leak(format!("journal-symlink-{label}").into_boxed_str());
        let run = Run::new(id, &model.url);
        let dir = run.state();
        std::fs::create_dir_all(&dir).expect("run dir");
        let outside = run.root.join("outside.jsonl");
        if let Some(text) = content {
            std::fs::write(&outside, text).expect("outside");
        }
        std::os::unix::fs::symlink(&outside, dir.join("journal.jsonl")).expect("symlink");

        let output = run.command().output().expect("molly-core runs");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{label}: {stderr}");
        assert!(
            stderr.contains("journal.jsonl is a symlink; refusing to follow it"),
            "{label}: {stderr}"
        );
        match content {
            Some(text) => assert_eq!(
                std::fs::read_to_string(&outside).expect("outside"),
                text,
                "{label}: the target changed"
            ),
            None => assert!(
                !outside.exists(),
                "{label}: the dangling target was created"
            ),
        }
        assert!(dir.join("journal.jsonl").is_symlink());
        assert_eq!(model.hits(), 0, "{label}: the model must not be asked");
    }
}

#[cfg(unix)]
#[test]
fn a_journal_swapped_for_a_symlink_stops_a_resume_and_a_replay() {
    for finished in [false, true] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let id: &'static str = if finished {
            "journal-symlink-replay"
        } else {
            "journal-symlink-resume"
        };
        let run = Run::new(id, &model.url);
        if finished {
            let (code, summary) = run.once();
            assert_eq!(code, 0, "{summary}");
        } else {
            let mut child = run.spawn();
            wait_until("the model result is in the journal", || {
                phases(&run).contains(&"result:model_request".to_owned())
            });
            kill_9(&mut child);
            run.expire_lease();
        }
        let path = run.state().join("journal.jsonl");
        let outside = run.root.join("moved-journal.jsonl");
        std::fs::rename(&path, &outside).expect("move the journal");
        let before = std::fs::read(&outside).expect("moved journal");
        std::os::unix::fs::symlink(&outside, &path).expect("symlink");
        let hits = model.hits();

        let output = run.command().output().expect("molly-core runs");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(1),
            "finished={finished}: {stderr}"
        );
        assert!(
            stderr.contains("journal.jsonl is a symlink; refusing to follow it"),
            "finished={finished}: {stderr}"
        );
        assert_eq!(std::fs::read(&outside).expect("moved journal"), before);
        assert_eq!(model.hits(), hits, "the model must not be asked again");
    }
}

#[test]
fn a_journal_over_32_mib_stops_the_run_and_is_left_as_it_is() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-over-cap", &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let path = run.state().join("journal.jsonl");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("journal");
    // A torn tail of zero bytes makes the file larger than 32 MiB.
    file.set_len(32 * 1024 * 1024 + 1).expect("grow");
    drop(file);

    let output = run.command().output().expect("molly-core runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("journal.jsonl is over 33554432 bytes"),
        "{stderr}"
    );
    assert_eq!(
        std::fs::metadata(&path).expect("journal").len(),
        32 * 1024 * 1024 + 1
    );
    assert_eq!(model.hits(), 1, "replay must not ask the model");
}

#[cfg(unix)]
#[test]
fn a_symlinked_work_directory_stops_the_run_and_writes_nothing_outside() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("work-symlink", &model.url);
    let dir = run.state();
    std::fs::create_dir_all(&dir).expect("run dir");
    let outside = run.root.join("outside-work");
    std::fs::create_dir_all(&outside).expect("outside");
    std::os::unix::fs::symlink(&outside, dir.join("work")).expect("symlink");

    let output = run.command().output().expect("molly-core runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("work is a symlink; refusing to follow it"),
        "{stderr}"
    );
    assert_eq!(
        std::fs::read_dir(&outside).expect("outside").count(),
        0,
        "nothing was written outside the run directory"
    );
    assert_eq!(model.hits(), 0, "the model must not be asked");
}
