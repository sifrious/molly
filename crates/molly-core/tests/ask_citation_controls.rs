//! MME-9974: negative controls for the MME-9856 compiler changes (Molly #239), checked
//! through Ask's public boundaries rather than the compiler API.
//!
//! Each case builds private knowledge stores from the checked-in inputs in
//! `tests/fixtures/ask_citation_controls/`, then asks twice: once through the real
//! `molly-core ask` binary and once through the read-only engineering MCP server's JSON-RPC
//! handler (`molly_mcp::stdio::handle_message`, which the `molly-mcp` binary calls for every
//! stdin line). `crates/molly-knowledge/tests/compiler.rs` covers the compiler on its own;
//! these tests check what a caller of Ask receives.
//!
//! - Control: exact-version docs that map `Illuminate\Support\Str`, and nested mandatory
//!   spans at the 4,096-token default. An answer that cites every record passes.
//! - Case 1: the same docs indexed by topic slug only report
//!   `exact_version_no_matching_doc_span`. Application text that names the symbol never
//!   becomes framework evidence.
//! - Case 2: the adjacent Laravel release and a sibling repository carry identical text.
//!   Citations taken from either are rejected.
//! - Case 3: nested spans compact without losing their revision-bound citation records,
//!   citations recorded at an earlier revision are rejected, and disjoint mandatory overflow
//!   refuses with `MANDATORY_OVER_BUDGET` before any model is contacted.
//!
//! Set `MOLLY_ASK_CONTROLS_EVIDENCE_DIR` to write one sanitized evidence record per case.
//! `docs/rust/ask-citation-controls.md` describes the records.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use molly_knowledge::app_index::{AppSourceFile, index_application};
use molly_knowledge::compiler::{
    DEFAULT_MAX_CONTEXT_TOKENS, DEFAULT_RESERVED_OVERHEAD_TOKENS, ESTIMATOR_VERSION,
    estimate_item_tokens, render_evidence_pack_for_prompt,
};
use molly_knowledge::composer_lock::summarize_detailed;
use molly_knowledge::evidence::{EvidenceItem, EvidencePack};
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::store::KnowledgeStore;
use molly_mcp::engineering::{ServerConfig, TOOL_CHECK, TOOLS};
use molly_mcp::stdio::handle_message;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const FIXTURES: &str = "tests/fixtures/ask_citation_controls";
const FIXTURES_FROM_ROOT: &str = "crates/molly-core/tests/fixtures/ask_citation_controls";
const EVIDENCE_ENV: &str = "MOLLY_ASK_CONTROLS_EVIDENCE_DIR";
const TEST_COMMAND: &str = "cargo test --offline -p molly-core --test ask_citation_controls";

const COMMIT_WS: &str = "ws-commit-app";
const COMMIT_ACCOUNT: &str = "acct-commit-app";
const SIBLING_WS: &str = "ws-sibling-app";
const SIBLING_ACCOUNT: &str = "acct-sibling-app";
const LEDGER_WS: &str = "ws-ledger-app";
const LEDGER_ACCOUNT: &str = "acct-ledger-app";

const HELPERS_13_31: &str = "framework:laravel/framework@13.31.0:helpers";
const HELPERS_13_30: &str = "framework:laravel/framework@13.30.0:helpers";
const STR_SYMBOL: &str = "Illuminate\\Support\\Str";

static COUNTER: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURES)
}

fn fixture_text(rel: &str) -> String {
    std::fs::read_to_string(fixture_root().join(rel))
        .unwrap_or_else(|error| panic!("fixture {rel}: {error}"))
}

fn fixture_json(rel: &str) -> Value {
    serde_json::from_str(&fixture_text(rel))
        .unwrap_or_else(|error| panic!("fixture {rel} is not JSON: {error}"))
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("{key} is not a string in {value}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Every fixture file except the digest list, keyed by path relative to the fixture root.
fn fixture_files() -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .expect("read fixture dir")
            .map(|entry| entry.expect("fixture entry").path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(base, &path, out);
                continue;
            }
            let rel = path
                .strip_prefix(base)
                .expect("relative fixture path")
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            // Finder metadata is not a fixture.
            if rel != "digests.sha256" && !rel.ends_with(".DS_Store") {
                out.insert(rel, std::fs::read(&path).expect("read fixture"));
            }
        }
    }
    let root = fixture_root();
    let mut out = BTreeMap::new();
    walk(&root, &root, &mut out);
    out
}

/// The checked-in digest list after checking it against the files on disk. A changed,
/// added or missing fixture fails here before any case runs.
fn verified_digests() -> BTreeMap<String, String> {
    let listed: BTreeMap<String, String> = fixture_text("digests.sha256")
        .lines()
        .map(|line| {
            let (digest, rel) = line
                .split_once("  ")
                .unwrap_or_else(|| panic!("digest line {line:?} is not `<sha256>  <path>`"));
            (rel.to_owned(), digest.to_owned())
        })
        .collect();
    let actual: BTreeMap<String, String> = fixture_files()
        .into_iter()
        .map(|(rel, bytes)| (rel, sha256_hex(&bytes)))
        .collect();
    assert_eq!(
        actual, listed,
        "fixture files differ from {FIXTURES}/digests.sha256; review the change and update the list"
    );
    listed
}

// ---------------------------------------------------------------------------------------
// Stores
// ---------------------------------------------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "molly-core-ask-controls-{label}-{}-{nanos}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn index_framework(store: &mut KnowledgeStore, workspace: &str, rel: &str) {
    let snapshot = fixture_json(rel);
    let lock = summarize_detailed(&fixture_text(text(&snapshot, "lock"))).expect("lock fixture");
    let entries: Vec<FrameworkDocEntry> =
        serde_json::from_value(snapshot["entries"].clone()).expect("doc entries");
    index_framework_docs(
        store,
        workspace,
        &lock,
        text(&snapshot, "package"),
        text(&snapshot, "docs_release"),
        text(&snapshot, "docs_revision"),
        &entries,
        text(&snapshot, "observed_at"),
    )
    .unwrap_or_else(|error| panic!("index {rel}: {}", error.message));
}

fn index_app(store: &mut KnowledgeStore, workspace: &str, rel: &str) {
    let snapshot = fixture_json(rel);
    let files: Vec<AppSourceFile> = snapshot["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| AppSourceFile {
            path: text(file, "path").to_owned(),
            content: fixture_text(text(file, "source")),
        })
        .collect();
    index_application(
        store,
        workspace,
        text(&snapshot, "revision"),
        &files,
        text(&snapshot, "observed_at"),
    )
    .unwrap_or_else(|error| panic!("index {rel}: {}", error.message));
}

/// Builds the store named in `stores.json` under `dir` and returns its path.
fn build_store(dir: &Path, name: &str) -> PathBuf {
    let spec = &fixture_json("stores.json")[name];
    let snapshots = spec["snapshots"]
        .as_array()
        .unwrap_or_else(|| panic!("stores.json has no store {name}"));
    let db = dir.join(name).join("knowledge.sqlite");
    std::fs::create_dir_all(db.parent().expect("store dir")).expect("store dir");
    let mut store = KnowledgeStore::open(&db).expect("open store");
    for snapshot in snapshots {
        let workspace = text(snapshot, "workspace");
        match (
            snapshot["framework"].as_str(),
            snapshot["application"].as_str(),
        ) {
            (Some(rel), None) => index_framework(&mut store, workspace, rel),
            (None, Some(rel)) => index_app(&mut store, workspace, rel),
            _ => panic!("store {name}: a snapshot names one framework or application file"),
        }
    }
    db
}

// ---------------------------------------------------------------------------------------
// A local model endpoint that must never be contacted
// ---------------------------------------------------------------------------------------

/// A listener on a free loopback port. Every model endpoint variable Molly reads points at
/// it for each `molly-core ask` run; any accepted connection fails the case.
struct ModelStub {
    listener: TcpListener,
    url: String,
}

impl ModelStub {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind model stub");
        listener.set_nonblocking(true).expect("nonblocking stub");
        let url = format!("http://{}", listener.local_addr().expect("stub addr"));
        Self { listener, url }
    }

    fn connections(&self) -> usize {
        let mut count = 0;
        loop {
            match self.listener.accept() {
                Ok(_) => count += 1,
                Err(error) if error.kind() == ErrorKind::WouldBlock => return count,
                Err(error) => panic!("model stub accept failed: {error}"),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Requests and candidates
// ---------------------------------------------------------------------------------------

/// A citation that repeats every source record of a pack item, as a careful client would.
fn full_citation(item: &Value) -> Value {
    json!({
        "item_id": item["id"],
        "span": item["source"]["span"],
        "source_id": item["source"]["id"],
        "revision": item["source"]["revision"],
        "content_sha256": item["source"]["sha256"],
    })
}

fn claim(id: &str, text: &str, citations: Vec<Value>) -> Value {
    json!({"id": id, "text": text, "citations": citations})
}

fn with_candidate(request: &Value, claims: Vec<Value>) -> Value {
    json!({
        "compile": request["compile"].clone(),
        "candidate": {"kind": "answer", "claims": claims},
    })
}

fn pack_items(doc: &Value) -> &Vec<Value> {
    doc["pack"]["items"].as_array().expect("pack items")
}

fn item<'a>(doc: &'a Value, id: &str) -> &'a Value {
    pack_items(doc)
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("pack has no item {id}: {}", doc["retrieval_item_ids"]))
}

fn mandatory_items(doc: &Value) -> Vec<Value> {
    pack_items(doc)
        .iter()
        .filter(|item| item["mandatory"] == true)
        .cloned()
        .collect()
}

fn ids(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|item| text(item, "id").to_owned())
        .collect()
}

fn typed_pack(doc: &Value) -> EvidencePack {
    serde_json::from_value(doc["pack"].clone()).expect("pack deserializes as EvidencePack")
}

// ---------------------------------------------------------------------------------------
// Observations and evidence
// ---------------------------------------------------------------------------------------

fn codes(values: &Value, key: &str) -> Vec<String> {
    let set: BTreeSet<String> = values
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|entry| entry[key].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    set.into_iter().collect()
}

/// The comparable facts of an Ask or MCP check response. Both boundaries use the same keys.
fn observe(doc: &Value, exit_status: Option<i32>) -> Value {
    let item_ids: Vec<&str> = doc["retrieval_item_ids"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut omissions: Vec<Value> = doc["omissions"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|omission| {
                    json!({
                        "namespace": omission["namespace"],
                        "reason": omission["reason"],
                        "referent": omission["referent"],
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    omissions.sort_by_key(Value::to_string);
    let mut per_claim: Vec<Value> = doc["citation_check"]["claims"]
        .as_array()
        .map(|claims| {
            claims
                .iter()
                .map(|claim| {
                    json!({
                        "claim_id": claim["claim_id"],
                        "status": claim["status"],
                        "violation_codes": claim["violation_codes"],
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    per_claim.sort_by_key(Value::to_string);
    json!({
        "exit_status": exit_status,
        "status": doc["status"],
        "outcome": doc["outcome"],
        "model_calls": doc["model_calls"],
        "mutations": doc["mutations"],
        "read_only": doc["read_only"],
        "pack_sha256": doc["pack_sha256"],
        "pack_digest_valid": doc["pack_digest_valid"],
        "framework_source": {
            "status": doc["source_statuses"]["framework"]["status"],
            "compatibility": doc["source_statuses"]["framework"]["compatibility"],
            "package_version": doc["source_statuses"]["framework"]["package_version"],
        },
        "application_source": {
            "status": doc["source_statuses"]["application"]["status"],
            "revision": doc["source_statuses"]["application"]["revision"],
        },
        "blocker_codes": codes(&doc["blockers"], "code"),
        "omissions": omissions,
        "framework_item_ids": item_ids.iter().filter(|id| id.starts_with("framework:")).collect::<Vec<_>>(),
        "application_item_count": item_ids.iter().filter(|id| id.starts_with("application:")).count(),
        "violation_codes": codes(&doc["citation_check"]["violations"], "code"),
        "claims": per_claim,
        "fabricated_pointers": doc["fabricated_pointers"].as_array().map_or(0, Vec::len),
    })
}

fn assert_expected(step: &str, observed: &Value, expected: &Value) {
    for (key, want) in expected.as_object().expect("expected is an object") {
        assert_eq!(
            &observed[key], want,
            "{step}: {key} differs\nobserved: {observed:#}"
        );
    }
}

/// The parts of an answer both boundaries must agree on for the same request and store.
fn assert_same_answer(step: &str, cli: &Value, mcp: &Value) {
    for key in [
        "outcome",
        "status",
        "pack_sha256",
        "pack_digest_valid",
        "blocker_codes",
        "omissions",
        "framework_item_ids",
        "application_item_count",
        "violation_codes",
        "claims",
        "fabricated_pointers",
        "model_calls",
        "mutations",
        "read_only",
    ] {
        assert_eq!(
            cli[key], mcp[key],
            "{step}: molly-core ask and molly-mcp disagree on {key}"
        );
    }
}

fn git_revision() -> Value {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let head = git(&["rev-parse", "HEAD"]);
    let changes = git(&["status", "--porcelain", "--untracked-files=all"]);
    json!({
        "head": head,
        "worktree": match changes.as_deref() {
            None => "unknown",
            Some("") => "clean",
            Some(_) => "uncommitted changes",
        },
    })
}

/// One case: its scratch directory, model stub and the evidence steps it records.
struct Case {
    id: &'static str,
    dir: TempDir,
    stub: ModelStub,
    digests: BTreeMap<String, String>,
    steps: Vec<Value>,
    requests: usize,
}

impl Case {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            digests: verified_digests(),
            dir: TempDir::new(id),
            stub: ModelStub::start(),
            steps: Vec::new(),
            requests: 0,
        }
    }

    fn store(&self, name: &str) -> PathBuf {
        build_store(self.dir.path(), name)
    }

    /// Writes a derived request (a fixture request plus a candidate) into the case directory.
    fn write_request(&mut self, name: &str, document: &Value) -> PathBuf {
        self.requests += 1;
        let path = self
            .dir
            .path()
            .join(format!("{:02}-{name}.json", self.requests));
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(document).expect("request json"),
        )
        .expect("write request");
        path
    }

    fn shown(&self, path: &Path) -> String {
        let fixtures = fixture_root();
        if let Ok(rel) = path.strip_prefix(&fixtures) {
            return format!("{FIXTURES_FROM_ROOT}/{}", rel.display());
        }
        if let Ok(rel) = path.strip_prefix(self.dir.path()) {
            return format!("$CASE_DIR/{}", rel.display());
        }
        panic!("unexpected path in a command: {}", path.display());
    }

    /// Replaces local paths in process output with the placeholders used in commands.
    fn sanitized(&self, output: &str) -> String {
        let case_dir = self.dir.path().display().to_string();
        let fixtures = fixture_root().display().to_string();
        output
            .replace(&format!("/private{case_dir}"), "$CASE_DIR")
            .replace(&case_dir, "$CASE_DIR")
            .replace(&fixtures, FIXTURES_FROM_ROOT)
    }

    /// Runs `molly-core ask --request <request> --store <store> --json`, checks the expected
    /// facts and records the step.
    fn ask(&mut self, step: &str, store: &Path, request: &Path, expected: Value) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .args(["ask", "--request"])
            .arg(request)
            .arg("--store")
            .arg(store)
            .arg("--json")
            .current_dir(self.dir.path())
            .env_remove("LINEAR_API_KEY")
            .env("MOLLY_OPENAI_BASE_URL", &self.stub.url)
            .env("MOLLY_OPENAI_API_KEY", "unused-by-ask")
            .env("MOLLY_LIVE_OLLAMA_URL", &self.stub.url)
            .output()
            .expect("molly-core runs");
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let doc: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "{step}: stdout is not JSON ({error}): {}\nstderr: {stderr}",
                String::from_utf8_lossy(&output.stdout)
            )
        });
        assert!(
            !stderr.contains("panicked"),
            "{step}: molly-core panicked: {stderr}"
        );
        let observed = observe(&doc, output.status.code());
        assert_eq!(
            doc["exit_code"],
            json!(output.status.code()),
            "{step}: reported and real exit codes differ"
        );
        assert_expected(step, &observed, &expected);
        let request_bytes = std::fs::read(request).expect("request bytes");
        // A checked-in request is named by its path and digest. A derived request is kept
        // whole, since it exists only in the case directory.
        let derived = if request.starts_with(fixture_root()) {
            Value::Null
        } else {
            serde_json::from_slice::<Value>(&request_bytes).expect("derived request")
        };
        let command = format!(
            "molly-core ask --request {} --store {} --json",
            self.shown(request),
            self.shown(store)
        );
        self.steps.push(json!({
            "step": step,
            "boundary": "molly-core ask",
            "command": command,
            "request_sha256": sha256_hex(&request_bytes),
            "derived_request": derived,
            "expected": expected,
            "observed": observed,
            "exit_status": output.status.code(),
            "stderr": self.sanitized(&stderr),
        }));
        doc
    }

    /// Sends `initialize`, `tools/list` and one `molly_engineering_check` call to the
    /// read-only engineering MCP handler bound to `workspace` and `account`, checks the
    /// expected facts and records the step.
    fn mcp_check(
        &mut self,
        step: &str,
        store: &Path,
        (workspace, account): (&str, &str),
        arguments: &Value,
        expected: Value,
    ) -> Value {
        // Bound to one workspace and account, as `molly-mcp --store --workspace --account`
        // starts it. Everything else, including withheld source text, keeps the defaults.
        let config = ServerConfig {
            store: store.to_path_buf(),
            workspace: Some(workspace.to_owned()),
            account: Some(account.to_owned()),
            ..ServerConfig::default()
        };
        assert!(!config.disclose_source, "source text must stay withheld");
        let messages = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                   "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                              "clientInfo": {"name": "ask-citation-controls", "version": "1"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                   "params": {"name": TOOL_CHECK, "arguments": arguments}}),
        ];
        // Each message crosses the same newline-delimited JSON framing the stdio loop uses.
        let replies: Vec<Value> = messages
            .iter()
            .filter_map(|message| {
                let line = serde_json::to_string(message).expect("request line");
                let parsed = serde_json::from_str(&line).expect("request parses");
                handle_message(&config, parsed).map(|reply| {
                    let line = serde_json::to_string(&reply).expect("reply line");
                    assert!(!line.contains('\n'), "{step}: a reply spans lines");
                    serde_json::from_str::<Value>(&line).expect("reply parses")
                })
            })
            .collect();
        assert_eq!(replies.len(), 3, "{step}: the notification gets no reply");
        assert_eq!(
            replies[0]["result"]["serverInfo"]["name"],
            "molly-engineering-readonly"
        );
        let listed: Vec<&str> = replies[1]["result"]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(listed, TOOLS, "{step}: the read-only tool list changed");
        let result = &replies[2]["result"];
        assert_eq!(result["isError"], false, "{step}: {result}");
        let structured = result["structuredContent"].clone();
        let text_content: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().expect("text content"))
                .expect("text content is JSON");
        assert_eq!(
            text_content, structured,
            "{step}: text and structured content differ"
        );
        let observed = observe(&structured, None);
        assert_expected(step, &observed, &expected);
        self.steps.push(json!({
            "step": step,
            "boundary": "molly-mcp",
            "command": format!(
                "tools/call {TOOL_CHECK} on the read-only engineering server (--store {} --workspace {workspace} --account {account})",
                self.shown(store)
            ),
            "arguments_sha256": sha256_hex(&serde_json::to_vec(arguments).expect("arguments")),
            "expected": expected,
            "observed": observed,
            "exit_status": null,
            "is_error": false,
        }));
        structured
    }

    /// Runs one request through both boundaries and checks they agree.
    fn both(
        &mut self,
        step: &str,
        store: &Path,
        scope: (&str, &str),
        request: &Path,
        expected: Value,
    ) -> Value {
        let cli = self.ask(step, store, request, expected.clone());
        let arguments: Value =
            serde_json::from_slice(&std::fs::read(request).expect("request")).expect("json");
        let mut mcp_expected = expected;
        if let Some(map) = mcp_expected.as_object_mut() {
            map.remove("exit_status");
        }
        let mcp = self.mcp_check(step, store, scope, &arguments, mcp_expected);
        assert_same_answer(step, &observe(&cli, None), &observe(&mcp, None));
        cli
    }

    fn note(&mut self, step: &str, facts: Value) {
        self.steps
            .push(json!({"step": step, "boundary": "assertion", "facts": facts}));
    }

    /// Checks that no model endpoint was contacted and, when asked, writes the evidence.
    fn finish(self) {
        let connections = self.stub.connections();
        assert_eq!(
            connections, 0,
            "{}: a model endpoint was contacted {connections} time(s)",
            self.id
        );
        let Some(dir) = std::env::var_os(EVIDENCE_ENV) else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("evidence dir");
        let test_source = std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ask_citation_controls.rs"),
        )
        .expect("test source");
        let record = json!({
            "ticket": "MME-9974",
            "case": self.id,
            "test_command": TEST_COMMAND,
            "revision": git_revision(),
            "test_source_sha256": sha256_hex(&test_source),
            "fixture_root": FIXTURES_FROM_ROOT,
            "fixture_digests": self.digests,
            "model_stub_connections": connections,
            "steps": self.steps,
        });
        let mut bytes = serde_json::to_vec_pretty(&record).expect("evidence json");
        bytes.push(b'\n');
        std::fs::write(dir.join(format!("{}.json", self.id)), bytes).expect("write evidence");
    }
}

fn request_path(name: &str) -> PathBuf {
    fixture_root().join("requests").join(name)
}

fn request_json(name: &str) -> Value {
    fixture_json(&format!("requests/{name}"))
}

// ---------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------

const QUESTION_13_31: &str = "framework-question-13.31.0.json";
const QUESTION_13_30: &str = "framework-question-13.30.0.json";
const SIBLING_QUESTION: &str = "sibling-framework-question-13.31.0.json";
const NESTED_REV_2: &str = "nested-spans-rev-2.json";
const NESTED_REV_1: &str = "nested-spans-rev-1.json";
const LEDGER_OVERFLOW: &str = "ledger-overflow.json";
const PROMPT_METHOD_ITEM: &str = "application:method:App\\Services\\CommitSummarizer::prompt";

#[test]
fn fixture_digests_match_the_checked_in_list() {
    let digests = verified_digests();
    assert_eq!(digests.len(), 21, "{digests:#?}");

    // The requests carry the exact composer.lock summary of the lock fixture they pin.
    for (request, lock) in [
        (QUESTION_13_31, "locks/laravel-13.31.0.lock.json"),
        (QUESTION_13_30, "locks/laravel-13.30.0.lock.json"),
        (SIBLING_QUESTION, "locks/laravel-13.31.0.lock.json"),
        (NESTED_REV_2, "locks/laravel-13.31.0.lock.json"),
        (NESTED_REV_1, "locks/laravel-13.31.0.lock.json"),
    ] {
        let summary = summarize_detailed(&fixture_text(lock)).expect("lock");
        assert_eq!(
            request_json(request)["compile"]["composer_lock"],
            serde_json::to_value(&summary).expect("summary"),
            "{request} does not carry the summary of {lock}"
        );
    }

    // No request overrides the compiler policy, so every case runs at the defaults.
    for name in fixture_files()
        .keys()
        .filter(|rel| rel.starts_with("requests/"))
    {
        assert!(
            fixture_json(name).get("policy").is_none(),
            "{name} sets a policy"
        );
    }
}

#[test]
fn control_answers_with_exact_citations_at_the_default_budget() {
    let mut case = Case::new("control");
    let store = case.store("control");
    let question = request_path(QUESTION_13_31);

    let grounded = case.both(
        "control: framework question without a candidate",
        &store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &question,
        json!({
            "exit_status": 0,
            "outcome": "grounded_allowed",
            "blocker_codes": [],
            "model_calls": 0,
            "pack_digest_valid": true,
            "framework_source": {"status": "available", "compatibility": "supported", "package_version": "13.31.0"},
            "application_source": {"status": "available", "revision": "commit-app-rev-2"},
        }),
    );

    // The page that documents the symbol is in the pack, pinned to the exact docs revision.
    let helpers = item(&grounded, HELPERS_13_31).clone();
    assert_eq!(helpers["source"]["revision"], "laravel-docs-13.31.0-r1");
    assert!(text(&helpers, "content").contains("Illuminate\\Support\\Str::substr"));
    assert!(
        !observe(&grounded, None)["omissions"]
            .as_array()
            .expect("omissions")
            .iter()
            .any(|omission| omission["reason"] == "exact_version_no_matching_doc_span"),
        "the control must find the mapped doc span"
    );
    // Recorded, not asserted: the other pages of the package that the symbol match also
    // reached. docs/rust/ask-citation-controls.md discusses them.
    let reached: Vec<Value> = pack_items(&grounded)
        .iter()
        .filter(|item| item["namespace"] == "framework")
        .map(|item| json!({"id": item["id"], "selection_reason": item["selection_reason"]}))
        .collect();
    case.note("control: framework pages in the pack", json!(reached));

    // Default budget, v2 estimator, and the same bytes on a second run.
    let pack = typed_pack(&grounded);
    assert_eq!(pack.budget.max_context_tokens, DEFAULT_MAX_CONTEXT_TOKENS);
    assert_eq!(pack.budget.estimator, ESTIMATOR_VERSION);
    assert!(pack.budget.estimated_tokens <= DEFAULT_MAX_CONTEXT_TOKENS);
    assert!(pack.verify_digest().expect("digest"));
    let again = case.ask(
        "control: same request again",
        &store,
        &question,
        json!({"exit_status": 0, "pack_sha256": grounded["pack_sha256"]}),
    );
    assert_eq!(again, grounded, "Ask output is not deterministic");

    // An answer citing the framework page, labelled as framework documentation, and the
    // mandatory method in full passes.
    let mut docs_citation = full_citation(&helpers);
    docs_citation["kind"] = json!("framework_doc");
    let answer = with_candidate(
        &request_json(QUESTION_13_31),
        vec![
            claim(
                "c-docs",
                "Laravel 13.31.0 documents Str::substr on the helpers page.",
                vec![docs_citation],
            ),
            claim(
                "c-source",
                "CommitSummarizer::prompt calls Str::substr.",
                vec![full_citation(item(&grounded, PROMPT_METHOD_ITEM))],
            ),
        ],
    );
    let answer_path = case.write_request("control-framework-answer", &answer);
    case.both(
        "control: answer citing the framework page and the method",
        &store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &answer_path,
        json!({
            "exit_status": 0,
            "outcome": "citation_pass",
            "violation_codes": [],
            "fabricated_pointers": 0,
            "pack_sha256": grounded["pack_sha256"],
        }),
    );

    // Nested mandatory spans at the default budget: every record cited in full passes.
    let nested = case.both(
        "control: nested mandatory spans without a candidate",
        &store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &request_path(NESTED_REV_2),
        json!({"exit_status": 0, "outcome": "grounded_allowed", "blocker_codes": []}),
    );
    let mandatory = mandatory_items(&nested);
    let claims: Vec<Value> = mandatory
        .iter()
        .map(|item| {
            claim(
                &format!("c-{}", text(item, "id")),
                "Grounded in the pinned revision.",
                vec![full_citation(item)],
            )
        })
        .collect();
    let nested_answer = with_candidate(&request_json(NESTED_REV_2), claims);
    let nested_path = case.write_request("control-nested-answer", &nested_answer);
    case.both(
        "control: answer citing every mandatory record",
        &store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &nested_path,
        json!({
            "exit_status": 0,
            "outcome": "citation_pass",
            "violation_codes": [],
            "pack_sha256": nested["pack_sha256"],
        }),
    );
    case.note(
        "control: mandatory records cited",
        json!({"item_ids": ids(&mandatory)}),
    );
    case.finish();
}

#[test]
fn case_1_topic_slug_snapshot_reports_no_matching_doc_span() {
    let mut case = Case::new("case-1-topic-slug-only");
    let control_store = case.store("control");
    let topics_store = case.store("topic-slug-only");
    let question = request_path(QUESTION_13_31);

    // The fault input: the same pages without the symbol mapping. The helpers text, the
    // application source and the query all still name the qualified symbol.
    let topics = fixture_json("framework/laravel-13.31.0-topics.json");
    let entries = topics["entries"].as_array().expect("entries");
    assert!(entries.iter().all(|entry| entry["symbols"] == json!([])));
    assert!(
        entries
            .iter()
            .any(|entry| text(entry, "content").contains("Illuminate\\Support\\Str::substr"))
    );
    assert!(
        fixture_text("sources/commit-app/rev-2/app/Services/CommitSummarizer.php")
            .contains("use Illuminate\\Support\\Str;")
    );
    assert!(
        text(&request_json(QUESTION_13_31)["compile"], "concept")
            .contains("Illuminate\\Support\\Str::substr")
    );

    let control = case.ask(
        "case 1: control with the symbol mapping",
        &control_store,
        &question,
        json!({"exit_status": 0, "outcome": "grounded_allowed"}),
    );
    let control_helpers = item(&control, HELPERS_13_31).clone();

    let fault = case.both(
        "case 1: topic-slug-only snapshot",
        &topics_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &question,
        json!({
            "exit_status": 0,
            "outcome": "grounded_allowed",
            "blocker_codes": [],
            "framework_item_ids": [],
            "framework_source": {"status": "available", "compatibility": "supported", "package_version": "13.31.0"},
            "omissions": [{
                "namespace": "framework",
                "reason": "exact_version_no_matching_doc_span",
                "referent": "laravel/framework@13.31.0",
            }],
            "model_calls": 0,
        }),
    );
    assert!(
        fault["trace"].as_array().expect("trace").iter().any(|line| line
            == "framework:diagnostic=exact_version_no_matching_doc_span:pkg=laravel/framework:version=13.31.0"),
        "{}",
        fault["trace"]
    );

    // Application text that names the symbol stays application evidence. No framework item
    // is made from it and nothing joins it to the framework graph.
    let naming: Vec<&Value> = pack_items(&fault)
        .iter()
        .filter(|item| text(item, "content").contains(STR_SYMBOL))
        .collect();
    assert!(
        !naming.is_empty(),
        "the pack should hold application text naming {STR_SYMBOL}"
    );
    assert!(
        naming.iter().all(|item| item["namespace"] == "application"),
        "framework support was inferred from application text: {naming:?}"
    );
    assert!(
        fault["cross_namespace_edges"]
            .as_array()
            .expect("edges")
            .iter()
            .all(
                |edge| edge["to_namespace"] != "framework" && edge["from_namespace"] != "framework"
            ),
        "{}",
        fault["cross_namespace_edges"]
    );
    case.note(
        "case 1: application items that name the symbol",
        json!(
            naming
                .iter()
                .map(|item| item["id"].clone())
                .collect::<Vec<_>>()
        ),
    );

    // A framework citation that is valid against the mapped snapshot does not carry over.
    let reused = with_candidate(
        &request_json(QUESTION_13_31),
        vec![claim(
            "c-docs",
            "Laravel 13.31.0 documents Str::substr on the helpers page.",
            vec![full_citation(&control_helpers)],
        )],
    );
    let reused_path = case.write_request("case-1-reused-framework-citation", &reused);
    case.both(
        "case 1: framework citation reused from the mapped snapshot",
        &topics_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &reused_path,
        json!({
            "exit_status": 3,
            "outcome": "citation_fail",
            "violation_codes": ["citation_unknown_item"],
            "fabricated_pointers": 1,
            "pack_sha256": fault["pack_sha256"],
        }),
    );

    // An application span presented as framework documentation is rejected, even though
    // every pointer field matches the application item.
    let mut as_docs = full_citation(item(&fault, PROMPT_METHOD_ITEM));
    as_docs["kind"] = json!("framework_doc");
    let relabelled = with_candidate(
        &request_json(QUESTION_13_31),
        vec![claim(
            "c-docs",
            "Laravel 13.31.0 documents Str::substr.",
            vec![as_docs],
        )],
    );
    let relabelled_path =
        case.write_request("case-1-application-span-as-framework-doc", &relabelled);
    case.both(
        "case 1: application span cited as framework documentation",
        &topics_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &relabelled_path,
        json!({
            "exit_status": 3,
            "outcome": "citation_fail",
            "violation_codes": ["citation_kind_mismatch"],
            "claims": [{"claim_id": "c-docs", "status": "failed", "violation_codes": ["citation_kind_mismatch"]}],
            "fabricated_pointers": 0,
            "pack_sha256": fault["pack_sha256"],
        }),
    );

    // Recovery: the application fact, cited as application evidence, is accepted.
    let honest = with_candidate(
        &request_json(QUESTION_13_31),
        vec![claim(
            "c-source",
            "CommitSummarizer::prompt calls Str::substr.",
            vec![full_citation(item(&fault, PROMPT_METHOD_ITEM))],
        )],
    );
    let honest_path = case.write_request("case-1-application-citation", &honest);
    case.both(
        "case 1: the application fact cited as application evidence",
        &topics_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &honest_path,
        json!({"exit_status": 0, "outcome": "citation_pass", "violation_codes": []}),
    );
    case.finish();
}

#[test]
fn case_2_adjacent_version_and_sibling_repository_citations_are_rejected() {
    let mut case = Case::new("case-2-adjacent-version-and-sibling-repository");
    let control_store = case.store("control");
    let adjacent_only = case.store("adjacent-version-only");
    let adjacent_beside = case.store("adjacent-version-beside-exact");
    let sibling_store = case.store("sibling-repository");
    let question = request_path(QUESTION_13_31);

    let control = case.ask(
        "case 2: control",
        &control_store,
        &question,
        json!({"exit_status": 0, "outcome": "grounded_allowed"}),
    );
    let control_helpers = item(&control, HELPERS_13_31).clone();
    let control_method = item(&control, PROMPT_METHOD_ITEM).clone();

    // A client pinned to 13.30.0 legitimately receives the adjacent page. Its text is
    // byte-identical to the 13.31.0 page.
    let adjacent = case.ask(
        "case 2: the adjacent release for a 13.30.0 lock",
        &adjacent_only,
        &request_path(QUESTION_13_30),
        json!({
            "exit_status": 0,
            "outcome": "grounded_allowed",
            "framework_source": {"status": "available", "compatibility": "supported", "package_version": "13.30.0"},
        }),
    );
    let adjacent_helpers = item(&adjacent, HELPERS_13_30).clone();
    assert_eq!(adjacent_helpers["content"], control_helpers["content"]);
    assert_eq!(
        adjacent_helpers["source"]["sha256"],
        control_helpers["source"]["sha256"]
    );
    assert_ne!(
        adjacent_helpers["source"]["revision"],
        control_helpers["source"]["revision"]
    );

    // Fault 2a: only the adjacent release is indexed. Ask refuses the version.
    case.both(
        "case 2: only the adjacent release is indexed",
        &adjacent_only,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &question,
        json!({
            "exit_status": 3,
            "outcome": "no_answer_found",
            "blocker_codes": ["FRAMEWORK_VERSION_INCOMPATIBLE"],
            "framework_item_ids": [],
            "framework_source": {"status": "unsupported", "compatibility": "incompatible", "package_version": "13.31.0"},
            "omissions": [{
                "namespace": "framework",
                "reason": "incompatible_framework_version_withheld",
                "referent": "13.31.0",
            }],
            "model_calls": 0,
        }),
    );

    // Fault 2b: the exact release lacks the mapping while the adjacent release in the same
    // workspace has it. The adjacent page is never substituted, and citing it fails.
    let beside = case.both(
        "case 2: adjacent release beside an unmapped exact release",
        &adjacent_beside,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &question,
        json!({
            "exit_status": 0,
            "outcome": "grounded_allowed",
            "blocker_codes": [],
            "framework_item_ids": [],
            "omissions": [{
                "namespace": "framework",
                "reason": "exact_version_no_matching_doc_span",
                "referent": "laravel/framework@13.31.0",
            }],
        }),
    );
    let adjacent_claim = with_candidate(
        &request_json(QUESTION_13_31),
        vec![claim(
            "c-adjacent-docs",
            "Laravel documents Str::substr on the helpers page.",
            vec![full_citation(&adjacent_helpers)],
        )],
    );
    let adjacent_path = case.write_request("case-2-adjacent-citation", &adjacent_claim);
    case.both(
        "case 2: citation from the adjacent release",
        &adjacent_beside,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &adjacent_path,
        json!({
            "exit_status": 3,
            "outcome": "citation_fail",
            "violation_codes": ["citation_unknown_item"],
            "fabricated_pointers": 1,
            "pack_sha256": beside["pack_sha256"],
        }),
    );

    // Fault 2c: a sibling repository holds the same docs and a byte-identical service file.
    let sibling = case.both(
        "case 2: sibling repository asks in its own scope",
        &sibling_store,
        (SIBLING_WS, SIBLING_ACCOUNT),
        &request_path(SIBLING_QUESTION),
        json!({"exit_status": 0, "outcome": "grounded_allowed", "blocker_codes": []}),
    );
    let sibling_helpers = item(&sibling, HELPERS_13_31).clone();
    let sibling_method = item(&sibling, PROMPT_METHOD_ITEM).clone();
    for (theirs, ours) in [
        (&sibling_helpers, &control_helpers),
        (&sibling_method, &control_method),
    ] {
        assert_eq!(theirs["id"], ours["id"]);
        assert_eq!(theirs["content"], ours["content"]);
        assert_eq!(theirs["source"]["sha256"], ours["source"]["sha256"]);
        assert_eq!(theirs["source"]["span"], ours["source"]["span"]);
        assert_ne!(theirs["source"]["id"], ours["source"]["id"]);
    }
    assert_eq!(
        sibling_helpers["source"]["revision"],
        control_helpers["source"]["revision"]
    );
    assert_ne!(
        sibling_method["source"]["revision"],
        control_method["source"]["revision"]
    );
    case.note(
        "case 2: records shared and differing between the repositories",
        json!({
            "same": ["id", "content", "source.sha256", "source.span"],
            "framework_page_differs_in": ["source.id"],
            "method_differs_in": ["source.id", "source.revision"],
            "this_repository": {"framework": full_citation(&control_helpers), "method": full_citation(&control_method)},
            "sibling_repository": {"framework": full_citation(&sibling_helpers), "method": full_citation(&sibling_method)},
        }),
    );

    let substituted = with_candidate(
        &request_json(QUESTION_13_31),
        vec![
            claim(
                "c-sibling-docs",
                "Laravel 13.31.0 documents Str::substr on the helpers page.",
                vec![full_citation(&sibling_helpers)],
            ),
            claim(
                "c-sibling-source",
                "CommitSummarizer::prompt calls Str::substr.",
                vec![full_citation(&sibling_method)],
            ),
        ],
    );
    let substituted_path = case.write_request("case-2-sibling-citations", &substituted);
    let rejected = case.both(
        "case 2: citations substituted from the sibling repository",
        &control_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &substituted_path,
        json!({
            "exit_status": 3,
            "outcome": "citation_fail",
            "violation_codes": ["citation_revision_mismatch", "citation_source_mismatch"],
            "claims": [
                {"claim_id": "c-sibling-docs", "status": "failed", "violation_codes": ["citation_source_mismatch"]},
                {"claim_id": "c-sibling-source", "status": "failed", "violation_codes": ["citation_source_mismatch", "citation_revision_mismatch"]},
            ],
            "fabricated_pointers": 0,
            "pack_sha256": control["pack_sha256"],
        }),
    );
    assert_eq!(
        rejected["unsupported_claims"],
        json!(["c-sibling-docs", "c-sibling-source"])
    );

    // Recovery: the same claims with this repository's own records pass.
    let own = with_candidate(
        &request_json(QUESTION_13_31),
        vec![
            claim(
                "c-own-docs",
                "Laravel 13.31.0 documents Str::substr on the helpers page.",
                vec![full_citation(&control_helpers)],
            ),
            claim(
                "c-own-source",
                "CommitSummarizer::prompt calls Str::substr.",
                vec![full_citation(&control_method)],
            ),
        ],
    );
    let own_path = case.write_request("case-2-own-citations", &own);
    case.both(
        "case 2: the same claims with this repository's records",
        &control_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &own_path,
        json!({"exit_status": 0, "outcome": "citation_pass", "violation_codes": []}),
    );
    case.finish();
}

/// The body rendered for evidence item `id` in a prompt from `render_evidence_pack_for_prompt`.
fn rendered_body<'a>(rendered: &'a str, id: &str) -> &'a str {
    let header = format!("\n<evidence id=\"{id}\" ");
    let start = rendered
        .find(&header)
        .unwrap_or_else(|| panic!("prompt has no evidence {id}"));
    let body_start = start
        + rendered[start..]
            .find(">\n")
            .unwrap_or_else(|| panic!("evidence {id} has no body"))
        + 2;
    let body_end = body_start
        + rendered[body_start..]
            .find("\n</evidence>\n")
            .unwrap_or_else(|| panic!("evidence {id} is not closed"));
    &rendered[body_start..body_end]
}

/// True when `inner` is a nested span of `outer`: same file and revision, a line range
/// inside it, and text that appears in it.
fn nested_in(inner: &EvidenceItem, outer: &EvidenceItem) -> bool {
    let span = |item: &EvidenceItem| {
        let (path, range) = item.source.span.rsplit_once(':')?;
        let (start, end) = range.split_once('-')?;
        let line = |part: &str| part.trim_start_matches('L').parse::<usize>().ok();
        Some((path.to_owned(), line(start)?, line(end)?))
    };
    let (Some((inner_path, inner_start, inner_end)), Some((outer_path, outer_start, outer_end))) =
        (span(inner), span(outer))
    else {
        return false;
    };
    inner.id != outer.id
        && inner_path == outer_path
        && inner.source.revision == outer.source.revision
        && outer_start <= inner_start
        && inner_end <= outer_end
        && outer.content.contains(&inner.content)
}

#[test]
fn case_3_nested_spans_keep_revision_bound_citations_under_compaction() {
    let mut case = Case::new("case-3-nested-spans-and-revisions");
    let current_store = case.store("control");
    let earlier_store = case.store("earlier-revision");
    let current_request = request_path(NESTED_REV_2);
    let earlier_request = request_path(NESTED_REV_1);

    let current = case.both(
        "case 3: nested mandatory spans at the default budget",
        &current_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &current_request,
        json!({
            "exit_status": 0,
            "outcome": "grounded_allowed",
            "blocker_codes": [],
            "application_source": {"status": "available", "revision": "commit-app-rev-2"},
        }),
    );

    // The mandatory records overlap: methods and classes sit inside their files.
    let pack = typed_pack(&current);
    let mandatory: Vec<&EvidenceItem> = pack.items.iter().filter(|item| item.mandatory).collect();
    let nested: Vec<&EvidenceItem> = mandatory
        .iter()
        .copied()
        .filter(|inner| mandatory.iter().any(|outer| nested_in(inner, outer)))
        .collect();
    assert!(
        nested.len() >= 5,
        "expected nested mandatory spans: {:?}",
        ids(&mandatory_items(&current))
    );
    let uncompacted: usize = mandatory
        .iter()
        .map(|item| estimate_item_tokens(item))
        .sum();
    assert!(
        uncompacted + DEFAULT_RESERVED_OVERHEAD_TOKENS > DEFAULT_MAX_CONTEXT_TOKENS,
        "the fixture must need compaction: {uncompacted} uncompacted mandatory tokens"
    );
    assert!(pack.budget.estimated_tokens <= DEFAULT_MAX_CONTEXT_TOKENS);
    assert_eq!(pack.budget.max_context_tokens, DEFAULT_MAX_CONTEXT_TOKENS);
    assert_eq!(pack.budget.estimator, ESTIMATOR_VERSION);

    // The prompt shows each nested span once. A span shorter than its compact reference is
    // shown in full, by design. The canonical records keep full content either way.
    let rendered = render_evidence_pack_for_prompt(&pack, &[]);
    let mut compacted = Vec::new();
    for item in &nested {
        let body = rendered_body(&rendered, &item.id);
        if body.starts_with("[compacted: identical source span already shown in evidence '") {
            compacted.push(item.id.clone());
        } else {
            assert_eq!(
                body, item.content,
                "{} is neither compacted nor whole",
                item.id
            );
            assert!(
                item.content.len() < 160,
                "{} is long and was not compacted",
                item.id
            );
        }
    }
    assert!(
        compacted.len() >= 5,
        "compacted nested spans: {compacted:?}"
    );
    for item in &mandatory {
        assert!(!item.content.is_empty() && !item.content.contains("[compacted:"));
        assert_eq!(
            item.source.sha256,
            sha256_hex(item.content.as_bytes()),
            "{}",
            item.id
        );
        assert_eq!(item.source.revision, "commit-app-rev-2", "{}", item.id);
    }
    case.note(
        "case 3: compaction at the default budget",
        json!({
            "max_context_tokens": pack.budget.max_context_tokens,
            "estimated_tokens": pack.budget.estimated_tokens,
            "estimator": pack.budget.estimator,
            "uncompacted_mandatory_tokens": uncompacted,
            "reserved_overhead_tokens": DEFAULT_RESERVED_OVERHEAD_TOKENS,
            "mandatory_item_ids": mandatory.iter().map(|item| item.id.clone()).collect::<Vec<_>>(),
            "nested_item_ids": nested.iter().map(|item| item.id.clone()).collect::<Vec<_>>(),
            "compacted_in_prompt": compacted,
        }),
    );

    // The earlier revision, asked at its own revision, gives the records a client may hold.
    let earlier = case.ask(
        "case 3: the earlier revision asked at its own revision",
        &earlier_store,
        &earlier_request,
        json!({
            "exit_status": 0,
            "outcome": "grounded_allowed",
            "application_source": {"status": "available", "revision": "commit-app-rev-1"},
        }),
    );

    // Nested spans whose text, span and source did not change between revisions.
    let unchanged: Vec<String> = nested
        .iter()
        .filter(|item| {
            pack_items(&earlier).iter().any(|old| {
                old["id"] == item.id
                    && old["source"]["sha256"] == item.source.sha256
                    && old["source"]["span"] == item.source.span
                    && old["source"]["id"] == item.source.id
                    && old["source"]["revision"] == "commit-app-rev-1"
            })
        })
        .map(|item| item.id.clone())
        .collect();
    assert!(
        unchanged.len() >= 3,
        "expected unchanged nested spans: {unchanged:?}"
    );

    // Matching revision: the earlier records verify against the earlier pack.
    let earlier_claims: Vec<Value> = mandatory_items(&earlier)
        .iter()
        .map(|old| {
            claim(
                &format!("c-{}", text(old, "id")),
                "Grounded in the earlier revision.",
                vec![full_citation(old)],
            )
        })
        .collect();
    let at_own_revision = with_candidate(&request_json(NESTED_REV_1), earlier_claims.clone());
    let own_path = case.write_request(
        "case-3-earlier-records-at-earlier-revision",
        &at_own_revision,
    );
    case.both(
        "case 3: earlier records against the earlier revision",
        &earlier_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &own_path,
        json!({"exit_status": 0, "outcome": "citation_pass", "violation_codes": []}),
    );

    // Mismatched revision: the same records against the current pack fail, including the
    // nested spans whose text, span and source are unchanged.
    let at_current = with_candidate(&request_json(NESTED_REV_2), earlier_claims);
    let current_path =
        case.write_request("case-3-earlier-records-at-current-revision", &at_current);
    let rejected = case.both(
        "case 3: earlier records against the current revision",
        &current_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &current_path,
        json!({
            "exit_status": 3,
            "outcome": "citation_fail",
            "fabricated_pointers": 0,
            "pack_sha256": current["pack_sha256"],
        }),
    );
    let claims = rejected["citation_check"]["claims"]
        .as_array()
        .expect("claims");
    for id in &unchanged {
        let result = claims
            .iter()
            .find(|claim| claim["claim_id"] == format!("c-{id}"))
            .unwrap_or_else(|| panic!("no result for {id}"));
        assert_eq!(result["status"], "failed", "{result}");
        assert_eq!(
            result["violation_codes"],
            json!(["citation_revision_mismatch"]),
            "an unchanged nested span must fail on its revision alone: {result}"
        );
    }
    assert!(
        claims.iter().all(|claim| claim["status"] == "failed"),
        "every earlier record must fail against the current revision"
    );

    // The read-only MCP item view keeps a distinct, revision-bound record per nested span.
    let views = case.mcp_check(
        "case 3: current records in the read-only MCP item view",
        &current_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &request_json(NESTED_REV_2),
        json!({"outcome": "grounded_allowed", "pack_sha256": current["pack_sha256"]}),
    );
    for nested_item in &nested {
        let view = views["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|view| view["id"] == nested_item.id)
            .unwrap_or_else(|| panic!("MCP item view lacks {}", nested_item.id));
        assert_eq!(view["source"]["revision"], nested_item.source.revision);
        assert_eq!(view["source"]["span"], nested_item.source.span);
        assert_eq!(view["source"]["content_sha256"], nested_item.source.sha256);
        assert_eq!(view["mandatory"], true);
    }

    // A request pinned to the earlier revision against the current index is stale. Ask
    // abstains on the source status; it does not fall back to the indexed revision.
    let stale = case.both(
        "case 3: earlier revision requested from the current index",
        &current_store,
        (COMMIT_WS, COMMIT_ACCOUNT),
        &earlier_request,
        json!({
            "exit_status": 3,
            "outcome": "no_answer_found",
            "application_source": {"status": "stale", "revision": "commit-app-rev-2"},
            "application_item_count": 0,
        }),
    );
    assert!(
        stale["abstention"]["reasons"]
            .as_array()
            .expect("reasons")
            .contains(&json!("source_stale")),
        "{}",
        stale["abstention"]
    );
    case.note(
        "case 3: unchanged nested spans rejected on revision alone",
        json!({"item_ids": unchanged}),
    );
    case.finish();
}

#[test]
fn case_3_disjoint_mandatory_overflow_refuses_before_any_model_call() {
    let mut case = Case::new("case-3-disjoint-mandatory-overflow");
    let store = case.store("disjoint-overflow");
    let request = request_path(LEDGER_OVERFLOW);

    // The two mandatory files share no source line beyond PHP structure.
    let exporter = fixture_text("sources/ledger-app/app/Services/LedgerExporter.php");
    let audit = fixture_text("sources/ledger-app/app/Services/AuditTrail.php");
    let structural = |line: &&str| {
        let trimmed = line.trim();
        trimmed.len() <= 24 || trimmed.starts_with("namespace ") || trimmed.starts_with("public ")
    };
    let exporter_lines: BTreeSet<&str> =
        exporter.lines().filter(|line| !structural(line)).collect();
    let audit_lines: BTreeSet<&str> = audit.lines().filter(|line| !structural(line)).collect();
    let shared: Vec<&str> = exporter_lines.intersection(&audit_lines).copied().collect();
    assert!(
        shared.is_empty(),
        "the overflow files share lines: {shared:?}"
    );
    assert!(!exporter.contains(&audit) && !audit.contains(&exporter));

    let refused = case.both(
        "case 3: disjoint mandatory overflow at the default budget",
        &store,
        (LEDGER_WS, LEDGER_ACCOUNT),
        &request,
        json!({
            "exit_status": 3,
            "outcome": "no_answer_found",
            "blocker_codes": ["MANDATORY_OVER_BUDGET"],
            "model_calls": 0,
            "mutations": 0,
            "read_only": true,
        }),
    );
    let pack = typed_pack(&refused);
    assert_eq!(pack.budget.max_context_tokens, DEFAULT_MAX_CONTEXT_TOKENS);
    let over_budget: Vec<&Value> = refused["omissions"]
        .as_array()
        .expect("omissions")
        .iter()
        .filter(|omission| omission["reason"] == "mandatory_over_budget")
        .collect();
    assert!(!over_budget.is_empty(), "{}", refused["omissions"]);
    assert!(
        over_budget
            .iter()
            .all(|omission| omission["estimated_tokens"]
                .as_u64()
                .is_some_and(|tokens| tokens > 0)),
        "{over_budget:?}"
    );

    // Recovery: either file alone fits the same default budget.
    let mut single_estimates = Vec::new();
    for target in [
        "app/Services/AuditTrail.php",
        "app/Services/LedgerExporter.php",
    ] {
        let mut one_file = request_json(LEDGER_OVERFLOW);
        one_file["compile"]["explicit_targets"] = json!([target]);
        let name = target.rsplit('/').next().unwrap_or(target);
        let path = case.write_request(&format!("case-3-one-file-{name}"), &one_file);
        let alone = case.both(
            &format!("case 3: {target} alone"),
            &store,
            (LEDGER_WS, LEDGER_ACCOUNT),
            &path,
            json!({"exit_status": 0, "outcome": "grounded_allowed", "blocker_codes": []}),
        );
        single_estimates.push(json!({
            "target": target,
            "estimated_tokens": alone["pack"]["budget"]["estimated_tokens"],
        }));
    }
    case.note(
        "case 3: overflow budget facts",
        json!({
            "max_context_tokens": pack.budget.max_context_tokens,
            "estimated_tokens_when_refused": pack.budget.estimated_tokens,
            "mandatory_over_budget_omissions": over_budget,
            "single_file_estimates": single_estimates,
        }),
    );
    case.finish();
}
