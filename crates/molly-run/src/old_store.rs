//! The run state, the checkpoint log and the receipt files that a run wrote before the
//! journal was its only record. This file goes when nothing uses it.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::durable::{now_ms, write_atomic};

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// A receipt file stem: 1 to 100 characters of `A-Z`, `a-z`, `0-9`, `-` or `_`.
///
/// The name is joined under `receipts/`, so a separator, `..`, or an absolute path
/// would leave the run directory. Those are refused here, even if a caller already
/// derived a name from a trusted command.
#[must_use]
pub fn valid_receipt_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// One run's state directory.
#[derive(Debug, Clone)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    /// Open (creating if needed) the state directory for one run.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the directories cannot be created.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir.join("receipts"))?;
        std::fs::create_dir_all(dir.join("work"))?;

        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }

    /// The current run state (`run.json`), if the run has started.
    #[must_use]
    pub fn state(&self) -> Option<Value> {
        read_json(&self.dir.join("run.json"))
    }

    /// Save the run state, raising its `version`.
    ///
    /// # Errors
    ///
    /// Returns the I/O error from [`write_atomic`].
    pub fn save_state(&self, state: &mut Value) -> std::io::Result<()> {
        let version = state["version"].as_u64().unwrap_or(0) + 1;
        state["version"] = json!(version);
        state["updated_at_ms"] = json!(now_ms());
        write_atomic(
            &self.dir.join("run.json"),
            &serde_json::to_vec_pretty(state).unwrap_or_default(),
        )
    }

    /// A receipt by name, if it was written.
    #[must_use]
    pub fn receipt(&self, name: &str) -> Option<Value> {
        read_json(&self.dir.join("receipts").join(format!("{name}.json")))
    }

    /// Write a receipt atomically.
    ///
    /// # Errors
    ///
    /// Returns the I/O error from [`write_atomic`], or
    /// [`std::io::ErrorKind::InvalidInput`] when `name` is not a plain file name.
    pub fn put_receipt(&self, name: &str, receipt: &Value) -> std::io::Result<()> {
        if !valid_receipt_name(name) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("receipt name {name:?} is not a plain file name"),
            ));
        }
        write_atomic(
            &self.dir.join("receipts").join(format!("{name}.json")),
            &serde_json::to_vec_pretty(receipt).unwrap_or_default(),
        )
    }

    /// Every receipt whose name starts with `prefix`, sorted by name.
    #[must_use]
    pub fn receipts(&self, prefix: &str) -> Vec<(String, Value)> {
        let mut found: Vec<(String, Value)> = std::fs::read_dir(self.dir.join("receipts"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let stem = name.strip_suffix(".json")?.to_owned();
                (stem.starts_with(prefix) && !name.starts_with('.'))
                    .then(|| read_json(&entry.path()).map(|value| (stem, value)))?
            })
            .collect();
        found.sort_by(|left, right| left.0.cmp(&right.0));
        found
    }
}

/// The append-only checkpoint log. Each line is fsynced before the step it records
/// is treated as done.
#[derive(Debug)]
pub struct Checkpoints {
    path: PathBuf,
    file: File,
    seq: usize,
    epoch: u64,
}

impl Checkpoints {
    /// Open the log for appending under `epoch`, discarding a torn last line.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the log cannot be read or opened.
    pub fn open(store: &Store, epoch: u64) -> std::io::Result<Self> {
        let path = store.dir.join("checkpoints.jsonl");
        let mut text = String::new();
        if let Ok(mut file) = File::open(&path) {
            file.read_to_string(&mut text)?;
        }

        // Only the last line can be torn by a crash: a write that never finished has no
        // newline. A bad line anywhere else is corruption, and dropping it would also drop
        // every line after it, including model requests that were already paid for. So
        // that fails loudly and the file is left exactly as it is.
        let mut complete = Vec::new();
        let mut torn = None;
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        for (index, line) in lines.iter().enumerate() {
            let terminated = line.ends_with('\n');
            let parses = serde_json::from_str::<Value>(line.trim_end()).is_ok();
            if terminated && parses {
                complete.push(*line);
            } else if !terminated && index + 1 == lines.len() {
                torn = Some(line.len());
            } else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "checkpoints_corrupt: line {} of checkpoints.jsonl is not a complete JSON record and {} line(s) follow it; refusing to drop them",
                        index + 1,
                        lines.len() - index - 1
                    ),
                ));
            }
        }

        if torn.is_some() {
            write_atomic(&path, complete.concat().as_bytes())?;
        }

        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let mut log = Self {
            path,
            file,
            seq: complete.len(),
            epoch,
        };

        if let Some(bytes) = torn {
            log.append("checkpoint.torn_tail_discarded", &json!({"bytes": bytes}))?;
        }

        Ok(log)
    }

    /// Append one checkpoint and fsync it.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the line cannot be written or synced.
    pub fn append(&mut self, kind: &str, data: &Value) -> std::io::Result<()> {
        let line = json!({
            "seq": self.seq,
            "epoch": self.epoch,
            "at_ms": now_ms(),
            "event": kind,
            "data": data,
        });
        self.file.write_all(format!("{line}\n").as_bytes())?;
        self.file.sync_data()?;
        self.seq += 1;

        Ok(())
    }

    /// Every checkpoint written so far.
    #[must_use]
    pub fn all(&self) -> Vec<Value> {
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

    fn dir(label: &str) -> PathBuf {
        let dir = molly_verify::scratch_dir(label);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn a_torn_checkpoint_tail_is_discarded_and_recorded() {
        let dir = dir("checkpoints-torn");
        let store = Store::open(&dir).expect("store");
        {
            let mut log = Checkpoints::open(&store, 1).expect("log");
            log.append("one", &json!({})).expect("append");
        }
        let path = dir.join("checkpoints.jsonl");
        let mut file = OpenOptions::new().append(true).open(&path).expect("open");
        file.write_all(b"{\"seq\":1,\"ev").expect("torn write");
        drop(file);

        let log = Checkpoints::open(&store, 2).expect("reopen");
        let events: Vec<String> = log
            .all()
            .iter()
            .map(|line| line["event"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(events, ["one", "checkpoint.torn_tail_discarded"]);
    }

    #[test]
    fn a_corrupt_middle_line_fails_loudly_and_drops_nothing() {
        let dir = dir("checkpoints-corrupt");
        let store = Store::open(&dir).expect("store");
        let good = |seq: u64, event: &str| {
            format!(
                "{}\n",
                json!({"seq": seq, "epoch": 1, "event": event, "data": {}})
            )
        };
        let text = format!(
            "{}not json at all\n{}{}",
            good(0, "one"),
            good(2, "model.requested"),
            good(3, "model.responded")
        );
        let path = dir.join("checkpoints.jsonl");
        std::fs::write(&path, &text).expect("write");

        let error = Checkpoints::open(&store, 2).expect_err("corrupt");
        assert!(
            error.to_string().starts_with("checkpoints_corrupt: line 2"),
            "{error}"
        );
        assert!(error.to_string().contains("2 line(s) follow"), "{error}");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            text,
            "untouched"
        );
    }

    #[test]
    fn a_newline_terminated_bad_last_line_is_corruption_not_a_torn_tail() {
        let dir = dir("checkpoints-bad-last");
        let store = Store::open(&dir).expect("store");
        let path = dir.join("checkpoints.jsonl");
        std::fs::write(&path, "{\"seq\":0,\"event\":\"one\"}\nnot json\n").expect("write");

        let error = Checkpoints::open(&store, 2).expect_err("corrupt");
        assert!(
            error.to_string().starts_with("checkpoints_corrupt: line 2"),
            "{error}"
        );
    }

    #[test]
    fn receipts_are_atomic_files_listed_by_prefix() {
        let dir = dir("receipts");
        let store = Store::open(&dir).expect("store");
        store
            .put_receipt("model-002", &json!({"n": 2}))
            .expect("put");
        store
            .put_receipt("model-001", &json!({"n": 1}))
            .expect("put");
        store
            .put_receipt("verify-001", &json!({"n": 9}))
            .expect("put");
        let names: Vec<String> = store
            .receipts("model-")
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["model-001", "model-002"]);
        assert_eq!(store.receipt("verify-001").expect("receipt")["n"], 9);
    }
    #[test]
    fn a_hostile_receipt_name_is_refused_and_writes_nothing_outside_the_run() {
        let dir = dir("receipt-escape");
        let store = Store::open(&dir).expect("store");
        let outside = dir.parent().expect("parent").join("escape-175.json");
        for name in [
            "../../../escape-175",
            "../escape-175",
            "/tmp/ABS-ESCAPE-175",
        ] {
            let error = store.put_receipt(name, &json!({"n": 1})).expect_err(name);
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::InvalidInput,
                "{name}: {error}"
            );
            assert!(
                !dir.join("receipts").join(format!("{name}.json")).exists(),
                "{name} must not be joined as a path"
            );
        }
        assert!(!outside.exists(), "nothing was written beside the run dir");
    }
}
