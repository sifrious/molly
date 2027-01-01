//! The decisions log: one JSON line per decision a person made, hash-chained.
//!
//! The log lives outside every workspace, in `~/.molly/gate/decisions.jsonl` of the account
//! (the home directory comes from the user database, not from `$HOME`). Each line is a
//! record:
//!
//! ```text
//! {"schema_version":"molly-gate.decision.v1","seq":1,"id":"dec-000001-test_lock",
//!  "prev":"000…0","at":"2026-12-21T18:55:00Z","at_ms":…,"kind":"test_lock",
//!  "by":{"name","user","tty","ancestry","confirmation"},"body":{…}}
//! ```
//!
//! `prev` is the SHA-256 of the previous line's bytes, so changing, removing, reordering or
//! inserting a line breaks every later link. `head` holds the last `seq` and line hash, written
//! after each append, so cutting lines off the end is caught too. A crash between the two writes
//! leaves the log one valid line ahead of `head`. Nothing is read from such a log. The next
//! decision shows that line to the person, and [`append`] completes `head` before it adds its
//! own. Reading checks all of it and
//! the files themselves (no symbolic link, no second hard link, not writable by group or
//! others, the directory `0700`); a log that fails is never read as decisions and never
//! extended. Only [`append`], which takes a [`Person`], writes a line.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::digest::sha256_hex;
use crate::person::Person;
use crate::time::{now_ms, rfc3339};

/// The record schema.
pub const SCHEMA_VERSION: &str = "molly-gate.decision.v1";
/// `prev` of the first record.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// What a record is about.
pub const KINDS: &[&str] = &[
    "test_lock",
    "approval",
    "choice",
    "project_decision",
    "tier_pin",
    "mapping_confirmation",
];

#[cfg(target_os = "macos")]
pub(crate) const O_NOFOLLOW: i32 = 0x0100;
#[cfg(not(target_os = "macos"))]
pub(crate) const O_NOFOLLOW: i32 = 0o400_000;

/// Where the gate keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateHome {
    dir: PathBuf,
}

impl GateHome {
    /// An explicit directory, for tests and the read-only `audit` and `show`. Crate-private:
    /// another crate gets only [`GateHome::for_this_user`], and the public checks in
    /// [`crate::gate`] resolve the home themselves.
    pub(crate) fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `~/.molly/gate` of the account running this process. The home directory is read from
    /// the user database (`dscl` on macOS, `getent` elsewhere), so neither `$HOME` nor
    /// `MOLLY_HOME` set by an agent can move the log somewhere it prepared.
    pub fn for_this_user() -> Result<Self, LogError> {
        let home = molly_verify::account_home().ok_or_else(|| {
            LogError::Io("Molly could not read this account's home directory.".to_owned())
        })?;
        Ok(Self::at(home.join(".molly").join("gate")))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The folder's real path, links resolved, for a caller that must compare it with the
    /// folder it reads. When the folder does not exist yet, its parent's real path with the
    /// folder's name; when neither exists, the path as it is.
    pub fn real_dir(&self) -> PathBuf {
        if let Ok(real) = std::fs::canonicalize(&self.dir) {
            return real;
        }
        match (self.dir.parent(), self.dir.file_name()) {
            (Some(parent), Some(name)) => std::fs::canonicalize(parent)
                .map_or_else(|_| self.dir.clone(), |real| real.join(name)),
            _ => self.dir.clone(),
        }
    }

    pub fn log_path(&self) -> PathBuf {
        self.dir.join("decisions.jsonl")
    }

    pub fn head_path(&self) -> PathBuf {
        self.dir.join("head")
    }

    fn lock_path(&self) -> PathBuf {
        self.dir.join("decisions.lock")
    }

    /// Where a lock's JUnit report is kept, named by its SHA-256.
    pub fn junit_path(&self, sha256: &str) -> PathBuf {
        self.dir.join("junit").join(format!("{sha256}.xml"))
    }

    /// Where an approval's work-tree snapshot is kept, named by its sha256.
    pub fn snapshot_path(&self, sha256: &str) -> PathBuf {
        self.dir.join("snapshots").join(format!("{sha256}.json"))
    }
}

/// Why the log could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogError {
    /// The log or its files fail a check: someone other than the gate changed them.
    Tampered(String),
    /// The log is one valid line ahead of `head`: a write that did not finish, or a line someone
    /// added by hand.
    Interrupted(String),
    Io(String),
    /// An automatic lock would replace a decision that only a person may replace.
    Refused(String),
}

impl std::fmt::Display for LogError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LogError::Tampered(reason) => write!(
                formatter,
                "DECISION_LOG_INVALID: {reason} Molly reads no decision from this log and adds none to it until a person restores it. Run molly-gate audit."
            ),
            LogError::Interrupted(reason) => write!(
                formatter,
                "DECISION_LOG_INVALID: {reason} Molly reads no decision from this log until a person records the next one, which shows the unfinished one first and completes it."
            ),
            LogError::Io(reason) => write!(formatter, "DECISION_LOG_UNREADABLE: {reason}"),
            LogError::Refused(reason) => write!(formatter, "HUMAN_APPROVAL_REQUIRED: {reason}"),
        }
    }
}

fn tampered(reason: impl Into<String>) -> LogError {
    LogError::Tampered(reason.into())
}

/// One decision as read back from a verified log.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub seq: u64,
    pub id: String,
    pub at: String,
    pub at_ms: i64,
    pub kind: String,
    pub by: Value,
    pub body: Value,
    /// SHA-256 of the record's line.
    pub sha256: String,
}

/// A verified log: every record, and the hash of the last line (the head).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Log {
    pub records: Vec<Record>,
    pub head: Option<(u64, String)>,
}

impl Log {
    /// The latest record of `kind` for which `matches` holds.
    pub fn latest(&self, kind: &str, matches: impl Fn(&Value) -> bool) -> Option<&Record> {
        self.records
            .iter()
            .rev()
            .find(|record| record.kind == kind && matches(&record.body))
    }

    pub fn find(&self, id: &str) -> Option<&Record> {
        self.records.iter().find(|record| record.id == id)
    }
}

pub(crate) fn record_id(seq: u64, kind: &str) -> String {
    format!("dec-{seq:06}-{kind}")
}

/// The line of a record, exactly as written.
pub(crate) fn line(
    seq: u64,
    prev: &str,
    at_ms: i64,
    kind: &str,
    by: &Value,
    body: &Value,
) -> Result<String, LogError> {
    let mut record = Map::new();
    record.insert("schema_version".into(), json!(SCHEMA_VERSION));
    record.insert("seq".into(), json!(seq));
    record.insert("id".into(), json!(record_id(seq, kind)));
    record.insert("prev".into(), json!(prev));
    record.insert("at".into(), json!(rfc3339(at_ms)));
    record.insert("at_ms".into(), json!(at_ms));
    record.insert("kind".into(), json!(kind));
    record.insert("by".into(), by.clone());
    record.insert("body".into(), body.clone());
    serde_json::to_string(&Value::Object(record))
        .map_err(|error| LogError::Io(format!("encode: {error}")))
}

/// Check a file the gate reads: a regular file, no link of either kind, owned like the
/// directory, and not writable by anyone but the owner.
fn check_file(path: &Path, owner: u32) -> Result<std::fs::Metadata, LogError> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meta = std::fs::symlink_metadata(path)
        .map_err(|error| LogError::Io(format!("{name}: {error}")))?;
    if meta.file_type().is_symlink() {
        return Err(tampered(format!("{name} is a symbolic link.")));
    }
    if !meta.file_type().is_file() {
        return Err(tampered(format!("{name} is not a regular file.")));
    }
    if meta.nlink() != 1 {
        return Err(tampered(format!(
            "{name} has {} hard links, so it can be changed under another name.",
            meta.nlink()
        )));
    }
    if meta.uid() != owner {
        return Err(tampered(format!(
            "{name} belongs to another user than its folder."
        )));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(tampered(format!(
            "{name} is writable by group or others (mode {:o}).",
            meta.mode() & 0o777
        )));
    }
    Ok(meta)
}

/// Open a file without following a symbolic link, and make sure it is the file just checked.
fn open_checked(path: &Path, meta: &std::fs::Metadata) -> Result<File, LogError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW)
        .open(path)
        .map_err(|error| tampered(format!("{} cannot be opened ({error}).", path.display())))?;
    let opened = file
        .metadata()
        .map_err(|error| LogError::Io(error.to_string()))?;
    if opened.ino() != meta.ino() || opened.dev() != meta.dev() {
        return Err(tampered(format!(
            "{} was replaced while Molly read it.",
            path.display()
        )));
    }
    Ok(file)
}

/// One-time approval in `~/.molly/gate/settings.json` allowing the local runner to lock the
/// step-4 RED test it authored via `molly-gate lock-test --auto`. Locking still runs and
/// verifies the RED baseline, hashes the test and bootstrap files, and forbids editing the locked
/// test afterward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoLockConfig {
    pub approved_by: String,
    pub approved_at: String,
    pub reason: Option<String>,
}

/// Read the `auto_lock` section of `~/.molly/gate/settings.json`. A missing file, missing
/// section, or `"enabled": false` returns `Ok(None)`. Malformed values return `Err` so a typo
/// never enables automatic locking by accident.
pub fn auto_lock_config(home: &GateHome) -> Result<Option<AutoLockConfig>, LogError> {
    let path = home.dir().join("settings.json");
    let Some(owner) = check_dir(home)? else {
        return Ok(None);
    };
    if std::fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    let meta = check_file(&path, owner)?;
    let mut raw = String::new();
    open_checked(&path, &meta)?
        .read_to_string(&mut raw)
        .map_err(|error| LogError::Io(error.to_string()))?;
    let settings: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|error| LogError::Io(format!("settings.json is not JSON ({error}).")))?;
    let Some(section) = settings.get("auto_lock") else {
        return Ok(None);
    };
    let obj = section.as_object().ok_or_else(|| {
        LogError::Io("settings.json: auto_lock must be a JSON object.".to_owned())
    })?;
    let enabled = obj
        .get("enabled")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| {
            LogError::Io("settings.json: auto_lock.enabled must be a boolean.".to_owned())
        })?;
    if !enabled {
        return Ok(None);
    }
    let approved_by = obj
        .get("approved_by")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            LogError::Io(
                "settings.json: auto_lock.approved_by must be a non-empty string.".to_owned(),
            )
        })?
        .to_owned();
    let approved_at = obj
        .get("approved_at")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            LogError::Io(
                "settings.json: auto_lock.approved_at must be a non-empty string.".to_owned(),
            )
        })?
        .to_owned();
    let reason = obj
        .get("reason")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok(Some(AutoLockConfig {
        approved_by,
        approved_at,
        reason,
    }))
}

/// Write or update the `auto_lock` section of `~/.molly/gate/settings.json` (`0600` inside a
/// `0700` gate folder), preserving any other existing settings such as `person_check`.
pub(crate) fn write_auto_lock_config(
    home: &GateHome,
    config: &AutoLockConfig,
) -> Result<std::path::PathBuf, LogError> {
    use std::io::Write;
    ensure_dir(home)?;
    let path = home.dir().join("settings.json");
    let mut settings = if std::fs::symlink_metadata(&path).is_ok() {
        let owner =
            check_dir(home)?.ok_or_else(|| LogError::Io("gate folder missing".to_owned()))?;
        let meta = check_file(&path, owner)?;
        let mut raw = String::new();
        open_checked(&path, &meta)?
            .read_to_string(&mut raw)
            .map_err(|error| LogError::Io(error.to_string()))?;
        let parsed: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|error| LogError::Io(format!("settings.json is not JSON ({error}).")))?;
        parsed
            .as_object()
            .cloned()
            .ok_or_else(|| LogError::Io("settings.json must be a JSON object.".to_owned()))?
    } else {
        serde_json::Map::new()
    };
    let mut auto_lock = serde_json::Map::new();
    auto_lock.insert("enabled".to_owned(), json!(true));
    auto_lock.insert("approved_by".to_owned(), json!(config.approved_by));
    auto_lock.insert("approved_at".to_owned(), json!(config.approved_at));
    if let Some(reason) = &config.reason {
        auto_lock.insert("reason".to_owned(), json!(reason));
    }
    settings.insert("auto_lock".to_owned(), serde_json::Value::Object(auto_lock));
    let temporary = home
        .dir()
        .join(format!("settings.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)
        .map_err(|error| LogError::Io(format!("settings.json: {error}")))?;
    let serialized = serde_json::to_string_pretty(&serde_json::Value::Object(settings))
        .map_err(|error| LogError::Io(error.to_string()))?;
    file.write_all(
        format!(
            "{serialized}
"
        )
        .as_bytes(),
    )
    .and_then(|()| file.sync_all())
    .map_err(|error| LogError::Io(format!("settings.json: {error}")))?;
    std::fs::rename(&temporary, &path)
        .map_err(|error| LogError::Io(format!("settings.json: {error}")))?;
    Ok(path)
}

/// Whether `~/.molly/gate/settings.json` relaxes the person check: `{"person_check":
/// "relaxed"}`. A missing file or folder means strict. The file is checked like the log; any
/// other content refuses, so a typo never relaxes anything by accident.
pub(crate) fn person_check_relaxed(home: &GateHome) -> Result<bool, LogError> {
    let path = home.dir().join("settings.json");
    let Some(owner) = check_dir(home)? else {
        return Ok(false);
    };
    if std::fs::symlink_metadata(&path).is_err() {
        return Ok(false);
    }
    let meta = check_file(&path, owner)?;
    let mut text = String::new();
    open_checked(&path, &meta)?
        .read_to_string(&mut text)
        .map_err(|error| LogError::Io(error.to_string()))?;
    let settings: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| LogError::Io(format!("settings.json is not JSON ({error}).")))?;
    match settings
        .get("person_check")
        .and_then(serde_json::Value::as_str)
    {
        Some("relaxed") => Ok(true),
        Some("strict") | None => Ok(false),
        Some(other) => Err(LogError::Io(format!(
            "settings.json: person_check is {other:?}; use \"strict\" or \"relaxed\"."
        ))),
    }
}

/// Check the gate folder: a real directory only its owner can enter.
fn check_dir(home: &GateHome) -> Result<Option<u32>, LogError> {
    match std::fs::symlink_metadata(home.dir()) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(tampered("The gate folder is a symbolic link."))
        }
        Ok(meta) if !meta.is_dir() => Err(tampered("The gate folder is not a directory.")),
        Ok(meta) if meta.mode() & 0o077 != 0 => Err(tampered(format!(
            "The gate folder is open to group or others (mode {:o}).",
            meta.mode() & 0o777
        ))),
        Ok(meta) => Ok(Some(meta.uid())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(LogError::Io(error.to_string())),
    }
}

fn read_head(home: &GateHome, owner: u32) -> Result<Option<(u64, String)>, LogError> {
    let path = home.head_path();
    if !path.exists() && std::fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    let meta = check_file(&path, owner)?;
    let mut text = String::new();
    open_checked(&path, &meta)?
        .read_to_string(&mut text)
        .map_err(|error| LogError::Io(error.to_string()))?;
    let head: Value =
        serde_json::from_str(&text).map_err(|_| tampered("head is not valid JSON."))?;
    let seq = head.get("seq").and_then(Value::as_u64);
    let sha = head.get("sha256").and_then(Value::as_str);
    match (seq, sha) {
        (Some(seq), Some(sha)) if head.as_object().is_some_and(|map| map.len() == 2) => {
            Ok(Some((seq, sha.to_owned())))
        }
        _ => Err(tampered("head is not {seq, sha256}.")),
    }
}

/// How long a reader waits between two reads, and how often it reads a log that is ahead of `head`.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(50);
const READS_WHILE_AHEAD: usize = 20;

/// Read and verify the whole log. See the module header for every check. A log that fails is read
/// once more after a moment, because another molly-gate may be between its two writes. A log that
/// is one line ahead is what that looks like, so it gets up to a second for the second write.
pub fn read(home: &GateHome) -> Result<Log, LogError> {
    match load(home) {
        Ok((log, false)) => return Ok(log),
        Err(error @ LogError::Io(_)) => return Err(error),
        Ok((_, true)) | Err(_) => std::thread::sleep(PAUSE),
    }
    let (mut log, mut ahead) = load(home)?;
    for _ in 0..READS_WHILE_AHEAD {
        if !ahead {
            break;
        }
        std::thread::sleep(PAUSE);
        (log, ahead) = load(home)?;
    }
    match log.records.last() {
        Some(last) if ahead && last.seq == 1 => Err(LogError::Interrupted(
            "The log has decisions but no head.".to_owned(),
        )),
        Some(last) if ahead => Err(LogError::Interrupted(format!(
            "head records decision {}, but the log ends at {}.",
            last.seq - 1,
            last.seq
        ))),
        _ => Ok(log),
    }
}

/// The decision whose write did not finish, for a command that is about to append and has to show
/// it to the person first. `None` when the log is whole.
///
/// # Errors
///
/// A log that [`append`] would not extend.
pub(crate) fn unfinished(home: &GateHome) -> Result<Option<Record>, LogError> {
    match read(home) {
        Ok(_) => Ok(None),
        Err(LogError::Interrupted(_)) => {
            let (mut log, ahead) = load(home)?;
            Ok(log.records.pop().filter(|_| ahead))
        }
        Err(error) => Err(error),
    }
}

/// The verified log, and whether it is one line ahead of `head`. [`append`] calls this while it
/// holds the lock, so it must not take the lock.
fn load(home: &GateHome) -> Result<(Log, bool), LogError> {
    let Some(owner) = check_dir(home)? else {
        return Ok((Log::default(), false));
    };
    let head = read_head(home, owner)?;
    let path = home.log_path();
    if std::fs::symlink_metadata(&path).is_err() {
        return match head {
            None | Some((0, _)) => Ok((Log::default(), false)),
            Some((seq, _)) => Err(tampered(format!(
                "decisions.jsonl is gone, but head records {seq} decisions."
            ))),
        };
    }
    let meta = check_file(&path, owner)?;
    let mut bytes = Vec::new();
    open_checked(&path, &meta)?
        .read_to_end(&mut bytes)
        .map_err(|error| LogError::Io(error.to_string()))?;
    let text = String::from_utf8(bytes).map_err(|_| tampered("The log is not UTF-8."))?;
    if !text.is_empty() && !text.ends_with('\n') {
        return Err(tampered("The last line of the log is cut off."));
    }
    let mut log = Log::default();
    let mut prev = GENESIS.to_owned();
    let mut last_ms = i64::MIN;
    for (index, raw) in text.lines().enumerate() {
        let number = index as u64 + 1;
        let record = parse_line(raw, number, &prev)?;
        if record.at_ms < last_ms {
            return Err(tampered(format!(
                "Decision {number} is dated before decision {}.",
                number - 1
            )));
        }
        last_ms = record.at_ms;
        prev = record.sha256.clone();
        log.records.push(record);
    }
    let at = |back: usize| {
        let index = log.records.len().checked_sub(back)?;
        log.records
            .get(index)
            .map(|record| (record.seq, record.sha256.clone()))
    };
    let (last, before) = (at(1), at(2));
    let head = head.filter(|(seq, _)| *seq != 0);
    let ahead = match (&head, &last) {
        (head, last) if head == last => false,
        (head, Some(_)) if *head == before => true,
        (None, _) => return Err(tampered("The log has decisions but no head.")),
        (Some((seq, _)), _) => {
            return Err(tampered(format!(
                "head records decision {seq}, but the log ends at {}.",
                last.as_ref().map_or(0, |last| last.0)
            )));
        }
    };
    log.head = last;
    Ok((log, ahead))
}

fn parse_line(raw: &str, seq: u64, prev: &str) -> Result<Record, LogError> {
    let bad = |reason: &str| tampered(format!("Line {seq}: {reason}"));
    let value: Value = serde_json::from_str(raw).map_err(|_| bad("not valid JSON."))?;
    let field = |name: &str| value.get(name).cloned().unwrap_or(Value::Null);
    if field("schema_version") != json!(SCHEMA_VERSION) {
        return Err(bad("unknown schema_version."));
    }
    if field("seq").as_u64() != Some(seq) {
        return Err(bad("out of sequence (a line was removed, added or moved)."));
    }
    if field("prev").as_str() != Some(prev) {
        return Err(bad(
            "its prev hash does not match the line before it (a line before it changed).",
        ));
    }
    let kind = field("kind").as_str().unwrap_or_default().to_owned();
    if !KINDS.contains(&kind.as_str()) {
        return Err(bad("unknown kind."));
    }
    let at_ms = field("at_ms").as_i64().ok_or_else(|| bad("no at_ms."))?;
    let by = field("by");
    let body = field("body");
    if !by.is_object() || !body.is_object() {
        return Err(bad("by and body must be objects."));
    }
    // The line must be exactly what the gate writes for these values.
    if line(seq, prev, at_ms, &kind, &by, &body)? != raw {
        return Err(bad("it is not in the form Molly writes (edited by hand)."));
    }
    Ok(Record {
        seq,
        id: record_id(seq, &kind),
        at: rfc3339(at_ms),
        at_ms,
        kind,
        by,
        body,
        sha256: sha256_hex(raw.as_bytes()),
    })
}

/// Keep a work-tree snapshot before the approval that names it is appended. The file is
/// created `0600` in a `0700` folder and never overwritten; one that exists must hold the same
/// bytes.
pub(crate) fn keep_snapshot(home: &GateHome, sha256: &str, bytes: &[u8]) -> Result<(), LogError> {
    use std::io::Write;
    use std::os::unix::fs::DirBuilderExt;
    ensure_dir(home)?;
    let path = home.snapshot_path(sha256);
    let folder = path.parent().unwrap_or(home.dir());
    if std::fs::symlink_metadata(folder).is_err() {
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(folder)
            .map_err(|error| LogError::Io(error.to_string()))?;
    }
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(&path)
    {
        Ok(mut file) => file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| LogError::Io(error.to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            if read_snapshot(home, sha256).is_ok() {
                Ok(())
            } else {
                Err(tampered(format!(
                    "{} exists with other bytes.",
                    path.display()
                )))
            }
        }
        Err(error) => Err(LogError::Io(error.to_string())),
    }
}

/// Read an approval's snapshot side file, checked like the log, and refuse it unless its
/// sha256 is the one the approval recorded.
pub fn read_snapshot(home: &GateHome, sha256: &str) -> Result<Value, LogError> {
    let Some(owner) = check_dir(home)? else {
        return Err(tampered("The gate folder is missing."));
    };
    let path = home.snapshot_path(sha256);
    let meta = check_file(&path, owner)?;
    let mut bytes = Vec::new();
    open_checked(&path, &meta)?
        .read_to_end(&mut bytes)
        .map_err(|error| LogError::Io(error.to_string()))?;
    if crate::digest::sha256_hex(&bytes) != sha256 {
        return Err(tampered(format!(
            "{} does not hash to its name.",
            path.display()
        )));
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| tampered(format!("{} is not JSON ({error}).", path.display())))
}

/// Create the gate folder `0700`, refusing a symbolic link in its place.
fn ensure_dir(home: &GateHome) -> Result<(), LogError> {
    if check_dir(home)?.is_some() {
        return Ok(());
    }
    std::fs::create_dir_all(home.dir()).map_err(|error| LogError::Io(error.to_string()))?;
    std::fs::set_permissions(home.dir(), std::fs::Permissions::from_mode(0o700))
        .map_err(|error| LogError::Io(error.to_string()))?;
    check_dir(home)?;
    Ok(())
}

/// Why automatic locking cannot record this test. Only a person may replace a lock or accept
/// changed bootstrap files after the task's first lock.
pub(crate) fn auto_lock_refusal(log: &Log, body: &Value, check_bootstrap: bool) -> Option<String> {
    let task = &body["task_id"];
    let test = &body["test_path"];
    if let Some(existing) = log.latest("test_lock", |old| {
        old["task_id"] == *task && old["test_path"] == *test
    }) {
        return Some(format!(
            "{} is already locked for task {} ({}). Automatic locking cannot replace an existing lock. A person must run molly-gate lock-test without --auto to replace it.",
            test.as_str().unwrap_or_default(),
            task.as_str().unwrap_or_default(),
            existing.id
        ));
    }
    if check_bootstrap {
        for existing in log.records.iter().rev() {
            if existing.kind != "test_lock" || existing.body["task_id"] != *task {
                continue;
            }
            let latest = log.latest("test_lock", |old| {
                old["task_id"] == *task && old["test_path"] == existing.body["test_path"]
            });
            if latest.is_none_or(|latest| latest.seq != existing.seq) {
                continue;
            }
            let changed =
                crate::digest::bootstrap_changes(&existing.body["bootstrap"], &body["bootstrap"]);
            if !changed.is_empty() {
                return Some(format!(
                    "{} changed after task {} locked {} ({}). Automatic locking cannot accept changed bootstrap files. A person must run molly-gate lock-test without --auto.",
                    changed.join(", "),
                    task.as_str().unwrap_or_default(),
                    existing.body["test_path"].as_str().unwrap_or_default(),
                    existing.id
                ));
            }
        }
    }
    None
}

/// Append one decision. Only a [`Person`] can call this. The log is verified first, under an
/// exclusive lock, and a log that fails is never extended. When the last write did not finish,
/// `head` is completed first and standard error says so.
pub(crate) fn append(
    home: &GateHome,
    person: &Person,
    kind: &str,
    body: Value,
) -> Result<Record, LogError> {
    if !KINDS.contains(&kind) {
        return Err(LogError::Io(format!("unknown kind {kind}")));
    }
    ensure_dir(home)?;
    let lock = Lock::take(home)?;

    let (log, ahead) = load(home)?;
    if person.evidence()["confirmation"] == json!("auto_lock") {
        if kind != "test_lock" {
            return Err(LogError::Refused(
                "Automatic approval can only lock a test.".to_owned(),
            ));
        }
        if let Some(reason) = auto_lock_refusal(&log, &body, true) {
            return Err(LogError::Refused(reason));
        }
    }
    if let (true, Some(last)) = (ahead, log.records.last()) {
        write_head(home, last.seq, &last.sha256)?;
        eprintln!(
            "Completed the unfinished write of decision {}. The system log may have no entry for it.",
            last.id
        );
    }
    let (seq, prev) = log
        .head
        .as_ref()
        .map_or((1, GENESIS.to_owned()), |(seq, sha)| (seq + 1, sha.clone()));
    let at_ms = now_ms().max(log.records.last().map_or(i64::MIN, |last| last.at_ms));
    let by = person.evidence();
    let text = line(seq, &prev, at_ms, kind, &by, &body)?;
    let sha256 = sha256_hex(text.as_bytes());

    let path = home.log_path();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(&path)
        .map_err(|error| LogError::Io(format!("decisions.jsonl: {error}")))?;
    file.write_all(format!("{text}\n").as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|error| LogError::Io(format!("decisions.jsonl: {error}")))?;
    write_head(home, seq, &sha256)?;
    drop(lock);

    Ok(Record {
        seq,
        id: record_id(seq, kind),
        at: rfc3339(at_ms),
        at_ms,
        kind: kind.to_owned(),
        by,
        body,
        sha256,
    })
}

/// An exclusive lock on the log: `decisions.lock`, created with `O_EXCL` and removed when
/// dropped. `File::lock` is newer than the workspace's minimum Rust version.
struct Lock(PathBuf);

impl Lock {
    fn take(home: &GateHome) -> Result<Lock, LogError> {
        let path = home.lock_path();
        let started = std::time::Instant::now();
        loop {
            match OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(mut file) => {
                    let _ = write!(file, "{}", std::process::id());
                    return Ok(Lock(path));
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    if started.elapsed() > std::time::Duration::from_secs(10) {
                        return Err(LogError::Io(format!(
                            "{} is held by another molly-gate. If none is running, remove that file.",
                            path.display()
                        )));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(error) => {
                    return Err(LogError::Io(format!("decisions.lock: {error}")));
                }
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn write_head(home: &GateHome, seq: u64, sha256: &str) -> Result<(), LogError> {
    let temporary = home.dir().join(format!("head.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)
        .map_err(|error| LogError::Io(format!("head: {error}")))?;
    file.write_all(json!({"seq": seq, "sha256": sha256}).to_string().as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|error| LogError::Io(format!("head: {error}")))?;
    std::fs::rename(&temporary, home.head_path())
        .map_err(|error| LogError::Io(format!("head: {error}")))?;
    Ok(())
}

/// Send the record's hash to the system log, best effort. The system stamps the entry with
/// its own clock, and an agent running as the user can add entries there but not remove or
/// predate them, so a record whose witness is missing or later than its `at` was written by
/// something other than this command (see `molly-gate audit`).
pub(crate) fn witness(record: &Record) {
    let _ = std::process::Command::new("/usr/bin/logger")
        .args([
            "-t",
            "molly-gate",
            &format!(
                "decision {} seq={} kind={} at={} sha256={}",
                record.id, record.seq, record.kind, record.at, record.sha256
            ),
        ])
        .status();
}
