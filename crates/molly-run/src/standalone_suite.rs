//! The standalone coverage suite (MME-9517): two clean, independent runs of each versioned fixture
//! in `fixtures/standalone`, one record per run, and a comparison of the runs.
//!
//! Each fixture is a self-contained Rust repository with no crate dependencies, a `task.json`
//! with an approved test contract, a `workflow.yaml` with a `verification.red` stage, the
//! reference reply that a scripted model gives, and a `fixture.json` that says what a run must
//! show. A run goes through [`crate::run`] like any other: intake, context, RED, test lock, model
//! request, apply, the independent GREEN verdict of `molly-core verify`, and the receipt, under one
//! run id.
//!
//! A record keeps the exact verification command, the source revision, the digest of the input,
//! the expected and the actual outputs, the exit codes, the model and the timing of each request,
//! and where the redacted evidence is. [`compare`] separates what has to be the same in both runs
//! (the verdict, the failing and confirmed tests, the protected digests, the input and, for a
//! scripted model, the diff) from what may differ (the base commit, tokens, times, a live model's
//! reply). [`count`] counts a success once per input: a retry, the same input over another
//! transport, and a negative control never add one.
//!
//! The scripted model is any HTTP server on a loopback address that answers `/api/generate`; the
//! tests start one. A live Ollama is used only when [`LIVE_URL`] and [`LIVE_MODEL`] are set, and
//! the report says that it was skipped otherwise.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use molly_redaction::Redactor;
use molly_verify::{Outcome, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Options, RunError, check_local_model_url, io, journal, run, runid};

/// The loopback URL of a live Ollama for the suite.
pub const LIVE_URL: &str = "MOLLY_LIVE_OLLAMA_URL";
/// The local model that the live runs use instead of the one the fixture's workflow names.
pub const LIVE_MODEL: &str = "MOLLY_LIVE_MODEL";
/// How many clean runs of each fixture the suite makes and compares.
pub const CLEAN_RUNS: usize = 2;

/// What `fixture.json` says about a fixture.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub summary: String,
    pub task: String,
    pub workflow: String,
    /// The file with the reference contents of the authorized file. The scripted model sends
    /// the exact edit that makes them ([`Fixture::reply`]).
    pub reply: String,
    pub expected: Expected,
}

/// What every clean run of a fixture has to show.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    pub verdict: String,
    pub red_failing_tests: Vec<String>,
    pub green_confirmed_tests: Vec<String>,
}

/// One versioned fixture and the directory it is in.
#[derive(Debug, Clone)]
pub struct Fixture {
    pub manifest: Manifest,
    pub dir: PathBuf,
}

impl Fixture {
    #[must_use]
    pub fn task(&self) -> PathBuf {
        self.dir.join(&self.manifest.task)
    }

    #[must_use]
    pub fn workflow(&self) -> PathBuf {
        self.dir.join(&self.manifest.workflow)
    }

    /// The reply of the scripted model: the exact edit that turns the authorized file of the
    /// base into the reference file ([`exact_edit_reply`]), which is the reply a task asks for
    /// by default.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Io`] when the task, the authorized file or the reference file cannot
    /// be read, and [`RunError::Task`] when the task file is not JSON.
    pub fn reply(&self) -> Result<String, RunError> {
        let reference = std::fs::read_to_string(self.dir.join(&self.manifest.reply))
            .map_err(io("read the reply"))?;
        let bytes = std::fs::read(self.task()).map_err(io("read the task"))?;
        let task: Value = serde_json::from_slice(&bytes)
            .map_err(|error| RunError::Task(format!("{}: {error}", self.task().display())))?;
        let path = task["authorized_files"][0].as_str().unwrap_or_default();
        let repo = self.dir.join(task["repo"].as_str().unwrap_or_default());
        let base =
            std::fs::read_to_string(repo.join(path)).map_err(io("read the authorized file"))?;
        Ok(exact_edit_reply(path, &base, &reference))
    }

    /// The digest of what a run starts from: the task file and every file of the repository by
    /// its path. The workflow is not part of it, so two transports of one task share it.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Io`] when a file cannot be read.
    pub fn input_sha256(&self) -> Result<String, RunError> {
        let task = std::fs::read(self.task()).map_err(io("read the task"))?;
        let mut text = format!("task.json {}\n", sha256_hex(&task));
        for (path, digest) in tree(&self.dir.join("repo"), Path::new(""))? {
            text.push_str(&format!("{path} {digest}\n"));
        }
        Ok(sha256_hex(text.as_bytes()))
    }
}

/// A reply of exact edits (`molly.edits.v1`) with one edit that turns `base`, the text of `path`
/// at the base of a run, into `new`. `find` holds the lines from the first one that differs
/// through the last, and as many lines around them as it takes to occur exactly once in `base`.
/// A scripted model sends this, so the same texts always give the same reply.
///
/// When `base` and `new` are the same text, `find` equals `replace`, and a run refuses the
/// reply with `edit_no_change`.
#[must_use]
pub fn exact_edit_reply(path: &str, base: &str, new: &str) -> String {
    let old: Vec<&str> = base.split_inclusive('\n').collect();
    let now: Vec<&str> = new.split_inclusive('\n').collect();
    let shorter = old.len().min(now.len());
    let mut head = old.iter().zip(&now).take_while(|(a, b)| a == b).count();
    let mut tail = old
        .iter()
        .rev()
        .zip(now.iter().rev())
        .take(shorter - head)
        .take_while(|(a, b)| a == b)
        .count();
    loop {
        let find = old[head..old.len() - tail].concat();
        if crate::pack::tier_zero::occurrences(base, &find) == 1 || head + tail == 0 {
            let replace = now[head..now.len() - tail].concat();
            let edits = json!({"edits": [{"path": path, "find": find, "replace": replace}]});
            return format!("```json\n{edits}\n```\n");
        }
        if head > 0 {
            head -= 1;
        } else {
            tail -= 1;
        }
    }
}

/// The files below `dir`, by their path, with their SHA-256, sorted. Build output is left out.
fn tree(dir: &Path, inside: &Path) -> Result<BTreeMap<String, String>, RunError> {
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(dir).map_err(io("read the fixture"))? {
        let entry = entry.map_err(io("read the fixture"))?;
        let name = entry.file_name();
        let path = inside.join(&name);
        let kind = entry.file_type().map_err(io("read the fixture"))?;
        if kind.is_dir() {
            if name != "target" {
                files.extend(tree(&entry.path(), &path)?);
            }
        } else {
            let bytes = std::fs::read(entry.path()).map_err(io("read the fixture"))?;
            files.insert(path.to_string_lossy().into_owned(), sha256_hex(&bytes));
        }
    }
    Ok(files)
}

/// Every fixture below `root`, one directory each with a `fixture.json`, sorted by name.
///
/// # Errors
///
/// Returns [`RunError::Io`] when a directory or a manifest cannot be read.
pub fn fixtures(root: &Path) -> Result<Vec<Fixture>, RunError> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root).map_err(io("read the fixtures"))? {
        let dir = entry.map_err(io("read the fixtures"))?.path();
        let path = dir.join("fixture.json");
        if !path.is_file() {
            continue;
        }
        let bytes = std::fs::read(&path).map_err(io("read fixture.json"))?;
        let manifest: Manifest = serde_json::from_slice(&bytes)
            .map_err(|error| RunError::Task(format!("{}: {error}", path.display())))?;
        found.push(Fixture { manifest, dir });
    }
    found.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    Ok(found)
}

/// Where the model of a run is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    /// A scripted model on a loopback address that sends the fixture's reference reply.
    Mock { url: String },
    /// A real local Ollama with this model.
    Live { url: String, model: String },
}

impl Transport {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Transport::Mock { .. } => "mock",
            Transport::Live { .. } => "live",
        }
    }

    #[must_use]
    pub fn url(&self) -> &str {
        match self {
            Transport::Mock { url } | Transport::Live { url, .. } => url,
        }
    }

    /// Whether the same input always gets the same reply.
    #[must_use]
    pub fn deterministic(&self) -> bool {
        matches!(self, Transport::Mock { .. })
    }

    /// The live Ollama that [`LIVE_URL`] and [`LIVE_MODEL`] name.
    ///
    /// # Errors
    ///
    /// Returns why the live runs are skipped: a variable is not set, or the URL is not plain HTTP
    /// on a loopback address.
    pub fn live() -> Result<Transport, String> {
        Transport::live_from(std::env::var(LIVE_URL).ok(), std::env::var(LIVE_MODEL).ok())
    }

    /// The live Ollama at `url` with `model`, as [`Transport::live`] reads them.
    ///
    /// # Errors
    ///
    /// Returns why the live runs are skipped, as [`Transport::live`] does.
    pub fn live_from(url: Option<String>, model: Option<String>) -> Result<Transport, String> {
        let url = url.filter(|url| !url.is_empty());
        let model = model.filter(|model| !model.is_empty());
        let (Some(url), Some(model)) = (url, model) else {
            return Err(format!(
                "live Ollama skipped: set {LIVE_URL} and {LIVE_MODEL} to run the fixtures against a real local model"
            ));
        };
        check_local_model_url(&url).map_err(|error| format!("live Ollama skipped: {error}"))?;
        Ok(Transport::Live { url, model })
    }
}

/// Why a run is in the suite. Only a clean run can be a success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A new run id with its own state and evidence.
    Clean,
    /// The same run id again: the run is replayed or resumed, not repeated.
    Retry,
    /// A run that is meant to be refused.
    NegativeControl,
}

impl Kind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Clean => "clean",
            Kind::Retry => "retry",
            Kind::NegativeControl => "negative_control",
        }
    }
}

/// Where the suite keeps its runs, and the verifier that it hands them to.
#[derive(Debug, Clone)]
pub struct Suite {
    /// The `molly-core` binary, run as `molly-core verify` in its own process.
    pub verifier: PathBuf,
    /// A directory for the state, the evidence and the rewritten workflows of every run.
    pub root: PathBuf,
    pub lease_ttl_ms: u64,
}

impl Suite {
    /// One run of `fixture` over `transport`, as a record. `index` tells the runs of one fixture
    /// apart; the run id is new each time.
    ///
    /// # Errors
    ///
    /// Returns [`RunError`] when the run cannot start or its evidence cannot be read. A verdict
    /// other than `PASS` is no error; the record says it.
    pub fn run(
        &self,
        fixture: &Fixture,
        transport: &Transport,
        index: usize,
    ) -> Result<Value, RunError> {
        let run_id = new_run_id(&fixture.manifest.name, transport.name(), index)?;
        self.run_as(fixture, transport, &run_id, Kind::Clean)
    }

    /// The run `run_id` of `fixture` again, as the record of a retry.
    ///
    /// # Errors
    ///
    /// Returns [`RunError`] as [`Suite::run`] does.
    pub fn retry(
        &self,
        fixture: &Fixture,
        transport: &Transport,
        run_id: &str,
    ) -> Result<Value, RunError> {
        self.run_as(fixture, transport, run_id, Kind::Retry)
    }

    /// A run of `fixture` that is meant to be refused, with the task and workflow given.
    ///
    /// # Errors
    ///
    /// Returns [`RunError`] as [`Suite::run`] does.
    pub fn negative_control(
        &self,
        fixture: &Fixture,
        transport: &Transport,
        label: &str,
    ) -> Result<Value, RunError> {
        let run_id = new_run_id(&fixture.manifest.name, label, 0)?;
        self.run_as(fixture, transport, &run_id, Kind::NegativeControl)
    }

    fn run_as(
        &self,
        fixture: &Fixture,
        transport: &Transport,
        run_id: &str,
        kind: Kind,
    ) -> Result<Value, RunError> {
        let workflow = self.workflow(fixture, transport)?;
        let options = Options {
            task: fixture.task(),
            workflow,
            evidence_root: self.root.join("evidence"),
            verifier: self.verifier.clone(),
            ollama_url: transport.url().to_owned(),
            // A state root holds one live run of a task, and its ledger counts the attempts of the
            // others. Independent runs need a root of their own.
            state_root: self.root.join("state").join(run_id),
            run_id: Some(run_id.to_owned()),
            lease_ttl_ms: self.lease_ttl_ms,
            tracker: None,
            consent: None,
        };
        let summary = run(&options)?;
        let entries = journal::read(&summary.state, run_id).map_err(io("read the journal"))?;
        let evidence = read_bundle(&summary.evidence);
        let facts = Facts {
            fixture,
            transport,
            kind,
            options: &options,
            entries: &entries,
            evidence: &evidence,
        };
        let record = facts.record(&summary)?;
        let fixtures = fixture.dir.parent().unwrap_or(&fixture.dir);
        Ok(sanitized(
            &record,
            &[(&self.root, "<suite>"), (fixtures, "<fixtures>")],
        ))
    }

    /// The workflow of the fixture, with the live model in place of the one it names.
    fn workflow(&self, fixture: &Fixture, transport: &Transport) -> Result<PathBuf, RunError> {
        let Transport::Live { model, .. } = transport else {
            return Ok(fixture.workflow());
        };
        let text = std::fs::read_to_string(fixture.workflow()).map_err(io("read workflow"))?;
        let loaded = crate::load_workflow(text.as_bytes()).map_err(RunError::Workflow)?;
        let named = format!("model: \"{}\"", loaded.model());
        if !text.contains(&named) {
            return Err(RunError::Task(format!(
                "{} names its model in another way than {named}, so the live model cannot replace it",
                fixture.workflow().display()
            )));
        }
        let dir = self.root.join("workflows");
        std::fs::create_dir_all(&dir).map_err(io("mkdir"))?;
        let path = dir.join(format!("{}-live.yaml", fixture.manifest.name));
        let rewritten = text.replacen(&named, &format!("model: \"{model}\""), 1);
        std::fs::write(&path, rewritten).map_err(io("write workflow"))?;
        Ok(path)
    }
}

/// A run id for one run of the suite: the fixture, the transport, the index and a nonce.
fn new_run_id(name: &str, label: &str, index: usize) -> Result<String, RunError> {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let nonce = format!(
        "{}-{}-{}",
        std::process::id(),
        crate::durable::now_ms(),
        MADE.fetch_add(1, Ordering::Relaxed)
    );
    let digest = sha256_hex(nonce.as_bytes());
    let short = digest.get(..10).unwrap_or("0");
    runid::valid(&format!("{name}-{label}-r{index}-{short}"))
}

/// The files of an evidence bundle by their path inside it. Empty when there is none.
fn read_bundle(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn collect(dir: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let path = entry.path();
            if path.is_dir() {
                collect(&path, &format!("{name}/"), files);
            } else if let Ok(bytes) = std::fs::read(&path) {
                files.insert(name, bytes);
            }
        }
    }
    let mut files = BTreeMap::new();
    if !dir.as_os_str().is_empty() {
        collect(dir, "", &mut files);
    }
    files
}

/// What one finished run is made of, for its record.
struct Facts<'a> {
    fixture: &'a Fixture,
    transport: &'a Transport,
    kind: Kind,
    options: &'a Options,
    entries: &'a [Value],
    evidence: &'a BTreeMap<String, Vec<u8>>,
}

impl Facts<'_> {
    fn document(&self, path: &str) -> Value {
        self.evidence
            .get(path)
            .and_then(|bytes| serde_json::from_slice(bytes).ok())
            .unwrap_or(Value::Null)
    }

    fn record(&self, summary: &crate::Summary) -> Result<Value, RunError> {
        let verdict = self.document("verdict.json");
        let red = self.document("red/verdict.json");
        let receipt = self.document("receipt.json");
        let lock = self.document("test-lock.json");
        let accounting = self.document("accounting.json");
        let task: Value = std::fs::read(self.fixture.task())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        let actual = json!({
            "verdict": summary.verdict,
            "blockers": verdict["blockers"],
            "red_failing_tests": sorted(&red["red"]["failing_tests"]),
            "green_confirmed_tests": sorted(&confirmed(&verdict)),
            "diff_sha256": stage(&receipt, "receipt")["diff_sha256"],
            "lock_sha256": lock["lock_sha256"],
            "protected_sha256": lock["protected_sha256"],
        });
        let expected = serde_json::to_value(&self.fixture.manifest.expected).unwrap_or_default();
        let matches_expected = actual["verdict"] == expected["verdict"]
            && actual["red_failing_tests"] == expected["red_failing_tests"]
            && actual["green_confirmed_tests"] == expected["green_confirmed_tests"];
        let interrupted = self
            .entries
            .iter()
            .filter(|entry| matches!(entry["phase"].as_str(), Some("interrupted" | "reconciled")))
            .count();
        let clean = self.kind == Kind::Clean
            && summary.epoch == 1
            && !summary.resumed
            && !summary.replayed
            && interrupted == 0;
        Ok(json!({
            "fixture": self.fixture.manifest.name,
            "fixture_version": self.fixture.manifest.version,
            "kind": self.kind.as_str(),
            "transport": self.transport.name(),
            "deterministic": self.transport.deterministic(),
            "run_id": summary.run_id,
            "command": task["verification"],
            "invocation": self.invocation(&summary.run_id),
            "source_revision": {
                "fixture_version": self.fixture.manifest.version,
                "base": stage(&receipt, "context")["base"],
            },
            "input_sha256": self.fixture.input_sha256()?,
            "workflow_sha256": stage(&receipt, "intake")["workflow_sha256"],
            "expected": expected,
            "actual": actual,
            "matches_expected": matches_expected,
            "exit_status": {
                "run": Outcome::parse(&summary.verdict).exit_code(),
                "red_commands": exit_codes(&red),
                "green_commands": exit_codes(&verdict),
            },
            "variance": {
                "model": self.model(),
                "model_requests": summary.model_requests,
                "attempts": summary.attempts,
                "prompt_tokens": summary.prompt_tokens,
                "completion_tokens": summary.completion_tokens,
                "request_ms": requests(&accounting, "request_ms"),
                "red_command_ms": durations(&red),
                "green_command_ms": durations(&verdict),
                "response_sha256": requests(&accounting, "response_sha256"),
                "wall_ms": summary.wall_ms,
            },
            "identity": identity(&receipt, &summary.run_id),
            "clean": clean,
            "replayed": summary.replayed,
            "epoch": summary.epoch,
            "evidence": {
                "bundle": summary.evidence,
                "files": self.evidence.len(),
                "bundle_sha256": self
                    .evidence
                    .get("bundle.sha256")
                    .map(|bytes| sha256_hex(bytes)),
            },
        }))
    }

    /// The command line that does the same run with the `molly-core` binary.
    fn invocation(&self, run_id: &str) -> Vec<String> {
        let path = |path: &Path| path.to_string_lossy().into_owned();
        vec![
            "molly-core".to_owned(),
            "run".to_owned(),
            "--task".to_owned(),
            path(&self.options.task),
            "--workflow".to_owned(),
            path(&self.options.workflow),
            "--evidence".to_owned(),
            path(&self.options.evidence_root),
            "--state".to_owned(),
            path(&self.options.state_root),
            "--run-id".to_owned(),
            run_id.to_owned(),
            "--ollama".to_owned(),
            self.options.ollama_url.clone(),
        ]
    }

    fn model(&self) -> String {
        match self.transport {
            Transport::Live { model, .. } => model.clone(),
            Transport::Mock { .. } => std::fs::read(self.fixture.workflow())
                .ok()
                .and_then(|bytes| crate::load_workflow(&bytes).ok())
                .map(|workflow| workflow.model().to_owned())
                .unwrap_or_default(),
        }
    }
}

/// The stage of a receipt by its name, or null.
fn stage<'a>(receipt: &'a Value, name: &str) -> &'a Value {
    receipt["stages"]
        .as_array()
        .and_then(|stages| stages.iter().find(|stage| stage["stage"] == name))
        .unwrap_or(&Value::Null)
}

/// Whether one run id carries every stage, in the order of the lifecycle.
fn identity(receipt: &Value, run_id: &str) -> Value {
    let names = ["intake", "context", "red", "test_lock", "green"];
    let seqs = names.map(|name| stage(receipt, name)["seq"].as_u64());
    let applies = stage(receipt, "implement")["applies"]
        .as_array()
        .map(|applies| {
            applies
                .iter()
                .filter_map(|apply| apply["seq"].as_u64())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let [_, _, _, locked, green] = seqs;
    let in_order = seqs.iter().all(Option::is_some)
        && seqs
            .windows(2)
            .all(|pair| matches!(pair, [before, after] if before < after))
        && applies
            .iter()
            .all(|seq| Some(*seq) > locked && Some(*seq) < green);
    json!({
        "run_id": receipt["run_id"],
        "one_run_id": receipt["run_id"].as_str() == Some(run_id),
        "stage_seqs": names.iter().zip(&seqs).map(|(name, seq)| json!({"stage": name, "seq": seq})).collect::<Vec<_>>(),
        "apply_seqs": applies,
        "lifecycle_in_order": in_order && !applies.is_empty(),
    })
}

/// The tests that a `PASS` confirmed.
fn confirmed(verdict: &Value) -> Value {
    verdict["checks"]
        .as_array()
        .and_then(|checks| checks.iter().find(|check| check["check"] == "commands"))
        .map(|check| check["detail"]["protected_tests_confirmed"].clone())
        .unwrap_or_else(|| json!([]))
}

fn sorted(list: &Value) -> Value {
    let names: BTreeSet<&str> = list
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    json!(names)
}

fn exit_codes(verdict: &Value) -> Value {
    verdict["commands"]
        .as_array()
        .map(|commands| {
            commands
                .iter()
                .map(|command| json!({"cmd": command["cmd"], "exit_code": command["exit_code"]}))
                .collect()
        })
        .unwrap_or_else(|| json!([]))
}

fn durations(verdict: &Value) -> Value {
    verdict["commands"]
        .as_array()
        .map(|commands| {
            commands
                .iter()
                .map(|command| command["duration_ms"].clone())
                .collect()
        })
        .unwrap_or_else(|| json!([]))
}

fn requests(accounting: &Value, field: &str) -> Value {
    accounting["attempts"]
        .as_array()
        .map(|attempts| {
            attempts
                .iter()
                .map(|attempt| attempt[field].clone())
                .collect()
        })
        .unwrap_or_else(|| json!([]))
}

/// The record with no secret of this process, and each of `places` by its label instead of its
/// path on this machine. A place is replaced as given and as the system resolves it, the
/// longer form first, so `/private/tmp/x` on macOS does not keep its `/private`.
fn sanitized(record: &Value, places: &[(&Path, &str)]) -> Value {
    let redacted = Redactor::of_process().value(record);
    let mut forms: Vec<(String, &str)> = Vec::new();
    for (path, label) in places {
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        for form in [resolved.as_path(), path] {
            let form = form.to_string_lossy().into_owned();
            if form.len() > 1 {
                forms.push((form, label));
            }
        }
    }
    forms.sort_by_key(|(form, _)| std::cmp::Reverse(form.len()));
    let mut text = redacted.to_string();
    for (form, label) in forms {
        text = text.replace(&form, label);
    }
    serde_json::from_str(&text).unwrap_or(redacted)
}

/// The fields that two runs of one fixture over one transport must share.
fn stable(record: &Value) -> Value {
    let mut stable = json!({
        "fixture_version": record["fixture_version"],
        "input_sha256": record["input_sha256"],
        "workflow_sha256": record["workflow_sha256"],
        "verdict": record["actual"]["verdict"],
        "red_failing_tests": record["actual"]["red_failing_tests"],
        "green_confirmed_tests": record["actual"]["green_confirmed_tests"],
        "lock_sha256": record["actual"]["lock_sha256"],
        "protected_sha256": record["actual"]["protected_sha256"],
        "exit_status": record["exit_status"]["run"],
        "lifecycle_in_order": record["identity"]["lifecycle_in_order"],
    });
    if record["deterministic"] == true {
        stable["diff_sha256"] = record["actual"]["diff_sha256"].clone();
    }
    stable
}

/// The fields that may differ between two runs of one fixture, shown and never compared.
fn variance(record: &Value) -> Value {
    // A record from elsewhere may have no object here, and only an object takes new fields.
    let mut variance = match &record["variance"] {
        Value::Object(fields) => Value::Object(fields.clone()),
        _ => json!({}),
    };
    variance["run_id"] = record["run_id"].clone();
    variance["base"] = record["source_revision"]["base"].clone();
    if record["deterministic"] != true {
        variance["diff_sha256"] = record["actual"]["diff_sha256"].clone();
    }
    variance
}

/// The clean runs of each fixture and transport, side by side: whether their stable fields are
/// the same, which differ, and what varied.
#[must_use]
pub fn compare(records: &[Value]) -> Vec<Value> {
    let mut groups: BTreeMap<(String, String), Vec<&Value>> = BTreeMap::new();
    for record in records.iter().filter(|record| record["kind"] == "clean") {
        let key = (
            record["fixture"].as_str().unwrap_or_default().to_owned(),
            record["transport"].as_str().unwrap_or_default().to_owned(),
        );
        groups.entry(key).or_default().push(record);
    }
    groups
        .into_iter()
        .map(|((fixture, transport), runs)| {
            let stables: Vec<Value> = runs.iter().map(|run| stable(run)).collect();
            let first = stables.first().cloned().unwrap_or(Value::Null);
            let differences: BTreeSet<String> = stables
                .iter()
                .skip(1)
                .flat_map(|other| fields_that_differ(&first, other))
                .collect();
            json!({
                "fixture": fixture,
                "transport": transport,
                "deterministic": runs.iter().all(|run| run["deterministic"] == true),
                "runs": runs.len(),
                "run_ids": runs.iter().map(|run| run["run_id"].clone()).collect::<Vec<_>>(),
                "stable": runs.len() >= CLEAN_RUNS && differences.is_empty(),
                "all_match_expected": runs.iter().all(|run| run["matches_expected"] == true),
                "differences": differences,
                "stable_fields": first,
                "variance": runs.iter().map(|run| variance(run)).collect::<Vec<_>>(),
            })
        })
        .collect()
}

fn fields_that_differ(left: &Value, right: &Value) -> Vec<String> {
    let Some(fields) = left.as_object() else {
        return Vec::new();
    };
    fields
        .iter()
        .filter(|(name, value)| &right[name.as_str()] != *value)
        .map(|(name, _)| name.clone())
        .collect()
}

/// The successes of the suite: one per input whose clean runs over one transport all passed,
/// matched what the fixture expects and agree. When an input succeeds over several transports,
/// the scripted one counts, because its runs can be repeated exactly. Every other record is
/// listed with the reason it does not count.
#[must_use]
pub fn count(records: &[Value]) -> Value {
    let mut compared = compare(records);
    compared.sort_by_key(|group| group["deterministic"] != true);
    let mut succeeded: BTreeSet<String> = BTreeSet::new();
    // The input, and the run and the transport that count for it.
    let mut counted: BTreeMap<String, (String, String)> = BTreeMap::new();
    for group in &compared {
        if group["stable"] != true || group["all_match_expected"] != true {
            continue;
        }
        if group["stable_fields"]["verdict"] != "PASS" {
            continue;
        }
        let input = group["stable_fields"]["input_sha256"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if succeeded.insert(input.clone()) {
            if let Some(first) = group["run_ids"].as_array().and_then(|ids| ids.first()) {
                let first = first.as_str().unwrap_or_default().to_owned();
                let transport = group["transport"].as_str().unwrap_or_default().to_owned();
                counted.insert(input, (first, transport));
            }
        }
    }
    let mut not_counted = Vec::new();
    for record in records {
        let run_id = record["run_id"].as_str().unwrap_or_default();
        let input = record["input_sha256"].as_str().unwrap_or_default();
        let transport = record["transport"].as_str().unwrap_or_default();
        let why = match (record["kind"].as_str(), counted.get(input)) {
            (Some("retry"), _) => Some("a retry of a run that already has a record"),
            (Some("negative_control"), _) => Some("a negative control is meant to be refused"),
            (_, Some((first, by))) if first != run_id && by == transport => Some(
                "another clean run of an input that already counts: it confirms that run and adds no success",
            ),
            (_, Some((first, _))) if first != run_id => {
                Some("the same input over another transport: an input counts once")
            }
            _ if !succeeded.contains(input) => {
                Some("its runs did not all pass, match the fixture and agree")
            }
            _ => None,
        };
        if let Some(why) = why {
            not_counted.push(json!({"run_id": run_id, "kind": record["kind"], "transport": record["transport"], "why": why}));
        }
    }
    json!({
        "clean_runs": records.iter().filter(|record| record["clean"] == true).count(),
        "distinct_inputs": records
            .iter()
            .filter_map(|record| record["input_sha256"].as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        "successes": succeeded.len(),
        "counted_runs": counted.values().map(|(run_id, _)| run_id).collect::<Vec<_>>(),
        "not_counted": not_counted,
    })
}

/// The report of the suite: the fixtures, each transport and whether it ran, the comparison of
/// the clean runs, the count of successes, and what the suite does not show.
#[must_use]
pub fn report(fixtures: &[Fixture], records: &[Value], transports: &[Value]) -> Value {
    json!({
        "suite": "standalone-coverage",
        "fixtures": fixtures
            .iter()
            .map(|fixture| json!({
                "name": fixture.manifest.name,
                "version": fixture.manifest.version,
                "summary": fixture.manifest.summary,
                "input_sha256": fixture.input_sha256().ok(),
            }))
            .collect::<Vec<_>>(),
        "transports": transports,
        "comparison": compare(records),
        "counting": count(records),
        "records": records,
        "limitations": [
            "A scripted model sends the fixture's reference reply, so a mock run proves the pipeline and not the quality of a model.",
            "Base commits, tokens, times and a live model's replies are shown as variance and never compared.",
            "Each fixture has one authorized file; a task that needs several files is not covered here.",
        ],
    })
}

/// The entry of a transport in the report: it ran this many runs, or it was skipped and why.
#[must_use]
pub fn transport_status(name: &str, outcome: Result<usize, String>) -> Value {
    match outcome {
        Ok(runs) => json!({"transport": name, "status": "ran", "runs": runs}),
        Err(reason) => json!({"transport": name, "status": "skipped", "reason": reason}),
    }
}
