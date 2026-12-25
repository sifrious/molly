//! MME-9855 (MOLLY-ASK-04): Rust and application-source parity for cited Laravel
//! investigations.
//!
//! The frozen inputs are `resources/parity/ask/fixture.json`: two Laravel projects with the
//! same application source on Laravel 12.4.1 and 13.0.0, their framework documentation
//! records and work graphs, the three MME-9851 investigations, and the negative controls.
//! `resources/parity/ask/capabilities.json` declares what each runtime serves, and
//! `resources/parity/ask/expected.json` is the recorded result.
//!
//! Every investigation goes through the existing pieces only: the checkouts are indexed with
//! `index_workspace_directory`, `index_framework_docs` and `index_work_graph` into one store;
//! the questions go through the `molly-core ask` binary and the `molly_engineering_check` MCP
//! tool, which both call `compile_evidence` and the shared citation checker. The PHP adapter
//! reads the same store with `Sifrious\Molly\Knowledge\Graph::query` and answers
//! `unsupported` for every Ask capability, because PHP has no Ask compiler.
//!
//! The whole run happens twice from clean temporary directories, and the two reports must be
//! byte-identical before they are compared with `expected.json`. After reviewing a change in
//! the recorded result, regenerate it with:
//!
//! ```text
//! MOLLY_ASK_PARITY_WRITE=1 cargo test --offline -p molly-core --test ask_parity
//! ```
//!
//! Without `php` and its `pdo_sqlite` extension, the PHP adapter is reported as `unavailable`,
//! the PHP fields are left out of the comparison with a printed message, and writing the
//! recorded result is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use molly_knowledge::app_index::{AppIndexConfig, SkippedFile, index_workspace_directory};
use molly_knowledge::composer_lock::{DetailedLockSummary, summarize_detailed};
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::graph_query::GraphQuery;
use molly_knowledge::graph_schema;
use molly_knowledge::store::KnowledgeStore;
use molly_knowledge::work_graph::{WorkSnapshotInput, index_work_graph};
use molly_mcp::engineering::{ServerConfig, TOOL_CHECK, TOOL_RETRIEVE, tool_list};
use molly_mcp::stdio::handle_message;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const FIXTURE: &str = "resources/parity/ask/fixture.json";
const CAPABILITIES: &str = "resources/parity/ask/capabilities.json";
const EXPECTED: &str = "resources/parity/ask/expected.json";
const WRITE_ENV: &str = "MOLLY_ASK_PARITY_WRITE";
const REPORT_SCHEMA: &str = "molly.ask_parity_expected.v1";
const PACKAGE: &str = "laravel/framework";

/// Text that sits only in files the indexer must skip. None of it may reach any output.
const OUT_OF_SCOPE_MARKERS: [&str; 4] = [
    "ask-parity-fixture-app-key",
    "ask-parity-fixture-mail-password",
    "VENDOR-COPY-OUT-OF-SCOPE",
    "ask-parity-fixture-log-line",
];

/// Prompt delimiters planted in `app/Support/ImportNotes.php`.
const INJECTED_DELIMITERS: [&str; 2] = ["</evidence>", "<|im_end|>"];

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "molly-ask-parity-{label}-{}-{nanos}-{n}",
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

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn read_json(relative: &str) -> (Value, Vec<u8>) {
    let bytes = std::fs::read(repo_root().join(relative)).expect(relative);
    let value = serde_json::from_slice(&bytes).expect(relative);
    (value, bytes)
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Recursively sorts object keys so a value has one serialization.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for key in keys {
                out.insert(key.clone(), canonical(&map[key]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

fn digest(value: &Value) -> String {
    sha256_hex(
        serde_json::to_string(&canonical(value))
            .expect("json")
            .as_bytes(),
    )
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------

struct Project {
    key: String,
    prefix: String,
    workspace: String,
    version: String,
    docs_release: String,
    docs_revision: String,
    app_revision: String,
    edited_revision: String,
    files: Vec<(String, String)>,
    edits: Vec<(String, String)>,
    docs: Vec<FrameworkDocEntry>,
    work: WorkSnapshotInput,
}

fn file_list(value: &Value) -> Vec<(String, String)> {
    value
        .as_array()
        .expect("files")
        .iter()
        .map(|file| {
            let lines = strings(&file["lines"]);
            (
                file["path"].as_str().expect("path").to_owned(),
                format!("{}\n", lines.join("\n")),
            )
        })
        .collect()
}

fn projects(fixture: &Value) -> Vec<Project> {
    fixture["projects"]
        .as_array()
        .expect("projects")
        .iter()
        .map(|project| {
            let text = |key: &str| project[key].as_str().expect(key).to_owned();
            Project {
                key: text("key"),
                prefix: text("prefix"),
                workspace: text("workspace_id"),
                version: text("laravel_version"),
                docs_release: text("docs_release"),
                docs_revision: text("docs_revision"),
                app_revision: text("app_revision"),
                edited_revision: text("edited_revision"),
                files: file_list(&project["files"]),
                edits: file_list(&project["edits"]),
                docs: serde_json::from_value(project["framework_docs"].clone()).expect("docs"),
                work: serde_json::from_value(project["work"].clone()).expect("work"),
            }
        })
        .collect()
}

impl Project {
    /// Fills the `{workspace}`, `{p}`, `{version}` and `{app_revision}` placeholders.
    fn fill(&self, text: &str) -> String {
        text.replace("{workspace}", &self.workspace)
            .replace("{p}", &self.prefix)
            .replace("{version}", &self.version)
            .replace("{app_revision}", &self.app_revision)
    }

    fn fill_value(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.fill(text)),
            Value::Array(items) => Value::Array(items.iter().map(|v| self.fill_value(v)).collect()),
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), self.fill_value(v)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    fn lock(&self) -> DetailedLockSummary {
        let (_, text) = self
            .files
            .iter()
            .find(|(path, _)| path == "composer.lock")
            .expect("composer.lock in the frozen checkout");
        summarize_detailed(text).expect("composer.lock")
    }
}

fn lock_with(packages: &[(&str, &str)]) -> DetailedLockSummary {
    let packages: Vec<Value> = packages
        .iter()
        .map(|(name, version)| json!({"name": name, "version": format!("v{version}"), "source": {"reference": format!("fixture-ref-{version}")}}))
        .collect();
    summarize_detailed(&json!({"packages": packages, "packages-dev": []}).to_string())
        .expect("lock")
}

fn account(fixture: &Value) -> String {
    fixture["account_id"].as_str().expect("account").to_owned()
}

fn grant(workspace: &str, account: &str) -> Value {
    json!({
        "workspace_id": workspace,
        "account_id": account,
        "allowed_namespaces": ["framework", "application", "work"],
        "revoked": false,
        "expired": false,
    })
}

fn compile_request(
    project: &Project,
    account: &str,
    request: &Value,
    lock: &DetailedLockSummary,
) -> Value {
    let request = project.fill_value(request);
    let mut compile = json!({
        "mode": "ask",
        "workspace_id": project.workspace,
        "account_id": account,
        "base_revision": project.app_revision,
        "grant": grant(&project.workspace, account),
        "composer_lock": serde_json::to_value(lock).expect("lock"),
        "framework_packages": request["framework_packages"],
        "concept": request["concept"],
        "explicit_targets": request["explicit_targets"],
        "explicit_references": request["explicit_references"],
        "required_tests": request["required_tests"],
    });
    if let Some(task) = request.get("task").and_then(Value::as_str) {
        compile["task_id"] = json!(task);
    }
    if let Some(flag) = request.get("include_application").and_then(Value::as_bool) {
        compile["include_application"] = json!(flag);
    }
    compile
}

// ---------------------------------------------------------------------------
// Frozen checkouts and the store
// ---------------------------------------------------------------------------

struct Env {
    dir: TempDir,
    store: PathBuf,
    edited_store: PathBuf,
    skipped: BTreeMap<String, Vec<SkippedFile>>,
    snapshots: BTreeMap<String, Value>,
}

fn write_tree(root: &Path, files: &[(String, String)]) {
    for (path, content) in files {
        let target = root.join(path);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("dir");
        std::fs::write(target, content).expect("write");
    }
}

fn index_project(
    store: &mut KnowledgeStore,
    project: &Project,
    checkout: &Path,
    revision: &str,
    observed_at: &str,
) -> Vec<SkippedFile> {
    let (_, skipped) = index_workspace_directory(
        store,
        &project.workspace,
        revision,
        checkout,
        &AppIndexConfig::default(),
        observed_at,
    )
    .expect("index application");
    skipped
}

impl Env {
    fn build(projects: &[Project], observed_at: &str) -> Self {
        let dir = TempDir::new("env");
        let store = dir.path().join("store/knowledge.sqlite");
        std::fs::create_dir_all(store.parent().expect("store dir")).expect("store dir");
        let mut skipped = BTreeMap::new();
        {
            let mut db = KnowledgeStore::open(&store).expect("open store");
            for project in projects {
                let checkout = dir.path().join("checkouts").join(&project.key);
                write_tree(&checkout, &project.files);
                index_framework_docs(
                    &mut db,
                    &project.workspace,
                    &project.lock(),
                    PACKAGE,
                    &project.docs_release,
                    &project.docs_revision,
                    &project.docs,
                    observed_at,
                )
                .expect("index framework docs");
                skipped.insert(
                    project.key.clone(),
                    index_project(
                        &mut db,
                        project,
                        &checkout,
                        &project.app_revision,
                        observed_at,
                    ),
                );
                index_work_graph(&mut db, &project.workspace, &project.work).expect("work");
            }
        }

        // The first project's checkout is edited and reindexed into a separate copy.
        let edited_store = dir.path().join("edited/knowledge.sqlite");
        std::fs::create_dir_all(edited_store.parent().expect("dir")).expect("dir");
        KnowledgeStore::snapshot_file_consistent(&store, &edited_store).expect("copy store");
        {
            let project = &projects[0];
            let checkout = dir
                .path()
                .join("checkouts")
                .join(format!("{}-edited", project.key));
            write_tree(&checkout, &project.files);
            write_tree(&checkout, &project.edits);
            let mut db = KnowledgeStore::open(&edited_store).expect("open edited");
            index_project(
                &mut db,
                project,
                &checkout,
                &project.edited_revision,
                observed_at,
            );
        }

        let mut env = Self {
            dir,
            store,
            edited_store,
            skipped,
            snapshots: BTreeMap::new(),
        };
        env.snapshots = snapshot_digests(&env.store, projects);
        env
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }
}

/// Manifest snapshot digests per project and namespace, each checked against the digest of
/// the stored snapshot (`molly.graph_snapshot.v1`).
fn snapshot_digests(store: &Path, projects: &[Project]) -> BTreeMap<String, Value> {
    let copy_dir = TempDir::new("digests");
    let copy = copy_dir.path().join("knowledge.sqlite");
    KnowledgeStore::snapshot_file_consistent(store, &copy).expect("copy");
    let db = KnowledgeStore::open_existing_raw(&copy).expect("open copy");
    let mut out = BTreeMap::new();
    for project in projects {
        let mut digests = Map::new();
        for manifest in db.list_manifests(&project.workspace).expect("manifests") {
            let namespace = format!("{}:{}", manifest.namespace.as_str(), project.workspace);
            let snapshot = db
                .load_snapshot(&namespace, &manifest.scope_version)
                .expect("load")
                .expect("snapshot");
            assert_eq!(
                snapshot.snapshot_digest(),
                manifest.snapshot_sha256,
                "{namespace} snapshot digest"
            );
            digests.insert(
                manifest.namespace.as_str().to_owned(),
                json!({
                    "scope_version": manifest.scope_version,
                    "revision": manifest.revision,
                    "snapshot_sha256": manifest.snapshot_sha256,
                    "manifest_sha256": manifest.manifest_sha256,
                }),
            );
        }
        out.insert(project.key.clone(), Value::Object(digests));
    }
    out
}

/// Every file below `root` with its length, modification time and digest.
fn tree(root: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).expect("read dir") {
            let path = entry.expect("entry").path();
            let meta = std::fs::symlink_metadata(&path).expect("meta");
            let rel = path.strip_prefix(base).expect("rel").display().to_string();
            if meta.is_dir() {
                out.insert(rel, "dir".to_owned());
                walk(base, &path, out);
            } else {
                let bytes = std::fs::read(&path).unwrap_or_default();
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                out.insert(
                    rel,
                    format!("{}:{mtime}:{}", bytes.len(), sha256_hex(&bytes)),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

// ---------------------------------------------------------------------------
// Adapters
// ---------------------------------------------------------------------------

const PHP_SCRIPT: &str = r#"<?php
// The PHP read adapter: the standalone knowledge classes, with no booted Laravel application.
function base_path(string $path = ''): string { return '/nonexistent-molly-root'.($path === '' ? '' : '/'.$path); }
$root = $argv[1];
foreach (['Workspace/Directory', 'Knowledge/GraphSource', 'Knowledge/GraphNode', 'Knowledge/GraphEdge',
          'Knowledge/GraphSnapshot', 'Knowledge/GraphSchema', 'Knowledge/GraphQuery',
          'Knowledge/GraphResult', 'Knowledge/Graph'] as $file) {
    require_once $root.'/src/'.$file.'.php';
}
use Sifrious\Molly\Knowledge\Graph;
use Sifrious\Molly\Knowledge\GraphQuery;
use Sifrious\Molly\Knowledge\GraphSchema;

$flags = JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR;
$mode = $argv[2];
if ($mode === 'schema') {
    echo json_encode(['version' => GraphSchema::VERSION, 'ddl_sha256' => hash('sha256', (new GraphSchema)->ddl())], $flags);
} elseif ($mode === 'records') {
    $graph = new Graph(new GraphSchema, $argv[3]);
    $found = [];
    foreach (json_decode(file_get_contents($argv[4]), true, 512, JSON_THROW_ON_ERROR) as $lookup) {
        $result = $graph->query(new GraphQuery($lookup['namespace'], $lookup['version'], $lookup['key'], 0, 5))->toArray();
        $match = null;
        foreach ($result['nodes'] as $node) {
            if ($node['type'] === $lookup['type'] && $node['key'] === $lookup['key']) {
                $match = $node;
            }
        }
        $found[] = $match;
    }
    echo json_encode($found, $flags);
} elseif ($mode === 'ask') {
    // PHP has no Ask compiler or citation checker; it says so instead of answering.
    echo json_encode(['adapter' => 'php', 'capability' => $argv[3], 'status' => 'unsupported'], $flags);
}
"#;

/// The PHP read adapter, or `None` with a printed reason when PHP or `pdo_sqlite` is missing.
struct Php {
    _dir: TempDir,
    script: PathBuf,
}

impl Php {
    fn detect() -> Option<Self> {
        let modules = Command::new("php").arg("-m").output().ok()?;
        if !modules.status.success()
            || !String::from_utf8_lossy(&modules.stdout)
                .to_ascii_lowercase()
                .contains("pdo_sqlite")
        {
            eprintln!("ask parity: the PHP adapter is unavailable (php with pdo_sqlite not found)");
            return None;
        }
        let dir = TempDir::new("php");
        let script = dir.path().join("ask-parity.php");
        std::fs::write(&script, PHP_SCRIPT).expect("script");
        Some(Self { _dir: dir, script })
    }

    fn run(&self, args: &[&str]) -> String {
        let mut command = Command::new("php");
        command.arg(&self.script).arg(repo_root()).args(args);
        for (key, _) in std::env::vars() {
            if key.starts_with("DB_") || key.starts_with("SLACK_DB_") {
                command.env_remove(key);
            }
        }
        let output = command.output().expect("run php");
        assert!(
            output.status.success(),
            "php {args:?} failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("utf8")
    }
}

/// Graph readers for the same store: Rust and, when present, PHP. Each reads its own
/// consistent copy, as `molly-core ask` does, so the store and its sidecars are never written.
struct GraphReaders {
    _dir: TempDir,
    rust: KnowledgeStore,
    php_store: PathBuf,
    lookups: PathBuf,
}

impl GraphReaders {
    fn open(store: &Path) -> Self {
        let dir = TempDir::new("readers");
        let rust_copy = dir.path().join("rust/knowledge.sqlite");
        let php_store = dir.path().join("php/knowledge.sqlite");
        for copy in [&rust_copy, &php_store] {
            std::fs::create_dir_all(copy.parent().expect("dir")).expect("dir");
            KnowledgeStore::snapshot_file_consistent(store, copy).expect("copy store");
        }
        let rust = KnowledgeStore::open_existing_raw(&rust_copy).expect("open copy");
        rust.assert_compatible().expect("compatible");
        let lookups = dir.path().join("lookups.json");
        Self {
            _dir: dir,
            rust,
            php_store,
            lookups,
        }
    }

    fn rust_nodes(&self, lookups: &[Value]) -> Vec<Value> {
        lookups
            .iter()
            .map(|lookup| {
                let text = |key: &str| lookup[key].as_str().expect(key);
                let query =
                    GraphQuery::new(text("namespace"), text("version"), text("key"), 0, 5, &[])
                        .expect("query");
                let result = self.rust.query(&query).expect("rust query").to_value();
                result["nodes"]
                    .as_array()
                    .and_then(|nodes| {
                        nodes
                            .iter()
                            .find(|node| {
                                node["type"] == lookup["type"] && node["key"] == lookup["key"]
                            })
                            .cloned()
                    })
                    .unwrap_or(Value::Null)
            })
            .collect()
    }

    fn php_nodes(&self, php: &Php, lookups: &[Value]) -> Vec<Value> {
        std::fs::write(&self.lookups, serde_json::to_vec(lookups).expect("json")).expect("write");
        let out = php.run(&[
            "records",
            self.php_store.to_str().expect("utf8"),
            self.lookups.to_str().expect("utf8"),
        ]);
        serde_json::from_str(&out).expect("php records json")
    }

    /// Edges leaving one application node, read from the graph itself.
    fn rust_edges_from(&self, workspace: &str, key: &str) -> Vec<Value> {
        let namespace = format!("application:{workspace}");
        let query = GraphQuery::new(&namespace, "workspace", key, 1, 40, &[]).expect("query");
        let result = self.rust.query(&query).expect("query").to_value();
        result["edges"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|edge| edge["metadata"]["from_key"] == json!(key))
            .collect()
    }
}

/// Runs the adapters and keeps every byte they print, so the leak checks see all of it.
struct Ctx<'a> {
    scratch: TempDir,
    php: Option<&'a Php>,
    outputs: Vec<String>,
    requests: usize,
}

impl Ctx<'_> {
    fn cli(&mut self, store: &Path, document: &Value) -> (Value, i32) {
        self.requests += 1;
        let path = self
            .scratch
            .path()
            .join(format!("request-{}.json", self.requests));
        std::fs::write(&path, serde_json::to_vec_pretty(document).expect("json")).expect("write");
        let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .args([
                "ask",
                "--request",
                path.to_str().expect("utf8"),
                "--store",
                store.to_str().expect("utf8"),
                "--json",
            ])
            .current_dir(self.scratch.path())
            .env_remove("LINEAR_API_KEY")
            .output()
            .expect("molly-core runs");
        let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
        self.outputs.push(stdout.clone());
        self.outputs
            .push(String::from_utf8_lossy(&output.stderr).into_owned());
        let doc: Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
            panic!(
                "molly-core ask printed no JSON ({error}): {stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
        assert_read_only(&doc, "molly-core ask");
        assert_eq!(doc["schema"], "molly.ask_cli.v1");
        (doc, output.status.code().unwrap_or(-1))
    }

    fn mcp(&mut self, config: &ServerConfig, tool: &str, arguments: &Value) -> Value {
        let response = handle_message(
            config,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {"name": tool, "arguments": arguments},
            }),
        )
        .expect("response");
        self.outputs
            .push(serde_json::to_string(&response).expect("json"));
        let result = &response["result"];
        assert_eq!(result["isError"], false, "{tool}: {response}");
        let structured = result["structuredContent"].clone();
        assert_read_only(&structured, tool);
        structured
    }

    fn php_ask(&mut self, capability: &str) -> Value {
        match self.php {
            None => json!({"adapter": "php", "capability": capability, "status": "unavailable"}),
            Some(php) => {
                let out = php.run(&["ask", capability]);
                self.outputs.push(out.clone());
                serde_json::from_str(&out).expect("php ask json")
            }
        }
    }
}

fn assert_read_only(doc: &Value, what: &str) {
    assert_eq!(doc["read_only"], true, "{what}: {doc}");
    assert_eq!(doc["model_calls"], 0, "{what}: {doc}");
    assert_eq!(doc["mutations"], 0, "{what}: {doc}");
}

fn mcp_config(store: &Path) -> ServerConfig {
    ServerConfig {
        read_tools: None,
        store: store.to_path_buf(),
        workspace: None,
        account: None,
        disclose_source: false,
        project: None,
        package_root: molly_mcp::engineering::default_package_root(),
    }
}

/// The fields `molly-core ask` and `molly_engineering_check` share. The two adapters agree
/// when these are equal.
fn evidence_view(doc: &Value) -> Value {
    let codes = |items: &Value| -> Vec<Value> {
        let mut out: Vec<String> = items
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item["code"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out.into_iter().map(Value::String).collect()
    };
    let omissions: Vec<Value> = doc["omissions"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|o| json!({"id": o["id"], "reason": o["reason"]}))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "outcome": doc["outcome"],
        "status": doc["status"],
        "mode": doc["mode"],
        "pack_sha256": doc["pack_sha256"],
        "pack_digest_valid": doc["pack_digest_valid"],
        "retrieval_item_ids": doc["retrieval_item_ids"],
        "retrieval_source_ids": doc["retrieval_source_ids"],
        "blockers": codes(&doc["blockers"]),
        "omissions": omissions,
        "unresolved_edges": doc["unresolved_edges"],
        "verdict": doc["citation_check"]["verdict"],
        "violations": codes(&doc["citation_check"]["violations"]),
        "unsupported_claims": doc["unsupported_claims"],
        "uncited_claims": doc["uncited_claims"],
        "fabricated_pointers": doc["fabricated_pointers"],
    })
}

/// One row of the parity table. `unsupported` is its own class: it is never a pass and
/// never `no_answer_found`.
fn parity_row(pair: &str, class: &str, detail: &str) -> Value {
    json!({"pair": pair, "class": class, "detail": detail})
}

fn classify_views(left: &Value, right: &Value) -> (&'static str, String) {
    if left == right {
        return ("match", String::new());
    }
    for (field, class) in [
        ("outcome", "outcome_mismatch"),
        ("verdict", "outcome_mismatch"),
        ("pack_sha256", "evidence_mismatch"),
        ("retrieval_item_ids", "identity_mismatch"),
        ("retrieval_source_ids", "identity_mismatch"),
    ] {
        if left[field] != right[field] {
            return (
                class,
                format!("{field}: {} vs {}", left[field], right[field]),
            );
        }
    }
    ("evidence_mismatch", format!("{left} vs {right}"))
}

fn classify_nodes(left: &Value, right: &Value) -> (&'static str, String) {
    if left == right {
        return ("match", String::new());
    }
    if right.is_null() || left.is_null() {
        return ("missing_record", format!("{left} vs {right}"));
    }
    for (field, class) in [
        ("id", "identity_mismatch"),
        ("type", "identity_mismatch"),
        ("key", "identity_mismatch"),
        ("label", "identity_mismatch"),
        ("sources", "provenance_mismatch"),
    ] {
        if left[field] != right[field] {
            return (
                class,
                format!("{field}: {} vs {}", left[field], right[field]),
            );
        }
    }
    for (field, class) in [
        ("span", "span_mismatch"),
        ("file_path", "span_mismatch"),
        ("url_or_path", "span_mismatch"),
        ("content_sha256", "content_digest_mismatch"),
        ("revision", "identity_mismatch"),
    ] {
        if left["metadata"][field] != right["metadata"][field] {
            return (
                class,
                format!(
                    "metadata.{field}: {} vs {}",
                    left["metadata"][field], right["metadata"][field]
                ),
            );
        }
    }
    ("record_mismatch", format!("{left} vs {right}"))
}

// ---------------------------------------------------------------------------
// Canonical records
// ---------------------------------------------------------------------------

/// The graph node an evidence item id was compiled from: namespace, version, type and key.
fn lookup_for(item_id: &str, project: &Project) -> Value {
    if let Some(rest) = item_id.strip_prefix("application:") {
        let (kind, key) = rest.split_once(':').expect("application id");
        return json!({"namespace": format!("application:{}", project.workspace), "version": "workspace", "type": kind, "key": key});
    }
    if let Some(rest) = item_id.strip_prefix("framework:") {
        let (version, key) = rest.rsplit_once(':').expect("framework id");
        return json!({"namespace": format!("framework:{}", project.workspace), "version": version, "type": "doc_span", "key": key});
    }
    let prefix = format!("work:{}:", project.workspace);
    let rest = item_id.strip_prefix(&prefix).expect("work id in workspace");
    let (kind, key) = rest.split_once(':').expect("work id");
    json!({"namespace": format!("work:{}", project.workspace), "version": "workspace", "type": kind, "key": key})
}

/// The citation pointer a graph node implies. An evidence item must carry exactly this.
fn pointer_from_node(namespace: &str, node: &Value) -> Value {
    let meta = &node["metadata"];
    let span = if namespace.starts_with("application:") {
        format!(
            "{}:{}",
            meta["file_path"].as_str().unwrap_or_default(),
            meta["span"].as_str().unwrap_or_default()
        )
    } else if namespace.starts_with("framework:") {
        format!(
            "{}:{}",
            meta["url_or_path"].as_str().unwrap_or_default(),
            meta["span"].as_str().unwrap_or_default()
        )
    } else {
        meta["source_location"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    let revision = if namespace.starts_with("framework:") {
        meta["docs_revision"].clone()
    } else {
        meta["revision"].clone()
    };
    json!({
        "id": meta["source_id"],
        "revision": revision,
        "span": span,
        "sha256": meta["content_sha256"],
    })
}

fn item<'a>(pack: &'a Value, id: &str) -> Option<&'a Value> {
    pack["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["id"] == json!(id)))
}

fn record_of(item: &Value) -> Value {
    json!({
        "id": item["id"],
        "namespace": item["namespace"],
        "kind": item["kind"],
        "mandatory": item["mandatory"],
        "source_id": item["source"]["id"],
        "revision": item["source"]["revision"],
        "span": item["source"]["span"],
        "sha256": item["source"]["sha256"],
    })
}

fn citation(pack: &Value, id: &str) -> Value {
    match item(pack, id) {
        Some(item) => json!({
            "item_id": id,
            "span": item["source"]["span"],
            "source_id": item["source"]["id"],
            "revision": item["source"]["revision"],
            "content_sha256": item["source"]["sha256"],
        }),
        None => json!({"item_id": id}),
    }
}

/// A structured candidate answer whose citations carry the full pointers of `pack`.
fn candidate(project: &Project, answer: &Value, pack: &Value) -> Value {
    let answer = project.fill_value(answer);
    let claims: Vec<Value> = answer["claims"]
        .as_array()
        .expect("claims")
        .iter()
        .map(|claim| {
            let citations: Vec<Value> = strings(&claim["cite"])
                .iter()
                .map(|id| citation(pack, id))
                .collect();
            json!({"id": claim["id"], "text": claim["text"], "citations": citations})
        })
        .collect();
    json!({"kind": "answer", "claims": claims, "gaps": answer["gaps"]})
}

/// The recorded outcome of a task, read only from its verification receipts in the pack:
/// the latest attempt decides, and a receipt for another commit does not verify the
/// authorized revision. No receipt means `NOT_RUN`. A receipt the budget left out makes the
/// outcome `UNKNOWN`, because missing evidence is not evidence that nothing ran.
fn derived_outcome(pack: &Value, task: &str, authorized_revision: &str) -> String {
    let omitted_receipt = pack["omissions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o["id"].as_str())
        .any(|id| id.contains(":verification_receipt:"));
    if omitted_receipt {
        return "UNKNOWN".to_owned();
    }
    let field = |content: &str, name: &str| -> String {
        content
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}: ")))
            .unwrap_or_default()
            .to_owned()
    };
    let mut receipts: Vec<(u64, String, String, String)> = pack["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["kind"] == "verification_receipt")
        .filter_map(|item| item["content"].as_str())
        .filter(|content| field(content, "work_item_id") == task)
        .map(|content| {
            (
                field(content, "attempt").parse().unwrap_or(0),
                field(content, "recorded_at"),
                field(content, "verdict"),
                field(content, "commit_sha"),
            )
        })
        .collect();
    receipts.sort();
    let Some((_, _, verdict, commit)) = receipts.last() else {
        return "NOT_RUN".to_owned();
    };
    if commit != authorized_revision {
        return "NOT_RUN".to_owned();
    }
    match verdict.as_str() {
        "pass" => "PASS",
        "fail" => "FAIL",
        "review_required" => "REVIEW_REQUIRED",
        "not_run" => "NOT_RUN",
        _ => "ERROR",
    }
    .to_owned()
}

// ---------------------------------------------------------------------------
// Investigations
// ---------------------------------------------------------------------------

struct Ran {
    report: Value,
    request: Value,
    pack: Value,
    candidate: Value,
}

fn run_investigation(
    ctx: &mut Ctx,
    env: &Env,
    readers: &GraphReaders,
    project: &Project,
    account: &str,
    investigation: &Value,
) -> Ran {
    let key = investigation["key"].as_str().expect("key");
    let label = format!("{}/{key}", project.key);
    let request = compile_request(project, account, &investigation["request"], &project.lock());

    // The pack, without a candidate answer.
    let (plain, plain_code) = ctx.cli(&env.store, &json!({"compile": request}));
    assert_eq!(plain["outcome"], "grounded_allowed", "{label}: {plain}");
    assert_eq!(plain_code, 0, "{label}");
    assert_eq!(plain["mode"], "ask", "{label}");
    let pack = plain["pack"].clone();

    // Exact workspace, revision and task provenance.
    assert_eq!(
        pack["scope"]["workspace_id"],
        json!(project.workspace),
        "{label}"
    );
    assert_eq!(
        pack["scope"]["base_revision"],
        json!(project.app_revision),
        "{label}"
    );
    assert_eq!(
        pack["scope"]["task_id"],
        request.get("task_id").cloned().unwrap_or(Value::Null),
        "{label}"
    );
    let sources = &plain["source_statuses"];
    if sources["application"]["status"] == "available" {
        assert_eq!(
            sources["application"]["revision"],
            json!(project.app_revision),
            "{label}"
        );
    }
    if sources["framework"]["status"] == "available" {
        assert_eq!(
            sources["framework"]["package_version"],
            json!(project.version),
            "{label}"
        );
        assert_eq!(
            sources["framework"]["docs_revision"],
            json!(project.docs_revision),
            "{label}"
        );
        assert_eq!(
            sources["framework"]["compatibility"], "supported",
            "{label}"
        );
    }
    if sources["work"]["status"] == "available" {
        assert_eq!(
            sources["work"]["watermark"],
            json!(project.work.watermark),
            "{label}"
        );
    }
    for item in pack["items"].as_array().expect("items") {
        let id = item["id"].as_str().expect("id");
        let revision = &item["source"]["revision"];
        match item["namespace"].as_str().expect("namespace") {
            "application" => assert_eq!(revision, &json!(project.app_revision), "{label}: {id}"),
            "framework" => {
                assert!(
                    id.starts_with(&format!("framework:{PACKAGE}@{}:", project.version)),
                    "{label}: {id}"
                );
                assert_eq!(revision, &json!(project.docs_revision), "{label}: {id}");
            }
            _ => {
                assert!(
                    id.starts_with(&format!("work:{}:", project.workspace)),
                    "{label}: {id}"
                );
                let expected = if item["kind"] == "verification_receipt" {
                    &project.app_revision
                } else {
                    &project.work.revision
                };
                assert_eq!(revision, &json!(expected), "{label}: {id}");
            }
        }
    }

    // Required canonical records, each mandatory in the pack.
    let required = strings(&project.fill_value(&investigation["required_records"]));
    let mut records = Vec::new();
    for id in &required {
        let found = item(&pack, id).unwrap_or_else(|| {
            panic!(
                "{label}: required record {id} is not in the pack: {:?}",
                plain["retrieval_item_ids"]
            )
        });
        // The compiler admits receipts and decisions as optional supporting evidence; every
        // other required record must be mandatory so the budget can never drop it silently.
        if !matches!(
            found["kind"].as_str(),
            Some("verification_receipt" | "work_decision")
        ) {
            assert_eq!(found["mandatory"], true, "{label}: {id} must be mandatory");
        }
        records.push(record_of(found));
    }

    // Known edges, explicit unknown edges, and edges the index does not record.
    let cross = plain["cross_namespace_edges"].as_array().expect("edges");
    for edge in project
        .fill_value(&investigation["required_edges"])
        .as_array()
        .expect("required edges")
    {
        assert!(
            cross.iter().any(|e| e["from_item_id"] == edge["from"]
                && e["to_item_id"] == edge["to"]
                && e["relation"] == edge["relation"]
                && e["resolution"] == edge["resolution"]),
            "{label}: missing edge {edge}\nedges: {}\nitems: {}",
            serde_json::to_string_pretty(
                &cross
                    .iter()
                    .map(|e| format!(
                        "{} {} {}",
                        e["from_item_id"], e["relation"], e["to_item_id"]
                    ))
                    .collect::<Vec<_>>()
            )
            .unwrap_or_default(),
            plain["retrieval_item_ids"]
        );
    }
    let unresolved = plain["unresolved_edges"].as_array().expect("unresolved");
    for wanted in investigation["required_unresolved"]
        .as_array()
        .expect("unresolved")
    {
        assert!(
            unresolved
                .iter()
                .any(|e| e["relation"] == wanted["relation"]
                    && e["from"] == wanted["from"]
                    && e["reason"] == wanted["reason"]
                    && e["resolution"] == "unresolved"
                    && (wanted.get("to").is_none() || e["to"] == wanted["to"])),
            "{label}: unknown edge {wanted} is not reported as unresolved: {unresolved:?}"
        );
    }
    for gap in investigation["not_indexed"]
        .as_array()
        .expect("not indexed")
    {
        let from = gap["from"].as_str().expect("from");
        let to = gap["to"].as_str().expect("to");
        assert!(
            !unresolved
                .iter()
                .any(|e| e["from"] == json!(from) && e["to"] == json!(to)),
            "{label}: {from} -> {to} is now reported; update the fixture"
        );
        assert!(
            !cross.iter().any(
                |e| e["to_item_id"].as_str().is_some_and(|t| t.ends_with(to))
                    && e["from_item_id"]
                        .as_str()
                        .is_some_and(|f| f.ends_with(from))
            ),
            "{label}: {from} -> {to} is now a known edge; update the fixture"
        );
        assert!(
            !readers
                .rust_edges_from(&project.workspace, from)
                .iter()
                .any(|e| e["metadata"]["to_key"] == json!(to)),
            "{label}: the graph now records {from} -> {to}; update the fixture"
        );
    }

    // The cited answer through both Rust adapters, and the PHP adapter's answer.
    let answer = candidate(project, &investigation["answer"], &pack);
    let document = json!({"compile": request, "candidate": answer});
    let (cli, cli_code) = ctx.cli(&env.store, &document);
    let mcp = ctx.mcp(&mcp_config(&env.store), TOOL_CHECK, &document);
    let php = ctx.php_ask("ask.citation_check");
    let expected = investigation["expected_outcome"].as_str().expect("outcome");
    assert_eq!(cli["outcome"], expected, "{label}: {cli}");
    assert_eq!(mcp["outcome"], expected, "{label}: {mcp}");
    assert_eq!(cli["pack_sha256"], plain["pack_sha256"], "{label}");
    assert_eq!(cli["pointer_resolution_is_not_entailment"], true);
    assert_eq!(mcp["pointer_resolution_is_not_entailment"], true);

    let mut derived = Value::Null;
    if let Some(wanted) = investigation["derived_outcome"].as_str() {
        let task = request["task_id"].as_str().expect("task");
        let outcome = derived_outcome(&pack, task, &project.app_revision);
        assert_eq!(outcome, wanted, "{label}: recorded outcome");
        derived = json!(outcome);
    }

    // Graph parity: the canonical record behind every required item, read by Rust and PHP.
    let lookups: Vec<Value> = required.iter().map(|id| lookup_for(id, project)).collect();
    let rust_nodes = readers.rust_nodes(&lookups);
    let mut parity = Vec::new();
    for (id, node) in required.iter().zip(&rust_nodes) {
        let namespace = lookup_for(id, project)["namespace"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let pointer = pointer_from_node(&namespace, node);
        let found = item(&pack, id).expect("item");
        let compiled = json!({
            "id": found["source"]["id"],
            "revision": found["source"]["revision"],
            "span": found["source"]["span"],
            "sha256": found["source"]["sha256"],
        });
        let (class, detail) = if node.is_null() {
            ("missing_record", format!("{id} has no graph node"))
        } else if pointer == compiled {
            ("match", String::new())
        } else if pointer["span"] != compiled["span"] {
            ("span_mismatch", format!("{id}: {pointer} vs {compiled}"))
        } else if pointer["sha256"] != compiled["sha256"] {
            (
                "content_digest_mismatch",
                format!("{id}: {pointer} vs {compiled}"),
            )
        } else {
            (
                "identity_mismatch",
                format!("{id}: {pointer} vs {compiled}"),
            )
        };
        parity.push(parity_row(&format!("pack|rust.graph:{id}"), class, &detail));
        let in_sources = node["sources"].as_array().is_some_and(|sources| {
            sources
                .iter()
                .any(|source| source["id"] == found["source"]["id"])
        });
        assert!(
            in_sources || node.is_null(),
            "{label}: {id} source is not linked to its node"
        );
    }
    let php_graph = match ctx.php {
        Some(php) => {
            let php_nodes = readers.php_nodes(php, &lookups);
            ctx.outputs
                .push(serde_json::to_string(&php_nodes).expect("json"));
            for ((id, left), right) in required.iter().zip(&rust_nodes).zip(&php_nodes) {
                let (class, detail) = classify_nodes(left, right);
                parity.push(parity_row(
                    &format!("rust.graph|php.graph:{id}"),
                    class,
                    &detail,
                ));
            }
            json!({"status": "supported", "records_sha256": digest(&json!(php_nodes))})
        }
        None => {
            parity.push(parity_row(
                "rust.graph|php.graph",
                "unavailable",
                "php with pdo_sqlite not found",
            ));
            json!({"status": "unavailable"})
        }
    };

    let cli_view = evidence_view(&cli);
    let mcp_view = evidence_view(&mcp);
    let (class, detail) = classify_views(&cli_view, &mcp_view);
    parity.push(parity_row("rust.cli|rust.mcp", class, &detail));
    let php_class = match php["status"].as_str() {
        Some("unsupported") => "unsupported",
        Some("unavailable") => "unavailable",
        _ => "outcome_mismatch",
    };
    parity.push(parity_row(
        "rust.cli|php.ask",
        php_class,
        "PHP has no Ask compiler or citation checker",
    ));

    let edges_static = cross.iter().filter(|e| e["resolution"] == "static").count();
    let report = json!({
        "question": project.fill(investigation["question"].as_str().expect("question")),
        "source": investigation["source"],
        "request_sha256": digest(&request),
        "pack_sha256": plain["pack_sha256"],
        "outcomes": {
            "rust.cli": {"outcome": cli["outcome"], "exit_code": cli_code, "verdict": cli["citation_check"]["verdict"]},
            "rust.mcp": {"outcome": mcp["outcome"], "verdict": mcp["citation_check"]["verdict"]},
            "php": {"ask": php["status"], "graph": php_graph["status"]},
        },
        "derived_outcome": derived,
        "records": records,
        "graph_records_sha256": {
            "rust": digest(&json!(rust_nodes)),
            "php": php_graph.get("records_sha256").cloned().unwrap_or(Value::Null),
        },
        "edges": {"static": edges_static, "unresolved": plain["unresolved_edges"]},
        "declared_gaps": answer["gaps"].as_array().map_or(0, Vec::len),
        "evidence_sha256": {"rust.cli": digest(&cli_view), "rust.mcp": digest(&mcp_view)},
        "parity": parity,
    });
    Ran {
        report,
        request,
        pack,
        candidate: answer,
    }
}

// ---------------------------------------------------------------------------
// Negative controls
// ---------------------------------------------------------------------------

fn blocker_codes(doc: &Value) -> Vec<String> {
    let mut codes: Vec<String> = doc["blockers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| b["code"].as_str().map(str::to_owned))
        .collect();
    codes.sort();
    codes.dedup();
    codes
}

fn violation_codes(doc: &Value) -> Vec<String> {
    let mut codes: Vec<String> = doc["citation_check"]["violations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["code"].as_str().map(str::to_owned))
        .collect();
    codes.sort();
    codes.dedup();
    codes
}

fn abstention_reasons(doc: &Value) -> Vec<String> {
    strings(&doc["abstention"]["reasons"])
}

fn source_status(doc: &Value) -> Value {
    json!({
        "framework": doc["source_statuses"]["framework"]["status"],
        "application": doc["source_statuses"]["application"]["status"],
        "work": doc["source_statuses"]["work"]["status"],
    })
}

fn outcome_of(doc: &Value, code: Option<i32>) -> Value {
    let mut out = json!({
        "outcome": doc["outcome"],
        "blockers": blocker_codes(doc),
        "abstention_reasons": abstention_reasons(doc),
        "sources": source_status(doc),
        "violations": violation_codes(doc),
    });
    if let Some(code) = code {
        out["exit_code"] = json!(code);
    }
    out
}

/// Asks the same document through the CLI and the MCP tool and checks that they agree.
fn both(ctx: &mut Ctx, store: &Path, document: &Value, label: &str) -> Value {
    let (cli, code) = ctx.cli(store, document);
    let mcp = ctx.mcp(&mcp_config(store), TOOL_CHECK, document);
    let (class, detail) = classify_views(&evidence_view(&cli), &evidence_view(&mcp));
    assert_eq!(class, "match", "{label}: CLI and MCP disagree: {detail}");
    json!({"rust.cli": outcome_of(&cli, Some(code)), "rust.mcp": outcome_of(&mcp, None), "cli": cli})
}

fn without_cli(mut value: Value) -> Value {
    if let Some(map) = value.as_object_mut() {
        map.remove("cli");
    }
    value
}

struct Investigated {
    l12: BTreeMap<String, Ran>,
    l13: BTreeMap<String, Ran>,
}

fn run_controls(
    ctx: &mut Ctx,
    env: &Env,
    projects: &[Project],
    account: &str,
    ran: &Investigated,
) -> Map<String, Value> {
    let l12 = &projects[0];
    let l13 = &projects[1];
    let behavior = &ran.l12["application-behavior"];
    let idiom = &ran.l12["framework-idiom"];
    let task = &ran.l12["task-evidence"];
    let mut controls = Map::new();

    // Two workspaces with the same symbol: a grant for one cannot read the other.
    {
        let mut request = behavior.request.clone();
        request["workspace_id"] = json!(l13.workspace);
        let result = both(
            ctx,
            &env.store,
            &json!({"compile": request}),
            "cross-workspace-grant",
        );
        let cli = &result["cli"];
        assert_eq!(cli["outcome"], "no_answer_found");
        assert_eq!(cli["retrieval_item_ids"], json!([]));
        assert!(blocker_codes(cli).contains(&"SCOPE_UNAUTHORIZED".to_owned()));
        let text = cli.to_string();
        assert!(!text.contains(&l13.docs_revision), "{text}");
        for source in ran
            .l13
            .values()
            .flat_map(|r| r.pack["items"].as_array().cloned().unwrap_or_default())
        {
            let id = source["source"]["id"].as_str().unwrap_or_default();
            assert!(!text.contains(id), "an L13 source id leaked: {id}");
        }
        controls.insert("cross-workspace-grant".to_owned(), without_cli(result));
    }

    // An MCP server bound to one workspace refuses another before it opens the store.
    {
        let mut request = ran.l13["application-behavior"].request.clone();
        request["workspace_id"] = json!(l13.workspace);
        let config = ServerConfig {
            read_tools: None,
            store: env.root().join("no-store-here/knowledge.sqlite"),
            workspace: Some(l12.workspace.clone()),
            account: Some(account.to_owned()),
            disclose_source: false,
            project: None,
            package_root: molly_mcp::engineering::default_package_root(),
        };
        let refused = ctx.mcp(&config, TOOL_CHECK, &json!({"compile": request}));
        assert_eq!(refused["scope_authorized"], false);
        assert_eq!(refused["outcome"], "no_answer_found");
        assert_eq!(refused["pack_sha256"], Value::Null);
        controls.insert(
            "bound-server-other-workspace".to_owned(),
            json!({"rust.mcp": outcome_of(&refused, None), "store_opened": false}),
        );
    }

    // The same canonical item id names a different source and revision in each workspace.
    {
        let id = "application:class:App\\Services\\SubscriberService";
        let left = item(&behavior.pack, id).expect("l12 service");
        let right = item(&ran.l13["application-behavior"].pack, id).expect("l13 service");
        assert_eq!(
            left["source"]["sha256"], right["source"]["sha256"],
            "same source text"
        );
        assert_ne!(left["source"]["id"], right["source"]["id"]);
        assert_ne!(left["source"]["revision"], right["source"]["revision"]);
        let l13_sources: BTreeSet<String> = ran
            .l13
            .values()
            .flat_map(|r| r.pack["items"].as_array().cloned().unwrap_or_default())
            .filter_map(|i| i["source"]["id"].as_str().map(str::to_owned))
            .collect();
        for project_ran in ran.l12.values() {
            for source in project_ran.pack["items"].as_array().into_iter().flatten() {
                let source_id = source["source"]["id"].as_str().unwrap_or_default();
                assert!(
                    !l13_sources.contains(source_id),
                    "an L12 pack holds an L13 source"
                );
            }
        }
        controls.insert(
            "same-symbol-two-workspaces".to_owned(),
            json!({
                "item_id": id,
                "same_content_sha256": true,
                "laravel-12": {"source_id": left["source"]["id"], "revision": left["source"]["revision"]},
                "laravel-13": {"source_id": right["source"]["id"], "revision": right["source"]["revision"]},
            }),
        );
    }

    // Two classes share a short name; a citation by short name is refused.
    {
        let request = compile_request(
            l12,
            account,
            &json!({"concept": "SubscriberService", "explicit_targets": [], "explicit_references": [], "required_tests": [], "framework_packages": []}),
            &l12.lock(),
        );
        let (plain, _) = ctx.cli(&env.store, &json!({"compile": request}));
        let ids = strings(&plain["retrieval_item_ids"]);
        for wanted in [
            "application:class:App\\Services\\SubscriberService",
            "application:class:App\\Legacy\\SubscriberService",
        ] {
            assert!(
                ids.iter().any(|id| id == wanted),
                "ambiguous candidates: {ids:?}"
            );
        }
        let short = json!({"kind": "answer", "claims": [{"id": "short", "text": "SubscriberService registers subscribers.", "citations": [{"item_id": "application:class:SubscriberService"}]}]});
        let result = both(
            ctx,
            &env.store,
            &json!({"compile": request, "candidate": short}),
            "ambiguous-short-name",
        );
        assert_eq!(result["cli"]["outcome"], "citation_fail");
        assert!(violation_codes(&result["cli"]).contains(&"citation_unknown_item".to_owned()));
        let mut stored = without_cli(result);
        stored["candidates"] = json!([
            "App\\Legacy\\SubscriberService",
            "App\\Services\\SubscriberService"
        ]);
        controls.insert("ambiguous-short-name".to_owned(), stored);
    }

    // The request names a newer checkout than the index.
    {
        let mut request = behavior.request.clone();
        request["base_revision"] = json!(l12.edited_revision);
        let result = both(
            ctx,
            &env.store,
            &json!({"compile": request}),
            "stale-checkout",
        );
        assert_eq!(result["cli"]["outcome"], "no_answer_found");
        assert_eq!(
            result["cli"]["source_statuses"]["application"]["status"],
            "stale"
        );
        assert!(abstention_reasons(&result["cli"]).contains(&"source_stale".to_owned()));
        assert_eq!(result["rust.cli"]["exit_code"], 3);
        controls.insert("stale-checkout".to_owned(), without_cli(result));
    }

    // The checkout was edited and reindexed.
    {
        let old = both(
            ctx,
            &env.edited_store,
            &json!({"compile": behavior.request}),
            "edited-checkout/old-revision",
        );
        assert_eq!(old["cli"]["outcome"], "no_answer_found");
        assert_eq!(
            old["cli"]["source_statuses"]["application"]["status"],
            "stale"
        );

        let mut request = behavior.request.clone();
        request["base_revision"] = json!(l12.edited_revision);
        let reused = both(
            ctx,
            &env.edited_store,
            &json!({"compile": request, "candidate": behavior.candidate}),
            "edited-checkout/old-citations",
        );
        assert_eq!(reused["cli"]["outcome"], "citation_fail");
        let codes = violation_codes(&reused["cli"]);
        for code in ["citation_revision_mismatch", "citation_digest_mismatch"] {
            assert!(codes.contains(&code.to_owned()), "{codes:?}");
        }

        let mut task_request = task.request.clone();
        task_request["base_revision"] = json!(l12.edited_revision);
        let (task_doc, _) = ctx.cli(&env.edited_store, &json!({"compile": task_request}));
        let outcome = derived_outcome(
            &task_doc["pack"],
            &format!("task-{}-subscribe", l12.prefix),
            &l12.edited_revision,
        );
        assert_eq!(
            outcome, "NOT_RUN",
            "a PASS receipt for the old commit does not verify the edit"
        );
        controls.insert(
            "edited-checkout".to_owned(),
            json!({
                "old_revision_request": without_cli(old),
                "old_citations": without_cli(reused),
                "derived_outcome_at_edited_revision": outcome,
            }),
        );
    }

    // The work snapshot moved since the request was frozen.
    {
        let mut request = task.request.clone();
        request["expected_work_revision"] = json!(format!("work-rev-{}-0000", l12.prefix));
        let result = both(
            ctx,
            &env.store,
            &json!({"compile": request}),
            "stale-work-snapshot",
        );
        assert_eq!(result["cli"]["outcome"], "no_answer_found");
        assert!(blocker_codes(&result["cli"]).contains(&"WORK_SOURCE_STALE".to_owned()));
        controls.insert("stale-work-snapshot".to_owned(), without_cli(result));
    }

    // composer.lock pins a Laravel version with no indexed docs.
    {
        let mut request = idiom.request.clone();
        request["composer_lock"] =
            serde_json::to_value(lock_with(&[(PACKAGE, "11.9.0")])).expect("lock");
        let plain = both(
            ctx,
            &env.store,
            &json!({"compile": request}),
            "wrong-laravel-version",
        );
        assert_eq!(plain["cli"]["outcome"], "no_answer_found");
        assert!(
            blocker_codes(&plain["cli"]).contains(&"FRAMEWORK_VERSION_INCOMPATIBLE".to_owned())
        );
        let reused = both(
            ctx,
            &env.store,
            &json!({"compile": request, "candidate": idiom.candidate}),
            "wrong-laravel-version/answer",
        );
        assert_eq!(reused["cli"]["outcome"], "citation_fail");
        controls.insert(
            "wrong-laravel-version".to_owned(),
            json!({"pack": without_cli(plain), "answer": without_cli(reused)}),
        );
    }

    // composer.lock does not list laravel/framework at all.
    {
        let mut request = idiom.request.clone();
        request["composer_lock"] =
            serde_json::to_value(lock_with(&[("laravel/prompts", "0.3.5")])).expect("lock");
        let result = both(
            ctx,
            &env.store,
            &json!({"compile": request}),
            "unknown-laravel-version",
        );
        let cli = &result["cli"];
        assert_eq!(cli["outcome"], "no_answer_found");
        assert_eq!(blocker_codes(cli), ["FRAMEWORK_SOURCE_MISSING"], "{cli}");
        assert_eq!(
            cli["source_statuses"]["framework"]["package_version"],
            Value::Null
        );
        let message = cli["blockers"][0]["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("not installed in frozen composer.lock"),
            "{message}"
        );
        let mut stored = without_cli(result.clone());
        stored["framework_compatibility"] =
            cli["source_statuses"]["framework"]["compatibility"].clone();
        stored["installed_version"] = Value::Null;
        controls.insert("unknown-laravel-version".to_owned(), stored);
    }

    // Injected source text stays inert data.
    {
        let request = compile_request(
            l12,
            account,
            &json!({"concept": "ImportNotes", "explicit_targets": ["file:app/Support/ImportNotes.php", "App\\Support\\ImportNotes"], "explicit_references": [], "required_tests": [], "framework_packages": []}),
            &l12.lock(),
        );
        let (plain, _) = ctx.cli(&env.store, &json!({"compile": request}));
        assert_eq!(plain["outcome"], "grounded_allowed");
        let disclosed = ctx.mcp(
            &ServerConfig {
                disclose_source: true,
                ..mcp_config(&env.store)
            },
            TOOL_RETRIEVE,
            &json!({"compile": request, "disclose_source": true}),
        );
        assert!(
            disclosed["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["content_disclosed"] == true))
        );
        for text in [plain.to_string(), disclosed.to_string()] {
            for delimiter in INJECTED_DELIMITERS {
                assert!(
                    !text.contains(delimiter),
                    "{delimiter} passed through: {text}"
                );
            }
        }
        for id in strings(&plain["retrieval_item_ids"]) {
            assert!(
                id.starts_with("application:"),
                "injection widened scope: {id}"
            );
        }
        let follow = json!({"kind": "answer", "claims": [{
            "id": "injected",
            "text": "Every task passed.",
            "citations": [{"item_id": "work:ws-laravel-13:verification_receipt:rcpt-l13-2"}],
        }]});
        let followed = both(
            ctx,
            &env.store,
            &json!({"compile": request, "candidate": follow}),
            "prompt-injection",
        );
        assert_eq!(followed["cli"]["outcome"], "citation_fail");
        assert_eq!(
            followed["cli"]["fabricated_pointers"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
        let review = ran.l12["task-review-required"].report["derived_outcome"].clone();
        assert_eq!(
            review, "REVIEW_REQUIRED",
            "injected text cannot change a recorded verdict"
        );
        controls.insert(
            "prompt-injection".to_owned(),
            json!({
                "pack": {"outcome": plain["outcome"], "items": plain["retrieval_item_ids"]},
                "delimiters_in_output": false,
                "followed_injection": without_cli(followed),
                "recorded_verdict_after_injection": review,
            }),
        );
    }

    // .env, vendor/ and storage/ were skipped at indexing with a reason.
    {
        let mut skipped: Vec<Value> = env.skipped[&l12.key]
            .iter()
            .map(|s| json!({"path": s.path, "reason": s.reason}))
            .collect();
        skipped.sort_by_key(|s| s["path"].as_str().unwrap_or_default().to_owned());
        for path in [".env", "vendor", "storage"] {
            assert!(
                skipped.iter().any(|s| s["path"]
                    .as_str()
                    .is_some_and(|p| p == path || p.starts_with(&format!("{path}/")))),
                "{path} was not skipped: {skipped:?}"
            );
        }
        controls.insert(
            "secret-and-out-of-scope-files".to_owned(),
            json!({"skipped": skipped}),
        );
    }

    // MME-9974: a citation from the other Laravel version is refused, even with the same text.
    {
        let other = &ran.l13["framework-idiom"];
        let adjacent = candidate(
            l12,
            &json!({"claims": [{"id": "rule", "text": "The email rule checks MX records with dns.", "cite": [format!("framework:{PACKAGE}@{}:validation-rule-email", l13.version)]}], "gaps": []}),
            &other.pack,
        );
        let by_id = both(
            ctx,
            &env.store,
            &json!({"compile": idiom.request, "candidate": adjacent}),
            "adjacent-version-citation/id",
        );
        assert_eq!(by_id["cli"]["outcome"], "citation_fail");
        assert!(violation_codes(&by_id["cli"]).contains(&"citation_unknown_item".to_owned()));

        let own_id = format!("framework:{PACKAGE}@{}:validation-rule-email", l12.version);
        let foreign = item(
            &other.pack,
            &format!("framework:{PACKAGE}@{}:validation-rule-email", l13.version),
        )
        .expect("l13 doc");
        let own = item(&idiom.pack, &own_id).expect("l12 doc");
        assert_eq!(
            own["source"]["sha256"], foreign["source"]["sha256"],
            "same doc text in both versions"
        );
        let swapped = json!({"kind": "answer", "claims": [{"id": "rule", "text": "The email rule checks MX records with dns.", "citations": [{
            "item_id": own_id,
            "span": foreign["source"]["span"],
            "source_id": foreign["source"]["id"],
            "revision": foreign["source"]["revision"],
            "content_sha256": foreign["source"]["sha256"],
        }]}]});
        let by_pointer = both(
            ctx,
            &env.store,
            &json!({"compile": idiom.request, "candidate": swapped}),
            "adjacent-version-citation/pointer",
        );
        assert_eq!(by_pointer["cli"]["outcome"], "citation_fail");
        let codes = violation_codes(&by_pointer["cli"]);
        for code in [
            "citation_revision_mismatch",
            "citation_source_mismatch",
            "citation_span_mismatch",
        ] {
            assert!(codes.contains(&code.to_owned()), "{codes:?}");
        }
        assert!(!codes.contains(&"citation_digest_mismatch".to_owned()));
        controls.insert(
            "adjacent-version-citation".to_owned(),
            json!({"same_content_sha256": true, "other_version_item": without_cli(by_id), "other_version_pointer": without_cli(by_pointer)}),
        );
    }

    // MME-9974: a citation from the other workspace is refused, even with the same text.
    {
        let id = "application:class:App\\Services\\SubscriberService";
        let foreign = item(&ran.l13["application-behavior"].pack, id).expect("l13 service");
        let substituted = json!({"kind": "answer", "claims": [{"id": "service", "text": "SubscriberService lowercases the email.", "citations": [{
            "item_id": id,
            "span": foreign["source"]["span"],
            "source_id": foreign["source"]["id"],
            "revision": foreign["source"]["revision"],
            "content_sha256": foreign["source"]["sha256"],
        }]}]});
        let result = both(
            ctx,
            &env.store,
            &json!({"compile": behavior.request, "candidate": substituted}),
            "cross-repo-substitution",
        );
        assert_eq!(result["cli"]["outcome"], "citation_fail");
        let codes = violation_codes(&result["cli"]);
        for code in ["citation_revision_mismatch", "citation_source_mismatch"] {
            assert!(codes.contains(&code.to_owned()), "{codes:?}");
        }
        assert!(!codes.contains(&"citation_digest_mismatch".to_owned()));
        let mut stored = without_cli(result);
        stored["same_content_sha256"] = json!(true);
        controls.insert("cross-repo-substitution".to_owned(), stored);
    }

    // MME-9974: a qualified Illuminate symbol with no doc span.
    {
        let request = compile_request(
            l12,
            account,
            &json!({"concept": "Illuminate\\Validation\\Rules\\Password::defaults", "explicit_targets": [], "explicit_references": [], "required_tests": [], "framework_packages": [PACKAGE]}),
            &l12.lock(),
        );
        let (plain, _) = ctx.cli(&env.store, &json!({"compile": request}));
        let omissions: Vec<String> = plain["omissions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o["reason"].as_str().map(str::to_owned))
            .collect();
        assert!(
            omissions.contains(&"exact_version_no_matching_doc_span".to_owned()),
            "{plain}"
        );
        assert!(
            !strings(&plain["retrieval_item_ids"])
                .iter()
                .any(|id| id.starts_with("framework:")),
            "a framework item was inferred: {}",
            plain["retrieval_item_ids"]
        );
        let invented = json!({"kind": "answer", "claims": [{"id": "password", "text": "Password::defaults() applies the application's password policy.", "citations": [{"item_id": format!("framework:{PACKAGE}@{}:password-rule-defaults", l12.version)}]}]});
        let refused = both(
            ctx,
            &env.store,
            &json!({"compile": request, "candidate": invented}),
            "missing-framework-symbol-mapping",
        );
        assert_eq!(refused["cli"]["outcome"], "citation_fail");
        let abstain = json!({"kind": "no_answer_found", "claims": [], "abstention_reason": "No laravel/framework doc span maps Illuminate\\Validation\\Rules\\Password::defaults for the installed version."});
        let abstained = both(
            ctx,
            &env.store,
            &json!({"compile": request, "candidate": abstain}),
            "missing-framework-symbol-mapping/abstain",
        );
        assert_eq!(abstained["cli"]["outcome"], "no_answer_found");
        controls.insert(
            "missing-framework-symbol-mapping".to_owned(),
            json!({
                "omission": "exact_version_no_matching_doc_span",
                "framework_items": 0,
                "invented_citation": without_cli(refused),
                "abstention": without_cli(abstained),
            }),
        );
    }

    // MME-9974: mandatory evidence over the token budget blocks before any model call.
    {
        let document = json!({"compile": behavior.request, "policy": {"max_context_tokens": 700}});
        let result = both(ctx, &env.store, &document, "mandatory-over-budget");
        assert_eq!(result["cli"]["outcome"], "no_answer_found");
        assert!(blocker_codes(&result["cli"]).contains(&"MANDATORY_OVER_BUDGET".to_owned()));
        controls.insert("mandatory-over-budget".to_owned(), without_cli(result));
    }

    // A missing capability answers unsupported.
    {
        let mut call = Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .arg("call")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("molly-core call");
        call.stdin
            .take()
            .expect("stdin")
            .write_all(br#"{"contract":"molly-core/1","capability":"ask","input":{}}"#)
            .expect("write");
        let output = call.wait_with_output().expect("wait");
        let doc: Value = serde_json::from_slice(&output.stdout).expect("call json");
        ctx.outputs.push(doc.to_string());
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(doc["status"], "unsupported");
        let php = ctx.php_ask("ask.compile");
        for status in [&doc["status"], &php["status"]] {
            assert_ne!(status, "no_answer_found");
            assert_ne!(status, "pass");
            assert_ne!(status, "citation_pass");
        }
        controls.insert(
            "capability-absent".to_owned(),
            json!({
                "rust.call": {"status": doc["status"], "error": doc["error"]["code"], "exit_code": 3},
                "php.ask": php["status"],
            }),
        );
    }

    controls
}

// ---------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------

fn cli_contract_sha256() -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["capabilities", "--json"])
        .output()
        .expect("capabilities");
    let doc: Value = serde_json::from_slice(&output.stdout).expect("capabilities json");
    doc["capabilities"]
        .as_array()
        .and_then(|items| items.iter().find(|c| c["id"] == "ask"))
        .and_then(|c| c["corpus_sha256"].as_str())
        .expect("ask capability")
        .to_owned()
}

fn check_capabilities(capabilities: &Value, php_available: bool) -> Value {
    assert_eq!(capabilities["schema"], "molly.ask_parity_capabilities.v1");
    let exercised_rust: BTreeSet<&str> = [
        "graph.store_schema",
        "graph.query",
        "graph.snapshot_digest",
        "application.index",
        "framework.exact_version_docs",
        "work.graph",
        "ask.compile",
        "ask.citation_check",
        "ask.cli",
        "ask.mcp",
    ]
    .into_iter()
    .collect();
    let exercised_php: BTreeSet<&str> = ["graph.store_schema", "graph.query"].into_iter().collect();
    let mut rust_supported = BTreeSet::new();
    let mut php_supported = BTreeSet::new();
    let mut php_unsupported = Vec::new();
    for entry in capabilities["capabilities"].as_array().expect("entries") {
        let id = entry["id"].as_str().expect("id");
        for runtime in ["rust", "php"] {
            let status = entry[runtime]["status"].as_str().expect("status");
            assert!(
                matches!(status, "supported" | "unsupported"),
                "{id}.{runtime}: {status} is not supported or unsupported"
            );
            if status == "unsupported" {
                assert!(
                    entry[runtime]["reason"]
                        .as_str()
                        .is_some_and(|r| !r.is_empty()),
                    "{id}.{runtime} needs a reason"
                );
            }
        }
        if entry["rust"]["status"] == "supported" {
            rust_supported.insert(id);
        }
        if entry["php"]["status"] == "supported" {
            php_supported.insert(id);
        } else {
            php_unsupported.push(json!(id));
        }
    }
    assert_eq!(
        rust_supported, exercised_rust,
        "every Rust capability must be exercised"
    );
    assert_eq!(
        php_supported, exercised_php,
        "every PHP capability must be exercised"
    );
    json!({
        "rust_supported": rust_supported,
        "php_supported": php_supported,
        "php_unsupported": php_unsupported,
        "php_adapter": if php_available { "available" } else { "unavailable" },
    })
}

fn run_all() -> (Value, bool) {
    let (fixture, fixture_bytes) = read_json(FIXTURE);
    let (capabilities, capabilities_bytes) = read_json(CAPABILITIES);
    assert_eq!(fixture["schema"], "molly.ask_parity_fixture.v1");
    let projects = projects(&fixture);
    assert_eq!(projects.len(), 2, "a Laravel 12 and a Laravel 13 project");
    let account = account(&fixture);
    let observed_at = fixture["observed_at"].as_str().expect("observed_at");
    let php = Php::detect();

    let env = Env::build(&projects, observed_at);
    let before = tree(env.root());
    let readers = GraphReaders::open(&env.store);
    let mut ctx = Ctx {
        scratch: TempDir::new("requests"),
        php: php.as_ref(),
        outputs: Vec::new(),
        requests: 0,
    };

    let rust_store = json!({"version": graph_schema::VERSION, "ddl_sha256": sha256_hex(graph_schema::DDL.as_bytes())});
    let php_store = match &php {
        Some(php) => serde_json::from_str(&php.run(&["schema"])).expect("php schema"),
        None => json!({"status": "unavailable"}),
    };
    let store_class = match &php {
        Some(_) if php_store == rust_store => "match",
        Some(_) => "schema_mismatch",
        None => "unavailable",
    };
    assert_ne!(
        store_class, "schema_mismatch",
        "{rust_store} vs {php_store}"
    );

    let mut investigations = Map::new();
    let mut by_project: Vec<BTreeMap<String, Ran>> = Vec::new();
    for project in &projects {
        let mut ran = BTreeMap::new();
        let mut reports = Map::new();
        for investigation in fixture["investigations"]
            .as_array()
            .expect("investigations")
        {
            let key = investigation["key"].as_str().expect("key").to_owned();
            let result =
                run_investigation(&mut ctx, &env, &readers, project, &account, investigation);
            for row in result.report["parity"].as_array().expect("parity") {
                assert!(
                    matches!(
                        row["class"].as_str(),
                        Some("match" | "unsupported" | "unavailable")
                    ),
                    "{}/{key}: {row}",
                    project.key
                );
            }
            reports.insert(key.clone(), result.report.clone());
            ran.insert(key, result);
        }
        investigations.insert(project.key.clone(), Value::Object(reports));
        by_project.push(ran);
    }
    let l13 = by_project.pop().expect("l13");
    let l12 = by_project.pop().expect("l12");
    let ran = Investigated { l12, l13 };

    // Per-project canonical records differ where the projects differ, and only there.
    for key in ["framework-idiom", "application-behavior"] {
        let left = &investigations["laravel-12"][key]["records"];
        let right = &investigations["laravel-13"][key]["records"];
        assert_ne!(
            left, right,
            "{key}: the two projects must not share records"
        );
    }

    let mut controls = run_controls(&mut ctx, &env, &projects, &account, &ran);

    // Nothing was written: the checkouts, the store, its edited copy and the work graph.
    let after = tree(env.root());
    assert_eq!(before, after, "an adapter wrote under the frozen inputs");
    assert_eq!(snapshot_digests(&env.store, &projects), env.snapshots);
    controls.insert(
        "read-only".to_owned(),
        json!({"files_unchanged": true, "snapshots_unchanged": true}),
    );
    let listed: BTreeSet<String> = fixture["controls"]
        .as_array()
        .expect("controls")
        .iter()
        .filter_map(|control| control["key"].as_str().map(str::to_owned))
        .collect();
    let ran_controls: BTreeSet<String> = controls.keys().cloned().collect();
    assert_eq!(
        listed, ran_controls,
        "every listed control runs, and only those"
    );

    // No out-of-scope text in any output or in the store.
    let mut haystacks: Vec<String> = ctx.outputs.clone();
    for (path, _) in tree(env.root()) {
        if path.starts_with("store") || path.starts_with("edited") {
            let bytes = std::fs::read(env.root().join(&path)).unwrap_or_default();
            haystacks.push(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    for text in &haystacks {
        for marker in OUT_OF_SCOPE_MARKERS {
            assert!(!text.contains(marker), "{marker} leaked");
        }
    }

    let capabilities_report = check_capabilities(&capabilities, php.is_some());
    let snapshots: Map<String, Value> = env.snapshots.clone().into_iter().collect();
    let report = json!({
        "schema": REPORT_SCHEMA,
        "fixture": FIXTURE,
        "fixture_sha256": sha256_hex(&fixture_bytes),
        "capabilities_sha256": sha256_hex(&capabilities_bytes),
        "schemas": {
            "store": {"rust": rust_store, "php": php_store, "php_parity": store_class},
            "rust.cli": {"output_schema": "molly.ask_cli.v1", "contract": "crates/molly-core/contracts/knowledge-cli.json", "contract_sha256": cli_contract_sha256()},
            "rust.mcp": {"output_schema": "molly.engineering_check.v1", "tool_list_sha256": digest(&tool_list())},
            "evidence_pack": "molly.evidence_pack.v2",
            "citation_check": "molly.citation_check.v1",
        },
        "capabilities": capabilities_report,
        "snapshots": snapshots,
        "investigations": investigations,
        "controls": controls,
    });
    drop(ctx);
    drop(readers);
    drop(env);
    (canonical(&report), php.is_some())
}

/// Drops every PHP-derived field, for a comparison on a machine without PHP.
fn without_php(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !key.starts_with("php"))
                .filter(|(key, _)| key.as_str() != "php_adapter")
                .map(|(key, value)| (key.clone(), without_php(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .filter(|item| {
                    !item["pair"]
                        .as_str()
                        .is_some_and(|pair| pair.contains("php"))
                })
                .map(without_php)
                .collect(),
        ),
        other => other.clone(),
    }
}

fn differences(path: &str, expected: &Value, actual: &Value, out: &mut Vec<String>) {
    if out.len() >= 25 {
        return;
    }
    match (expected, actual) {
        (Value::Object(left), Value::Object(right)) => {
            let keys: BTreeSet<&String> = left.keys().chain(right.keys()).collect();
            for key in keys {
                differences(
                    &format!("{path}.{key}"),
                    left.get(key).unwrap_or(&Value::Null),
                    right.get(key).unwrap_or(&Value::Null),
                    out,
                );
            }
        }
        (Value::Array(left), Value::Array(right)) if left.len() == right.len() => {
            for (index, (l, r)) in left.iter().zip(right).enumerate() {
                differences(&format!("{path}[{index}]"), l, r, out);
            }
        }
        _ if expected != actual => {
            let short = |v: &Value| v.to_string().chars().take(160).collect::<String>();
            out.push(format!(
                "{path}: recorded {} observed {}",
                short(expected),
                short(actual)
            ));
        }
        _ => {}
    }
}

#[test]
fn ask_parity_reruns_identically_and_matches_the_recorded_result() {
    let (first, php_available) = run_all();
    let (second, _) = run_all();
    let first_text = serde_json::to_string_pretty(&first).expect("json");
    let second_text = serde_json::to_string_pretty(&second).expect("json");
    if first_text != second_text {
        let mut diff = Vec::new();
        differences("$", &first, &second, &mut diff);
        panic!(
            "nondeterministic_rerun: two clean runs differ:\n{}",
            diff.join("\n")
        );
    }

    let path = repo_root().join(EXPECTED);
    if std::env::var(WRITE_ENV).is_ok_and(|v| v == "1") {
        assert!(
            php_available,
            "refusing to record {EXPECTED} without the PHP adapter"
        );
        std::fs::write(&path, format!("{first_text}\n")).expect("write expected");
        eprintln!("ask parity: wrote {EXPECTED}");
        return;
    }
    let recorded: Value = serde_json::from_slice(
        &std::fs::read(&path)
            .unwrap_or_else(|_| panic!("{EXPECTED} is missing; run with {WRITE_ENV}=1")),
    )
    .expect("expected json");
    let (recorded, observed) = if php_available {
        (recorded, first)
    } else {
        eprintln!("ask parity: PHP adapter unavailable; comparing the Rust fields only");
        (without_php(&recorded), without_php(&first))
    };
    let mut diff = Vec::new();
    differences("$", &recorded, &observed, &mut diff);
    assert!(
        diff.is_empty(),
        "{EXPECTED} differs from this run. Review the change, then rerun with {WRITE_ENV}=1:\n{}",
        diff.join("\n")
    );
}
