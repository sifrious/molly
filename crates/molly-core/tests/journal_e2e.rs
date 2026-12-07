//! MME-9526: the typed command journal under `kill -9`. Recovery replays the journal, and
//! receipts are projections of it.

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
fn kill_9_during_a_request_replays_the_journal_and_derives_the_interrupted_receipt() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED)]);
    let run = Run::new("journal-kill-request", &model.url);
    let mut child = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut child);

    // The intent was journaled before the request went out; there is no result.
    assert_eq!(phases(&run), vec!["intent:model_request"]);
    let intent = run.journal().remove(0);
    assert_eq!(intent["epoch"], 1);
    assert_eq!(intent["inputs"]["attempt"], 1);
    let key = intent["key"].as_str().expect("key").to_owned();
    assert_eq!(key.len(), 64);
    run.wait_for_lease_expiry();

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["model_requests"], 2, "the lost request is counted");
    assert_eq!(model.hits(), 2);

    assert_eq!(
        phases(&run),
        vec![
            "intent:model_request",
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
    assert_eq!(journal[1]["lost_epoch"], 1);
    assert_eq!(journal[1]["key"], key.as_str());
    assert_eq!(
        journal[2]["key"],
        key.as_str(),
        "the retry is the same command"
    );
    assert_eq!(journal[2]["epoch"], 2);

    // Every receipt file is exactly the journal's result.
    assert_eq!(run.receipt("interrupted-001-e1"), journal[1]["result"]);
    assert_eq!(run.receipt("model-001"), journal[3]["result"]);
    assert_eq!(run.receipt("verify-001"), journal[5]["result"]);
    assert_eq!(run.receipt("finalize"), journal[7]["result"]);
    assert_eq!(
        journal[3]["result_sha256"],
        sha256(journal[3]["result"].to_string().as_bytes())
    );
}

#[test]
fn kill_9_after_a_result_replays_it_even_when_the_receipts_are_gone() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-lost-receipts", &model.url);
    let mut child = run.spawn();
    wait_until("the model result and its receipt", || {
        phases(&run).contains(&"result:model_request".to_owned())
            && run.state().join("receipts/model-001.json").is_file()
    });
    kill_9(&mut child);
    run.wait_for_lease_expiry();

    let before = run.receipt("model-001");
    std::fs::remove_dir_all(run.state().join("receipts")).expect("lose every receipt");

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(
        model.hits(),
        1,
        "the journal had the result, so the model was not asked again"
    );
    assert_eq!(
        run.receipt("model-001"),
        before,
        "the receipt was rebuilt from the journal"
    );
    let events = run.events();
    assert!(
        events.contains(&"receipts.rebuilt_from_journal".to_owned()),
        "{events:?}"
    );
    assert!(
        events.contains(&"model.receipt_reused".to_owned()),
        "{events:?}"
    );
    assert_chain(&run);
}

#[test]
fn a_forged_receipt_file_is_overwritten_by_the_journal() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-forged-receipt", &model.url);
    let mut child = run.spawn();
    wait_until("the model result and its receipt", || {
        phases(&run).contains(&"result:model_request".to_owned())
            && run.state().join("receipts/model-001.json").is_file()
    });
    kill_9(&mut child);
    run.wait_for_lease_expiry();

    // An attacker swaps the receipt for a different (wrong) patch.
    let path = run.state().join("receipts/model-001.json");
    let mut forged: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    forged["response"] =
        Value::String("```rust\npub fn add(a: i64, b: i64) -> i64 { a * b }\n```".to_owned());
    std::fs::write(&path, forged.to_string()).expect("forge");

    let (code, summary) = run.once();
    assert_eq!(
        code, 0,
        "the journal's reply is used, not the forged file: {summary}"
    );
    assert_eq!(summary["verdict"], "PASS");
    let restored = run.receipt("model-001");
    assert!(
        restored["response"]
            .as_str()
            .expect("response")
            .contains("a + b")
    );
    assert!(
        run.events()
            .contains(&"receipts.rebuilt_from_journal".to_owned())
    );
}

#[test]
fn a_tampered_journal_stops_the_run_instead_of_guessing() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-tampered", &model.url);
    let mut child = run.spawn();
    wait_until("the model result and its receipt", || {
        phases(&run).contains(&"result:model_request".to_owned())
            && run.state().join("receipts/model-001.json").is_file()
    });
    kill_9(&mut child);
    run.wait_for_lease_expiry();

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
    run.wait_for_lease_expiry();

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
    let run = Run::new("journal-replay", &model.url);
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
    run.wait_for_lease_expiry();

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
    run.wait_for_lease_expiry();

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
    run.wait_for_lease_expiry();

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
        // Journal::open runs after the lease is acquired, so a refused resume still
        // holds the lease until it expires.
        run.wait_for_lease_expiry();
    }
}

#[test]
fn a_finished_run_replay_detects_a_tampered_journal() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("journal-replay-tamper", &model.url);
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
