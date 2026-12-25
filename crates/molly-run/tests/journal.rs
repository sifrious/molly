//! The journal file: append, reopen, discard a torn write, refuse damage, and refuse a
//! process that no longer holds the lease.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use molly_run::command::Command;
use molly_run::durable::{Lease, now_ms};
use molly_run::entry;
use molly_run::journal::{self, JOURNAL_MAX_BYTES, Journal, JournalWriteError};
use serde_json::{Value, json};

const RUN: &str = "run-a";

/// A run directory that is removed when the test ends.
struct Dir(PathBuf);

impl Dir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "molly-journal-{label}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("journal.jsonl")
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.file()).expect("journal.jsonl")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lease(dir: &Path) -> Lease {
    Lease::acquire(dir, RUN, 60_000).expect("lease").0
}

fn model(attempt: usize) -> Command {
    Command::ModelRequest {
        attempt,
        stage: "implement".to_owned(),
        prompt_sha256: "ab".repeat(32),
        tier: None,
    }
}

/// A journal with three entries, written by epoch 1, whose lease is released.
fn written(label: &str) -> Dir {
    let dir = Dir::new(label);
    let lease = lease(&dir.0);
    let mut journal = Journal::open(&dir.0, RUN, &lease).expect("open");
    for body in [
        entry::intent(&model(1)),
        entry::result(&model(1), &json!({"response": "hi"})),
        entry::intent(&model(2)),
    ] {
        journal.append(body).expect("append");
    }
    lease.release().expect("release");
    dir
}

#[test]
fn entries_survive_a_restart_and_name_the_process_that_wrote_them() {
    let dir = written("reopen");
    let lease = lease(&dir.0);
    let mut journal = Journal::open(&dir.0, RUN, &lease).expect("reopen");
    journal
        .append(entry::interrupted(&model(2), 1))
        .expect("append");
    assert_eq!(journal.entries().len(), 4);
    assert_eq!(journal.entries()[1]["result"]["response"], "hi");
    assert_eq!(journal.entries()[3]["seq"], 3);
    assert_eq!(journal.entries()[0]["epoch"], 1);
    assert_eq!(journal.entries()[3]["epoch"], 2);
    assert!(journal.entries()[3]["at_ms"].as_u64().expect("time") > 0);

    // What the process holds is what the file holds.
    assert_eq!(journal::read(&dir.0, RUN).expect("read"), journal.entries());
    assert_eq!(dir.text().lines().count(), 4);
}

#[test]
fn a_run_without_a_journal_has_no_entries() {
    let dir = Dir::new("none");
    assert!(journal::read(&dir.0, RUN).expect("read").is_empty());
    assert!(!dir.file().exists(), "reading creates nothing");
    let held = lease(&dir.0);
    let journal = Journal::open(&dir.0, RUN, &held).expect("open");
    assert!(journal.entries().is_empty());
}

#[test]
fn a_torn_last_line_is_discarded_by_the_next_process_and_recorded() {
    let dir = written("torn");
    let whole = dir.text();
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(dir.file())
        .expect("open");
    file.write_all(b"{\"seq\":3,\"phase\":\"res").expect("torn");
    drop(file);

    // A reader without the lease leaves the file alone.
    let torn = dir.text();
    assert_eq!(journal::read(&dir.0, RUN).expect("read").len(), 3);
    assert_eq!(dir.text(), torn);

    let held = lease(&dir.0);
    let mut journal = Journal::open(&dir.0, RUN, &held).expect("a torn tail is not fatal");
    assert_eq!(journal.entries().len(), 4);
    assert_eq!(journal.entries()[3]["phase"], "torn_tail_discarded");
    assert_eq!(journal.entries()[3]["bytes"], 21);
    journal.append(entry::intent(&model(2))).expect("append");
    assert!(dir.text().starts_with(&whole));
    assert_eq!(journal::read(&dir.0, RUN).expect("intact").len(), 5);
}

/// Take the run away from the process that holds `lease.json` in `dir`.
fn taken_over(dir: &Path) {
    let path = dir.join("lease.json");
    let mut lease: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("lease")).expect("json");
    lease["token"] = json!("foreign-token");
    lease["epoch"] = json!(9);
    std::fs::write(&path, lease.to_string()).expect("plant");
}

#[test]
fn a_process_that_lost_the_lease_does_not_cut_the_journal() {
    let dir = written("torn-foreign");
    let torn = format!("{}{{\"seq\":3,\"pha", dir.text());
    std::fs::write(dir.file(), &torn).expect("torn");
    let held = lease(&dir.0);
    taken_over(&dir.0);

    let error = Journal::open(&dir.0, RUN, &held).expect_err("the lease is gone");
    assert!(matches!(error, JournalWriteError::Lease(_)), "{error}");
    assert!(error.to_string().contains("foreign_lease"), "{error}");
    assert_eq!(dir.text(), torn, "the journal was changed");
}

#[cfg(unix)]
#[test]
fn a_torn_last_line_is_cut_in_place() {
    use std::os::unix::fs::MetadataExt as _;

    let dir = written("torn-in-place");
    let whole = dir.text();
    std::fs::write(dir.file(), format!("{whole}{{\"seq\":3")).expect("torn");
    let inode = std::fs::metadata(dir.file()).expect("metadata").ino();

    let held = lease(&dir.0);
    let journal = Journal::open(&dir.0, RUN, &held).expect("open");
    assert_eq!(journal.entries()[3]["bytes"], 8);
    assert!(dir.text().starts_with(&whole));
    assert_eq!(
        std::fs::metadata(dir.file()).expect("metadata").ino(),
        inode,
        "another open handle must not be left on a replaced file"
    );
}

#[test]
fn damage_stops_the_run_and_leaves_the_file_as_it_is() {
    for (label, damage) in [
        ("garbage", ("{\"phase\":\"result\"", "{{{garbage")),
        ("edited", ("\"hi\"", "\"ho\"")),
        ("blank", ("\n", "\n\n")),
        (
            "escape",
            (
                "\"result_sha256\"",
                "\"receipt\":\"../../x\",\"result_sha256\"",
            ),
        ),
    ] {
        let dir = written(label);
        let damaged = dir.text().replacen(damage.0, damage.1, 1);
        std::fs::write(dir.file(), &damaged).expect("plant");

        let error = journal::read(&dir.0, RUN).expect_err(label);
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("journal_corrupt"), "{error}");
        let held = lease(&dir.0);
        let error = Journal::open(&dir.0, RUN, &held).expect_err(label);
        assert!(matches!(error, JournalWriteError::Io(_)), "{error}");
        assert!(error.to_string().contains("journal_corrupt"), "{error}");
        assert_eq!(dir.text(), damaged, "{label}: the journal was rewritten");
    }
}

#[test]
fn a_journal_that_cannot_be_read_is_an_error_and_not_an_empty_run() {
    let dir = Dir::new("unreadable");
    std::fs::create_dir(dir.file()).expect("a directory in the journal's place");
    assert!(journal::read(&dir.0, RUN).is_err());
    let held = lease(&dir.0);
    assert!(Journal::open(&dir.0, RUN, &held).is_err());
}

#[test]
fn a_process_that_lost_the_lease_cannot_append() {
    let now = now_ms();
    for (code, token, epoch, renewed) in [
        ("foreign_lease", Some("foreign-token"), 2, now),
        ("lease_expired", None, 1, now - 120_000),
    ] {
        let dir = Dir::new(code);
        let held = lease(&dir.0);
        let mut journal = Journal::open(&dir.0, RUN, &held).expect("open");
        journal.append(entry::intent(&model(1))).expect("append");
        let before = dir.text();

        let path = dir.0.join("lease.json");
        let mut planted: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("lease")).expect("json");
        if let Some(token) = token {
            planted["token"] = json!(token);
        }
        planted["epoch"] = json!(epoch);
        planted["renewed_at_ms"] = json!(renewed);
        std::fs::write(&path, planted.to_string()).expect("plant");

        let error = journal
            .append(json!({"phase": "tracker", "subject": "started", "comment_id": "c"}))
            .expect_err("a stale holder must not append");
        assert!(matches!(error, JournalWriteError::Lease(_)), "{error}");
        assert!(error.to_string().contains(code), "{error}");
        assert_eq!(journal.entries().len(), 1);
        assert_eq!(dir.text(), before);
        journal::read(&dir.0, RUN).expect("the chain is intact");
    }
}

/// Grow the journal of `dir` with valid `tracker` entries until it is exactly `target`
/// bytes, and return the text.
fn grow_to(dir: &Dir, target: u64) -> String {
    let mut text = dir.text();
    let mut entries = journal::read(&dir.0, RUN).expect("read");
    let mut previous = molly_verify::sha256_hex(text.lines().last().expect("a line").as_bytes());
    while (text.len() as u64) < target {
        let mut body =
            json!({"phase": "tracker", "subject": "started", "comment_id": "c", "pad": ""});
        let line_len = |body: &Value| {
            entry::seal(body.clone(), entries.len(), 1, 0, &previous)
                .to_string()
                .len()
                + 1
        };
        let base = line_len(&body) as u64;
        let left = target - text.len() as u64;
        // Leave no gap smaller than the shortest line that can follow.
        let want = if left < base + base {
            left
        } else {
            left.min(4 * 1024 * 1024)
        };
        let pad = usize::try_from(want.saturating_sub(base)).expect("pad");
        body["pad"] = json!("x".repeat(pad));
        let sealed = entry::seal(body, entries.len(), 1, 0, &previous);
        let line = sealed.to_string();
        previous = molly_verify::sha256_hex(line.as_bytes());
        text.push_str(&line);
        text.push('\n');
        entries.push(sealed);
    }
    std::fs::write(dir.file(), &text).expect("write");
    text
}

#[cfg(unix)]
#[test]
fn a_symlinked_journal_is_refused_and_its_target_is_left_alone() {
    for (label, content) in [("empty", ""), ("content", "{}\n")] {
        let dir = Dir::new(label);
        let outside = dir.0.join("outside.jsonl");
        std::fs::write(&outside, content).expect("outside");
        std::os::unix::fs::symlink(&outside, dir.file()).expect("symlink");

        let error = journal::read(&dir.0, RUN).expect_err("read must refuse a symlink");
        assert!(error.to_string().contains("symlink"), "{label}: {error}");
        let held = lease(&dir.0);
        let error = Journal::open(&dir.0, RUN, &held).expect_err("open must refuse a symlink");
        assert!(error.to_string().contains("symlink"), "{label}: {error}");
        assert_eq!(std::fs::read_to_string(&outside).expect("outside"), content);
        assert!(dir.file().is_symlink());
    }

    // A dangling symlink is refused too, and nothing is created at its target.
    let dir = Dir::new("dangling");
    let outside = dir.0.join("missing.jsonl");
    std::os::unix::fs::symlink(&outside, dir.file()).expect("symlink");
    assert!(journal::read(&dir.0, RUN).is_err());
    let held = lease(&dir.0);
    assert!(Journal::open(&dir.0, RUN, &held).is_err());
    assert!(!outside.exists(), "the dangling target was created");
}

#[test]
fn a_journal_of_exactly_the_cap_is_read_and_one_byte_more_is_refused() {
    let dir = written("cap-read");
    let text = grow_to(&dir, JOURNAL_MAX_BYTES);
    assert_eq!(text.len() as u64, JOURNAL_MAX_BYTES);
    let entries = journal::read(&dir.0, RUN).expect("a journal at the cap is read");
    assert!(entries.len() > 3);

    let mut bigger = text.clone().into_bytes();
    bigger.extend_from_slice(b"\n");
    std::fs::write(dir.file(), &bigger).expect("write");
    let error = journal::read(&dir.0, RUN).expect_err("over the cap");
    assert!(error.to_string().contains("over 33554432 bytes"), "{error}");
    let held = lease(&dir.0);
    let error = Journal::open(&dir.0, RUN, &held).expect_err("over the cap");
    assert!(error.to_string().contains("over 33554432 bytes"), "{error}");
    assert_eq!(std::fs::read(dir.file()).expect("unchanged"), bigger);
}

#[test]
fn an_append_that_would_pass_the_cap_is_refused_and_writes_nothing() {
    let dir = written("cap-append");
    let held = lease(&dir.0);
    // One byte under the cap: the next entry cannot fit.
    let text = grow_to(&dir, JOURNAL_MAX_BYTES - 1);
    let mut journal = Journal::open(&dir.0, RUN, &held).expect("open at the cap");
    let before = journal.entries().len();
    let error = journal
        .append(json!({"phase": "tracker", "subject": "started", "comment_id": "c"}))
        .expect_err("the append would pass the cap");
    assert!(error.to_string().contains("over 33554432 bytes"), "{error}");
    assert_eq!(journal.entries().len(), before);
    assert_eq!(dir.text(), text, "nothing was appended");
}
