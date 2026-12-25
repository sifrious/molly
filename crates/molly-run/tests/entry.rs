//! The journal's line format: each entry names the digest of the line before it, a torn
//! last line is told apart from damage, and nothing that can be worked out is stored.

use molly_run::command::Command;
use molly_run::entry;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

const RUN: &str = "run-a";

fn model() -> Command {
    Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: "ab".repeat(32),
        tier: None,
    }
}

/// The text of a journal that holds `bodies`, chained as the journal chains them.
fn text(bodies: &[Value]) -> String {
    let mut out = String::new();
    let mut previous = String::new();
    for (seq, body) in bodies.iter().enumerate() {
        let line = entry::seal(body.clone(), seq, 1, 1000, &previous).to_string();
        previous = sha256_hex(line.as_bytes());
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn three_lines() -> String {
    text(&[
        json!({"phase": "base_frozen", "base": "c1"}),
        entry::intent(&model()),
        entry::result(&model(), &json!({"response": "hi"})),
    ])
}

fn corrupt(text: &str, seq: usize) -> String {
    let error = entry::read(text, RUN).expect_err("damage is refused");
    assert!(
        error.starts_with(&format!("journal_corrupt at seq {seq}: ")),
        "{error}"
    );
    error
}

#[test]
fn an_entry_stores_the_command_and_nothing_that_follows_from_it() {
    assert_eq!(
        entry::intent(&model()),
        json!({"phase": "intent", "command": "model_request", "inputs": model().inputs()})
    );
    assert_eq!(
        entry::interrupted(&model(), 2),
        json!({"phase": "interrupted", "command": "model_request", "inputs": model().inputs(), "lost_epoch": 2})
    );
    let result = json!({"response": "hi"});
    assert_eq!(
        entry::result(&model(), &result),
        json!({"phase": "result", "command": "model_request", "inputs": model().inputs(), "result": result, "result_sha256": sha256_hex(result.to_string().as_bytes())})
    );
    assert_eq!(
        entry::seal(json!({"phase": "started"}), 4, 2, 99, "ff"),
        json!({"phase": "started", "seq": 4, "epoch": 2, "at_ms": 99, "prev_sha256": "ff"})
    );
}

#[test]
fn a_journal_reads_back_in_order_with_the_digest_of_its_last_line() {
    let text = three_lines();
    let read = entry::read(&text, RUN).expect("intact");
    assert_eq!(read.entries.len(), 3);
    assert_eq!(read.entries[0]["base"], "c1");
    assert_eq!(read.entries[2]["result"]["response"], "hi");
    let last = text.lines().last().expect("line");
    assert_eq!(read.last_sha256, sha256_hex(last.as_bytes()));
    assert_eq!(read.torn_bytes, 0);

    let empty = entry::read("", RUN).expect("no journal yet");
    assert!(empty.entries.is_empty());
    assert_eq!(empty.last_sha256, "");
}

#[test]
fn every_phase_a_run_writes_is_known() {
    let bodies: Vec<Value> = [
        "lease_acquired",
        "lease_recovered",
        "started",
        "base_frozen",
        "warmup",
        "tracker",
        "tracker_status",
        "tracker_failed",
        "torn_tail_discarded",
    ]
    .iter()
    .map(|phase| json!({"phase": phase}))
    .chain([
        entry::intent(&Command::Conclude),
        entry::interrupted(&model(), 1),
        entry::result(&Command::Conclude, &json!({"verdict": "PASS"})),
    ])
    .collect();
    assert_eq!(
        entry::read(&text(&bodies), RUN)
            .expect("known")
            .entries
            .len(),
        bodies.len()
    );
    let error = corrupt(&text(&[json!({"phase": "guess"})]), 0);
    assert!(error.contains("unknown phase"), "{error}");
}

#[test]
fn only_an_unterminated_last_line_is_a_torn_write() {
    let whole = three_lines();
    let torn = format!("{whole}{{\"phase\":\"res");
    let read = entry::read(&torn, RUN).expect("a torn tail is not damage");
    assert_eq!(read.entries.len(), 3);
    assert_eq!(read.torn_bytes, torn.len() - whole.len());

    // A last line that lost only its newline was not finished either.
    let unfinished = whole.trim_end();
    let read = entry::read(unfinished, RUN).expect("torn");
    assert_eq!(read.entries.len(), 2);
    assert_eq!(
        read.torn_bytes,
        unfinished.lines().last().expect("line").len()
    );

    corrupt(&format!("{whole}not json\n"), 3);
    let error = corrupt(&whole.replacen("{\"phase\":\"intent\"", "garbage", 1), 1);
    assert!(error.contains("1 line(s) follow"), "{error}");
    corrupt(&whole.replacen('\n', "\n\n", 1), 1);
}

#[test]
fn a_removed_line_or_an_edited_line_breaks_the_chain() {
    let whole = three_lines();
    let cut: String = whole.split_inclusive('\n').skip(1).collect();
    assert!(corrupt(&cut, 0).contains("sequence gap"));
    let edited = whole.replacen("c1", "c2", 1);
    assert!(corrupt(&edited, 1).contains("hash chain broken"));
}

/// Nothing follows the last line, so the chain cannot show that it was edited. The
/// result's own digest can.
#[test]
fn an_edited_verdict_in_the_last_line_is_caught_by_the_result_digest() {
    let whole = text(&[
        json!({"phase": "base_frozen", "base": "c1"}),
        entry::result(
            &Command::Conclude,
            &json!({"verdict": "FAIL", "attempts": 1}),
        ),
    ]);
    entry::read(&whole, RUN).expect("intact");
    let error = corrupt(&whole.replace("FAIL", "PASS"), 1);
    assert!(error.contains("result digest does not match"), "{error}");
}

#[test]
fn a_command_that_cannot_be_read_back_is_refused() {
    for (body, why) in [
        (
            json!({"phase": "intent", "command": "shell", "inputs": {}}),
            "names no known command",
        ),
        (
            json!({"phase": "result", "command": "verify", "inputs": {"diff_sha256": "d"}, "result": {}}),
            "names no known command",
        ),
        (
            json!({"phase": "interrupted", "command": "model_request", "inputs": model().inputs()}),
            "lost_epoch",
        ),
    ] {
        let error = corrupt(&text(&[body]), 0);
        assert!(error.contains(why), "{error}");
    }
}

/// The epoch names the lost request, so it has to be one that a process can have had.
#[test]
fn a_lost_epoch_is_a_whole_number() {
    for epoch in [json!(-1), json!(1.5), json!("1")] {
        let mut body = entry::interrupted(&model(), 1);
        body["lost_epoch"] = epoch;
        let error = corrupt(&text(&[body]), 0);
        assert!(error.contains("missing lost_epoch"), "{error}");
    }
}

/// Entries written before the journal was the only record also stored the command's key,
/// the digest of its inputs and its receipt name.
#[test]
fn old_fields_must_match_what_the_command_gives() {
    let mut old = entry::result(&model(), &json!({"response": "hi"}));
    old["key"] = json!(model().key(RUN));
    old["inputs_sha256"] = json!(model().inputs_sha256());
    old["receipt"] = json!("model-001");
    entry::read(&text(std::slice::from_ref(&old)), RUN).expect("an old entry still verifies");

    for (field, planted) in [
        ("key", json!(model().key("run-b"))),
        ("inputs_sha256", json!("00")),
        ("receipt", json!("model-002")),
        ("receipt", json!("../../escape")),
        ("receipt", json!("/tmp/escape")),
        ("receipt", json!(7)),
    ] {
        let mut edited = old.clone();
        edited[field] = planted;
        let error = corrupt(&text(&[edited]), 0);
        assert!(error.contains(field), "{error}");
    }

    let mut lost = entry::interrupted(&model(), 2);
    lost["receipt"] = json!("interrupted-001-e2");
    entry::read(&text(std::slice::from_ref(&lost)), RUN).expect("an old interrupted entry");
    lost["receipt"] = json!("interrupted-001-e1");
    corrupt(&text(&[lost]), 0);
}
