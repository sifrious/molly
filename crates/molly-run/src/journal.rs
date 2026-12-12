//! The typed command journal (MME-9526).
//!
//! Every effectful step of a run is a typed [`Command`] with an idempotency key. The
//! journal (`journal.jsonl`) is append-only, fsynced and hash-chained, and it is the
//! source of truth for what happened:
//!
//! - `intent`: the command is about to run (written before the model is asked or the
//!   verifier is started).
//! - `result`: the command finished; the line carries the full result.
//! - `interrupted`: an intent whose holder died before a result. The request was still
//!   sent, so it is accounted once and the command is run again.
//! - `tracker`: an optional tracker post was made for a journal entry (MME-9531).
//!
//! Recovery replays the journal: a command whose key already has a result is never run
//! again, and `receipts/*.json` are *projections* of journal results. They are rewritten
//! whenever they are missing or differ from the journal, so a lost or edited receipt file
//! cannot change what the run did. A broken hash chain is `journal_corrupt` and stops the
//! run rather than guessing.
//!
//! A torn last line from a crash (no trailing newline, nothing after it) is discarded
//! on reopen, as for the checkpoint log. A bad line followed by more content is
//! `journal_corrupt`, exit 1, and the file is left as it is.
//!
//! Receipt file names are derived from the typed command (`model-NNN`, `verify-NNN`,
//! `finalize`, `interrupted-NNN-eN`). A stored `receipt` that does not match, or that
//! is not a plain file name, is `journal_corrupt` and is never written as a path.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::durable::{
    self, JOURNAL_MAX_BYTES, Lease, LeaseError, LeaseFence, Store, now_ms, read_existing_regular,
    refuse_if_over_size, valid_receipt_name, write_atomic,
};

/// One typed, idempotent step of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Ask the local model for a patch. `prompt_sha256` pins exactly what is asked.
    ModelRequest {
        attempt: usize,
        stage: String,
        prompt_sha256: String,
    },
    /// Run the independent verifier over one exact diff.
    Verify { attempt: usize, diff_sha256: String },
    /// Conclude the run and write its final receipt.
    Conclude,
}

impl Command {
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Command::ModelRequest { .. } => "model_request",
            Command::Verify { .. } => "verify",
            Command::Conclude => "conclude",
        }
    }

    /// The typed inputs; they are what the idempotency key is made from.
    #[must_use]
    pub fn inputs(&self) -> Value {
        match self {
            Command::ModelRequest {
                attempt,
                stage,
                prompt_sha256,
            } => json!({"attempt": attempt, "stage": stage, "prompt_sha256": prompt_sha256}),
            Command::Verify {
                attempt,
                diff_sha256,
            } => json!({"attempt": attempt, "diff_sha256": diff_sha256}),
            Command::Conclude => json!({}),
        }
    }

    #[must_use]
    pub fn inputs_sha256(&self) -> String {
        sha256_hex(self.inputs().to_string().as_bytes())
    }

    /// The same command in the same run always has the same key.
    #[must_use]
    pub fn key(&self, run_id: &str) -> String {
        sha256_hex(format!("{run_id}|{}|{}", self.kind(), self.inputs_sha256()).as_bytes())
    }

    /// The receipt file this command's result is projected to.
    #[must_use]
    pub fn receipt_name(&self) -> String {
        match self {
            Command::ModelRequest { attempt, .. } => format!("model-{attempt:03}"),
            Command::Verify { attempt, .. } => format!("verify-{attempt:03}"),
            Command::Conclude => "finalize".to_owned(),
        }
    }

    fn attempt(&self) -> Option<usize> {
        match self {
            Command::ModelRequest { attempt, .. } | Command::Verify { attempt, .. } => {
                Some(*attempt)
            }
            Command::Conclude => None,
        }
    }
}

/// What replaying the journal found.
#[derive(Debug, Default)]
struct Replay {
    /// key -> (receipt name, result)
    results: HashMap<String, (String, Value)>,
    /// (key, epoch, attempt) of intents, in order.
    intents: Vec<(String, u64, Option<usize>)>,
    /// (key, epoch) already settled as interrupted.
    interrupted_keys: HashSet<(String, u64)>,
    /// (attempt, receipt name, record) in order.
    interrupted: Vec<(Option<usize>, String, Value)>,
    /// Journal keys that already have a tracker post.
    posted: HashSet<String>,
}

#[derive(Debug)]
pub struct Journal {
    store: Store,
    path: PathBuf,
    file: File,
    seq: usize,
    epoch: u64,
    run_id: String,
    last_sha: String,
    replay: Replay,
    fence: Option<LeaseFence>,
}

/// An error from a journal write: I/O, or the holder no longer has the lease.
#[derive(Debug)]
pub enum JournalWriteError {
    Io(std::io::Error),
    Lease(LeaseError),
}

impl std::fmt::Display for JournalWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JournalWriteError::Io(error) => write!(formatter, "{error}"),
            JournalWriteError::Lease(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for JournalWriteError {}

impl From<std::io::Error> for JournalWriteError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<LeaseError> for JournalWriteError {
    fn from(error: LeaseError) -> Self {
        Self::Lease(error)
    }
}

fn corrupt(seq: usize, why: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("journal_corrupt at seq {seq}: {why}"),
    )
}

/// Split `journal.jsonl` into complete lines. Only an unterminated last line is a
/// torn tail. Any bad line followed by more content is [`journal_corrupt`] and the
/// caller must leave the file as it is.
fn classify_lines(text: &str) -> std::io::Result<(Vec<&str>, Option<usize>)> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut complete = Vec::new();
    let mut torn = None;
    for (index, line) in lines.iter().enumerate() {
        let terminated = line.ends_with('\n');
        let parses = serde_json::from_str::<Value>(line.trim_end()).is_ok();
        if terminated && parses {
            complete.push(*line);
        } else if !terminated && index + 1 == lines.len() {
            torn = Some(line.len());
        } else {
            return Err(corrupt(
                index,
                &format!(
                    "line is not a complete JSON record and {} line(s) follow it; refusing to drop them",
                    lines.len() - index - 1
                ),
            ));
        }
    }
    Ok((complete, torn))
}

fn replay_lines(complete: &[&str]) -> std::io::Result<(Replay, String)> {
    let mut replay = Replay::default();
    let mut previous = String::new();
    for (index, line) in complete.iter().enumerate() {
        let entry: Value = serde_json::from_str(line.trim_end())
            .map_err(|error| corrupt(index, &error.to_string()))?;
        if entry["seq"].as_u64() != u64::try_from(index).ok() {
            return Err(corrupt(index, "sequence gap"));
        }
        if entry["prev_sha256"].as_str() != Some(previous.as_str()) {
            return Err(corrupt(index, "hash chain broken"));
        }
        previous = sha256_hex(line.trim_end().as_bytes());
        Journal::fold(&mut replay, &entry, index)?;
    }
    Ok((replay, previous))
}

/// The receipt file a journal line projects to, derived from the typed command
/// rather than from the stored `receipt` field (which is untrusted input).
fn derived_receipt(entry: &Value, index: usize) -> std::io::Result<Option<String>> {
    let attempt = entry["inputs"]["attempt"]
        .as_u64()
        .and_then(|value| usize::try_from(value).ok());
    let name = match entry["phase"].as_str() {
        Some("result") => match entry["command"].as_str() {
            Some("model_request") => format!(
                "model-{:03}",
                attempt.ok_or_else(|| corrupt(index, "result is missing attempt"))?
            ),
            Some("verify") => format!(
                "verify-{:03}",
                attempt.ok_or_else(|| corrupt(index, "result is missing attempt"))?
            ),
            Some("conclude") => "finalize".to_owned(),
            _ => return Err(corrupt(index, "result has an unknown command")),
        },
        Some("interrupted") => {
            let lost = entry["lost_epoch"]
                .as_u64()
                .ok_or_else(|| corrupt(index, "interrupted entry is missing lost_epoch"))?;
            format!("interrupted-{:03}-e{lost}", attempt.unwrap_or(0))
        }
        _ => return Ok(None),
    };
    if !valid_receipt_name(&name) {
        return Err(corrupt(
            index,
            "derived receipt name is not a plain file name",
        ));
    }
    if let Some(stored) = entry["receipt"].as_str()
        && stored != name
    {
        return Err(corrupt(index, "receipt name does not match the command"));
    }
    Ok(Some(name))
}

impl Journal {
    /// Open the journal for appending under `epoch`: discard a torn last line, verify the
    /// hash chain, replay it, and rebuild any receipt file that is missing or differs.
    ///
    /// # Errors
    ///
    /// Returns an I/O error, or `journal_corrupt` when the chain or a line is broken.
    pub fn open(store: &Store, epoch: u64, run_id: &str) -> std::io::Result<Self> {
        Self::open_fenced(store, epoch, run_id, None).map_err(|error| match error {
            JournalWriteError::Io(error) => error,
            JournalWriteError::Lease(error) => std::io::Error::other(error.to_string()),
        })
    }

    /// Open the journal and refuse every later append unless `lease` is still live.
    ///
    /// # Errors
    ///
    /// Returns an I/O error, `journal_corrupt`, or a lease error if a torn tail cannot
    /// be recorded because the lease was lost.
    pub fn open_fenced(
        store: &Store,
        epoch: u64,
        run_id: &str,
        lease: Option<&Lease>,
    ) -> Result<Self, JournalWriteError> {
        let path = store.dir.join("journal.jsonl");
        refuse_if_over_size(&path, JOURNAL_MAX_BYTES, 0, "journal.jsonl")?;
        let text = read_existing_regular(&path)?.unwrap_or_default();

        let (complete, torn) = classify_lines(&text)?;
        if torn.is_some() {
            write_atomic(&path, complete.concat().as_bytes())?;
        }

        let (replay, previous) = replay_lines(&complete)?;

        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let mut journal = Self {
            store: store.clone(),
            path,
            file,
            seq: complete.len(),
            epoch,
            run_id: run_id.to_owned(),
            last_sha: previous,
            replay,
            fence: lease.map(Lease::fence),
        };
        if torn.is_some() {
            journal.append_raw(json!({"phase": "torn_tail_discarded"}))?;
        }

        Ok(journal)
    }

    /// Verify an existing journal without rewriting it or projecting receipts.
    ///
    /// A torn last line is tolerated (a crash can leave one) but is not discarded
    /// here, so a concluded replay cannot change the file. Mid-file corruption,
    /// a broken chain, or a hostile receipt name is [`journal_corrupt`].
    ///
    /// # Errors
    ///
    /// Returns an I/O error, or `journal_corrupt` when the chain or a line is broken.
    pub fn verify(path: &Path) -> std::io::Result<()> {
        refuse_if_over_size(path, JOURNAL_MAX_BYTES, 0, "journal.jsonl")?;
        let text = read_existing_regular(path)?.ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "journal.jsonl is missing")
        })?;
        let (complete, _) = classify_lines(&text)?;
        replay_lines(&complete)?;
        Ok(())
    }

    /// Read the complete lines of an existing journal without rewriting it.
    ///
    /// A torn last line is tolerated and omitted, as with [`verify`]. Mid-file
    /// corruption or a broken chain is [`journal_corrupt`].
    ///
    /// # Errors
    ///
    /// Returns an I/O error, or `journal_corrupt` when the chain or a line is broken.
    pub fn read_entries(path: &Path) -> std::io::Result<Vec<Value>> {
        let text = std::fs::read_to_string(path)?;
        let (complete, _) = classify_lines(&text)?;
        replay_lines(&complete)?;
        complete
            .iter()
            .map(|line| {
                serde_json::from_str(line)
                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
            })
            .collect()
    }

    fn fold(replay: &mut Replay, entry: &Value, index: usize) -> std::io::Result<()> {
        let key = entry["key"].as_str().unwrap_or_default().to_owned();
        let epoch = entry["epoch"].as_u64().unwrap_or(0);
        let attempt = entry["inputs"]["attempt"]
            .as_u64()
            .and_then(|value| usize::try_from(value).ok());
        let receipt = derived_receipt(entry, index)?.unwrap_or_default();
        match entry["phase"].as_str() {
            Some("intent") => replay.intents.push((key, epoch, attempt)),
            Some("result") => {
                if entry["result_sha256"].as_str()
                    != Some(sha256_hex(entry["result"].to_string().as_bytes()).as_str())
                {
                    return Err(corrupt(index, "result digest does not match"));
                }
                replay
                    .results
                    .insert(key, (receipt, entry["result"].clone()));
            }
            Some("interrupted") => {
                replay
                    .interrupted_keys
                    .insert((key, entry["lost_epoch"].as_u64().unwrap_or(0)));
                replay
                    .interrupted
                    .push((attempt, receipt, entry["result"].clone()));
            }
            Some("tracker") => {
                replay
                    .posted
                    .insert(entry["subject"].as_str().unwrap_or_default().to_owned());
            }
            Some("torn_tail_discarded") => {}
            _ => return Err(corrupt(index, "unknown phase")),
        }
        Ok(())
    }

    fn write_line(&mut self, mut body: Value) -> std::io::Result<()> {
        body["seq"] = json!(self.seq);
        body["epoch"] = json!(self.epoch);
        body["at_ms"] = json!(now_ms());
        body["prev_sha256"] = json!(self.last_sha);
        let line = body.to_string();
        let adding = u64::try_from(line.len().saturating_add(1)).unwrap_or(u64::MAX);
        refuse_if_over_size(&self.path, JOURNAL_MAX_BYTES, adding, "journal.jsonl")?;
        self.file.write_all(format!("{line}\n").as_bytes())?;
        self.file.sync_data()?;
        self.last_sha = sha256_hex(line.as_bytes());
        Self::fold(&mut self.replay, &body, self.seq)?;
        self.seq += 1;

        Ok(())
    }

    /// Append one line. When the journal is fenced, this re-validates the holder and
    /// epoch under `lease.lock` so a stale writer cannot break the hash chain after a
    /// takeover.
    fn append_raw(&mut self, body: Value) -> Result<(), JournalWriteError> {
        if let Some(fence) = self.fence.clone() {
            durable::with_lock_result(&fence.dir, || {
                durable::assert_live_holder(&fence)?;
                self.write_line(body).map_err(JournalWriteError::Io)
            })
        } else {
            self.write_line(body).map_err(JournalWriteError::Io)
        }
    }

    fn entry(&self, command: &Command, phase: &str) -> Value {
        json!({
            "phase": phase,
            "command": command.kind(),
            "key": command.key(&self.run_id),
            "inputs": command.inputs(),
            "inputs_sha256": command.inputs_sha256(),
            "receipt": command.receipt_name(),
        })
    }

    /// The result of a command that already finished, by key.
    #[must_use]
    pub fn result(&self, command: &Command) -> Option<&Value> {
        self.replay
            .results
            .get(&command.key(&self.run_id))
            .map(|(_, result)| result)
    }

    /// Record that a command is about to run. Written and fsynced first.
    ///
    /// # Errors
    ///
    /// Returns the I/O error from the append, or a lease error when the fence is lost.
    pub fn begin(&mut self, command: &Command) -> Result<(), JournalWriteError> {
        let body = self.entry(command, "intent");
        self.append_raw(body)
    }

    /// Record a command's result and project it to its receipt file.
    ///
    /// # Errors
    ///
    /// Returns the I/O error from the append or the receipt write, or a lease error
    /// when the fence is lost.
    pub fn complete(&mut self, command: &Command, result: &Value) -> Result<(), JournalWriteError> {
        let mut body = self.entry(command, "result");
        body["result"] = result.clone();
        body["result_sha256"] = json!(sha256_hex(result.to_string().as_bytes()));
        self.append_raw(body)?;
        self.store
            .put_receipt(&command.receipt_name(), result)
            .map_err(JournalWriteError::Io)
    }

    /// Epochs older than this one that began `command` and never recorded a result or an
    /// interruption. The request was sent, so each is accounted exactly once.
    #[must_use]
    pub fn lost_epochs(&self, command: &Command) -> Vec<u64> {
        let key = command.key(&self.run_id);
        if self.replay.results.contains_key(&key) {
            return Vec::new();
        }
        let mut lost: Vec<u64> = self
            .replay
            .intents
            .iter()
            .filter(|(known, epoch, _)| {
                *known == key
                    && *epoch < self.epoch
                    && !self
                        .replay
                        .interrupted_keys
                        .contains(&(key.clone(), *epoch))
            })
            .map(|(_, epoch, _)| *epoch)
            .collect();
        lost.dedup();
        lost
    }

    /// Settle a lost intent as interrupted and project its receipt.
    ///
    /// # Errors
    ///
    /// Returns the I/O error from the append or the receipt write, or a lease error
    /// when the fence is lost.
    pub fn interrupt(
        &mut self,
        command: &Command,
        lost_epoch: u64,
        record: &Value,
    ) -> Result<(), JournalWriteError> {
        let name = format!(
            "interrupted-{:03}-e{lost_epoch}",
            command.attempt().unwrap_or(0)
        );
        let mut body = self.entry(command, "interrupted");
        body["receipt"] = json!(name);
        body["lost_epoch"] = json!(lost_epoch);
        body["result"] = record.clone();
        self.append_raw(body)?;
        self.store
            .put_receipt(&name, record)
            .map_err(JournalWriteError::Io)
    }

    /// Interrupted-request records for one attempt, from the journal, in order.
    #[must_use]
    pub fn interrupted(&self, attempt: usize) -> Vec<Value> {
        self.replay
            .interrupted
            .iter()
            .filter(|(known, _, _)| *known == Some(attempt))
            .map(|(_, _, record)| record.clone())
            .collect()
    }

    /// Rewrite every receipt file that is missing or differs from the journal.
    /// Returns the receipt names it had to rebuild.
    ///
    /// # Errors
    ///
    /// Returns the I/O error from a receipt write.
    pub fn project_all(&self) -> std::io::Result<Vec<String>> {
        let mut rebuilt = Vec::new();
        let mut wanted: Vec<(&String, &Value)> = self
            .replay
            .results
            .values()
            .map(|(name, result)| (name, result))
            .chain(
                self.replay
                    .interrupted
                    .iter()
                    .map(|(_, name, record)| (name, record)),
            )
            .collect();
        wanted.sort_by(|left, right| left.0.cmp(right.0));
        for (name, result) in wanted {
            if self.store.receipt(name).as_ref() != Some(result) {
                self.store.put_receipt(name, result)?;
                rebuilt.push(name.clone());
            }
        }

        Ok(rebuilt)
    }

    /// Has a tracker post been recorded for this journal subject?
    #[must_use]
    pub fn tracker_posted(&self, subject: &str) -> bool {
        self.replay.posted.contains(subject)
    }

    /// Record a tracker post for `subject` (a journal entry key, or `started`).
    ///
    /// # Errors
    ///
    /// Returns the I/O error from the append, or a lease error when the fence is lost.
    pub fn record_tracker(
        &mut self,
        subject: &str,
        comment_id: &str,
    ) -> Result<(), JournalWriteError> {
        self.append_raw(json!({"phase": "tracker", "subject": subject, "comment_id": comment_id}))
    }

    /// Every entry in order, as written.
    #[must_use]
    pub fn entries(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.path)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(label: &str) -> Store {
        let dir = std::env::temp_dir().join(format!(
            "molly-journal-{label}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        Store::open(&dir).expect("store")
    }

    fn model(attempt: usize) -> Command {
        Command::ModelRequest {
            attempt,
            stage: "implement".to_owned(),
            prompt_sha256: "ab".repeat(32),
        }
    }

    #[test]
    fn keys_are_stable_per_run_and_differ_by_input() {
        assert_eq!(model(1).key("run-a"), model(1).key("run-a"));
        assert_ne!(model(1).key("run-a"), model(1).key("run-b"));
        assert_ne!(model(1).key("run-a"), model(2).key("run-a"));
        assert_ne!(
            model(1).key("run-a"),
            Command::Verify {
                attempt: 1,
                diff_sha256: "ab".repeat(32)
            }
            .key("run-a")
        );
    }

    #[test]
    fn a_result_survives_reopen_and_rebuilds_a_deleted_receipt() {
        let store = store("reopen");
        let mut journal = Journal::open(&store, 1, "run-a").expect("open");
        journal.begin(&model(1)).expect("begin");
        journal
            .complete(&model(1), &json!({"response": "hi"}))
            .expect("complete");
        drop(journal);
        std::fs::remove_file(store.dir.join("receipts/model-001.json")).expect("remove");

        let journal = Journal::open(&store, 2, "run-a").expect("reopen");
        assert_eq!(journal.result(&model(1)), Some(&json!({"response": "hi"})));
        assert_eq!(journal.project_all().expect("project"), vec!["model-001"]);
        assert_eq!(store.receipt("model-001"), Some(json!({"response": "hi"})));
    }

    #[test]
    fn an_edited_receipt_is_overwritten_from_the_journal() {
        let store = store("edit");
        let mut journal = Journal::open(&store, 1, "run-a").expect("open");
        journal
            .complete(&model(1), &json!({"response": "real"}))
            .expect("complete");
        store
            .put_receipt("model-001", &json!({"response": "forged"}))
            .expect("forge");
        assert_eq!(journal.project_all().expect("project"), vec!["model-001"]);
        assert_eq!(
            store.receipt("model-001"),
            Some(json!({"response": "real"}))
        );
    }

    #[test]
    fn a_lost_intent_is_interrupted_exactly_once() {
        let store = store("lost");
        let mut first = Journal::open(&store, 1, "run-a").expect("open");
        first.begin(&model(1)).expect("begin");
        drop(first);

        let mut second = Journal::open(&store, 2, "run-a").expect("open");
        assert_eq!(second.lost_epochs(&model(1)), vec![1]);
        second
            .interrupt(&model(1), 1, &json!({"outcome": "interrupted"}))
            .expect("interrupt");
        assert!(second.lost_epochs(&model(1)).is_empty());
        assert_eq!(second.interrupted(1).len(), 1);
        drop(second);

        let third = Journal::open(&store, 3, "run-a").expect("open");
        assert!(third.lost_epochs(&model(1)).is_empty(), "settled once");
        assert_eq!(third.interrupted(1).len(), 1);
    }

    #[test]
    fn a_torn_last_line_is_discarded_and_a_tampered_line_stops_the_run() {
        let store = store("torn");
        let mut journal = Journal::open(&store, 1, "run-a").expect("open");
        journal.begin(&model(1)).expect("begin");
        journal
            .complete(&model(1), &json!({"response": "hi"}))
            .expect("complete");
        drop(journal);
        let path = store.dir.join("journal.jsonl");

        let mut file = OpenOptions::new().append(true).open(&path).expect("open");
        file.write_all(b"{\"seq\":2,\"phase\":\"res").expect("torn");
        drop(file);
        let journal = Journal::open(&store, 2, "run-a").expect("a torn tail is not fatal");
        assert!(journal.result(&model(1)).is_some());
        drop(journal);

        let text = std::fs::read_to_string(&path).expect("read");
        std::fs::write(&path, text.replacen("hi", "ho", 1)).expect("tamper");
        let error = Journal::open(&store, 3, "run-a").expect_err("tampering is detected");
        assert!(error.to_string().contains("journal_corrupt"), "{error}");
    }

    #[test]
    fn removing_a_line_breaks_the_chain() {
        let store = store("gap");
        let mut journal = Journal::open(&store, 1, "run-a").expect("open");
        journal.begin(&model(1)).expect("begin");
        journal
            .complete(&model(1), &json!({"response": "hi"}))
            .expect("complete");
        drop(journal);
        let path = store.dir.join("journal.jsonl");
        let text = std::fs::read_to_string(&path).expect("read");
        let kept: Vec<&str> = text.lines().skip(1).collect();
        std::fs::write(&path, format!("{}\n", kept.join("\n"))).expect("cut");

        assert!(Journal::open(&store, 2, "run-a").is_err());
    }

    fn write_model_result(store: &Store) -> PathBuf {
        let mut journal = Journal::open(store, 1, "run-a").expect("open");
        journal.begin(&model(1)).expect("begin");
        journal
            .complete(&model(1), &json!({"response": "hi"}))
            .expect("complete");
        // A third chained line, so mid-file damage has something after it.
        journal.begin(&model(2)).expect("begin 2");
        drop(journal);
        store.dir.join("journal.jsonl")
    }

    fn rechain(text: &str) -> String {
        let mut previous = String::new();
        let mut out = String::new();
        for (index, line) in text.lines().enumerate() {
            let mut entry: Value = serde_json::from_str(line).expect("json");
            entry["seq"] = json!(index);
            entry["prev_sha256"] = json!(previous);
            let line = entry.to_string();
            previous = sha256_hex(line.as_bytes());
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    #[test]
    fn a_corrupt_middle_line_fails_loudly_and_drops_nothing() {
        let store = store("mid-garbage");
        let path = write_model_result(&store);
        let original = std::fs::read(&path).expect("read");
        let lines: Vec<&[u8]> = original.split_inclusive(|byte| *byte == b'\n').collect();
        assert!(lines.len() >= 3, "need a mid-file line");
        let mut rebuilt = Vec::from(b"{{{garbage\n".as_slice());
        for line in &lines[1..] {
            rebuilt.extend_from_slice(line);
        }
        std::fs::write(&path, &rebuilt).expect("plant");

        let error = Journal::open(&store, 2, "run-a").expect_err("mid-file garbage");
        assert!(error.to_string().contains("journal_corrupt"), "{error}");
        assert_eq!(
            std::fs::read(&path).expect("unchanged"),
            rebuilt,
            "the journal must not be rewritten"
        );
        assert!(
            Journal::verify(&path).is_err(),
            "verify must also refuse mid-file garbage"
        );
    }

    #[test]
    fn a_blank_line_in_the_middle_is_corruption_not_a_torn_tail() {
        let store = store("mid-blank");
        let path = write_model_result(&store);
        let original = std::fs::read_to_string(&path).expect("read");
        let mut parts: Vec<&str> = original.split_inclusive('\n').collect();
        assert!(parts.len() >= 2);
        parts.insert(1, "\n");
        let damaged = parts.concat();
        std::fs::write(&path, &damaged).expect("plant");

        let error = Journal::open(&store, 2, "run-a").expect_err("blank line");
        assert!(error.to_string().contains("journal_corrupt"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).expect("unchanged"), damaged);
        assert!(
            store.receipt("model-001").is_some(),
            "the receipt is left alone"
        );
    }

    #[test]
    fn a_newline_terminated_bad_last_line_is_corruption_not_a_torn_tail() {
        let store = store("bad-last");
        let path = write_model_result(&store);
        let original = std::fs::read_to_string(&path).expect("read");
        let damaged = format!("{original}{{not json}}\n");
        std::fs::write(&path, &damaged).expect("plant");
        let error = Journal::open(&store, 2, "run-a").expect_err("terminated junk");
        assert!(error.to_string().contains("journal_corrupt"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).expect("unchanged"), damaged);
    }

    #[test]
    fn a_hostile_receipt_name_is_refused_and_writes_nothing_outside_the_run() {
        let store = store("receipt-escape");
        let path = write_model_result(&store);
        let original = std::fs::read_to_string(&path).expect("read");
        let parent = store.dir.parent().expect("parent").to_path_buf();
        let stem = format!("escape-175-{}-{}", std::process::id(), now_ms());
        let outside = parent.join(format!("{stem}.json"));
        let abs = std::env::temp_dir().join(format!(
            "ABS-ESCAPE-175-{}-{}",
            std::process::id(),
            now_ms()
        ));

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
            let chained = rechain(&edited);
            std::fs::write(&path, &chained).expect("plant");

            let error = Journal::open(&store, 2, "run-a").expect_err(&planted);
            assert!(
                error.to_string().contains("journal_corrupt"),
                "{planted}: {error}"
            );
            assert_eq!(
                std::fs::read_to_string(&path).expect("unchanged"),
                chained,
                "{planted}: journal rewritten"
            );
            assert!(!outside.exists(), "{planted}: wrote {outside:?}");
            assert!(
                !abs.with_extension("json").exists()
                    && !PathBuf::from(format!("{}.json", abs.display())).exists(),
                "{planted}: wrote an absolute receipt"
            );
        }
        assert!(!outside.exists());
    }

    #[test]
    fn append_refuses_to_write_after_the_lease_is_lost() {
        let store = store("lease-fence");
        let (lease, _) = Lease::acquire(&store.dir, "run-a", 60_000).expect("lease");
        let mut journal =
            Journal::open_fenced(&store, lease.epoch, "run-a", Some(&lease)).expect("open");
        journal.begin(&model(1)).expect("begin");
        let path = store.dir.join("journal.jsonl");
        let before = std::fs::read_to_string(&path).expect("read");
        drop(lease);
        std::fs::write(
            store.dir.join("lease.json"),
            serde_json::to_vec(&json!({
                "lease_id": "lease:run-a:2",
                "token": "foreign-token",
                "holder": {"pid": 1, "node": "local"},
                "epoch": 2,
                "acquired_at_ms": now_ms(),
                "renewed_at_ms": now_ms(),
                "ttl_ms": 60_000,
                "released": false,
            }))
            .expect("json"),
        )
        .expect("plant foreign lease");
        let error = journal
            .record_tracker("started", "comment-id")
            .expect_err("a stale holder must not append");
        assert!(matches!(error, JournalWriteError::Lease(_)), "{error}");
        assert!(error.to_string().contains("foreign_lease"), "{error}");
        assert_eq!(before, std::fs::read_to_string(&path).expect("read"));
        Journal::verify(&path).expect("the chain is intact");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_journal_is_refused() {
        let store = store("journal-symlink");
        let path = store.dir.join("journal.jsonl");
        let outside = store.dir.join("outside.jsonl");
        std::fs::write(&outside, "{}\n").expect("outside");
        std::os::unix::fs::symlink(&outside, &path).expect("symlink");
        let error = Journal::open(&store, 1, "run-a").expect_err("symlink");
        assert!(error.to_string().contains("symlink"), "{error}");
    }

    #[test]
    fn a_conclude_result_is_present_after_it_is_recorded() {
        let store = store("conclude-once");
        let mut journal = Journal::open(&store, 1, "run-a").expect("open");
        journal.begin(&Command::Conclude).expect("begin");
        journal
            .complete(&Command::Conclude, &json!({"verdict": "PASS"}))
            .expect("complete");
        assert!(journal.result(&Command::Conclude).is_some());
    }
}
