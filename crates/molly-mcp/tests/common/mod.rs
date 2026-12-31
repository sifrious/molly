//! Shared pieces of the PHP parity tests: a fixture Laravel application, a scripted MCP client
//! for the PHP server (`testbench mcp:start molly`) and the same client for the Rust server.
//!
//! The fixture is a copy of the Testbench skeleton in a temp directory. `APP_BASE_PATH` points
//! PHP's `base_path()` at it, `DB_DATABASE` at a migrated SQLite file inside it, and
//! `MOLLY_KNOWLEDGE_DATABASE` at the knowledge store. The Rust server gets the same paths through
//! `molly_mcp::cli::config_from`, so both servers read the same bytes. Nothing is written into
//! the repository.
#![allow(dead_code)]

pub mod revisions;

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use molly_knowledge::graph_snapshot::GraphSnapshot;
use molly_knowledge::record_ids::{node_id, source_id};
use molly_knowledge::store::KnowledgeStore;
use molly_mcp::cli::config_from;
use molly_mcp::server::serve_streams;
use serde_json::{Value, json};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Environment variables that would send PHP to somebody else's database.
const LEAKED_ENV: [&str; 14] = [
    "DB_CONNECTION",
    "DB_DATABASE",
    "DB_HOST",
    "DB_PASSWORD",
    "DB_PORT",
    "DB_USERNAME",
    "DB_URL",
    "SLACK_DB_CONNECTION",
    "SLACK_DB_DATABASE",
    "SLACK_DB_HOST",
    "SLACK_DB_PASSWORD",
    "SLACK_DB_PORT",
    "SLACK_DB_USERNAME",
    "SLACK_DB_URL",
];

pub struct Fixture {
    /// The temp directory that holds everything below.
    pub root: PathBuf,
    /// PHP's `base_path()` and the Rust `--workspace`.
    pub base: PathBuf,
    pub db: PathBuf,
    pub knowledge: PathBuf,
    pub tuitor: PathBuf,
    /// The Molly checkout.
    pub repo: PathBuf,
    pub task_id: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn repo_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

fn php_available(repo: &Path) -> Result<(), String> {
    if !repo.join("vendor/bin/testbench").is_file() {
        return Err("vendor/bin/testbench is missing; run composer install".to_owned());
    }
    if !repo
        .join("vendor/orchestra/testbench-core/laravel")
        .is_dir()
    {
        return Err("the Testbench skeleton is missing".to_owned());
    }
    match Command::new("php").arg("-v").output() {
        Ok(output) if output.status.success() => Ok(()),
        _ => Err("php is not on PATH".to_owned()),
    }
}

fn copy_dir(from: &Path, to: &Path) {
    let status = Command::new("cp")
        .arg("-R")
        .arg(from)
        .arg(to)
        .status()
        .expect("cp runs");
    assert!(status.success(), "copy {} failed", from.display());
}

pub fn php_command(fixture_env: &[(&str, &Path)], repo: &Path, args: &[&str]) -> Command {
    // Testbench reads $_ENV['APP_BASE_PATH']; ensure E is in variables_order even on PHP builds whose php.ini defaults to GPCS.
    let mut command = Command::new("php");
    command
        .arg("-d")
        .arg("variables_order=EGPCS")
        .arg("vendor/bin/testbench")
        .current_dir(repo)
        .args(args);
    for name in LEAKED_ENV {
        command.env_remove(name);
    }
    // .env.example in the repo root is picked up by Testbench's Commander when it copies a .env
    // into the fixture. That file sets no APP_ENV or APP_DEBUG, so Laravel would default to
    // production mode: MCP would not register and exception messages would be hidden. Set both
    // explicitly so dotenv (which does not override existing vars) leaves them alone.
    command.env("APP_ENV", "testing");
    command.env("APP_DEBUG", "true");
    for (name, value) in fixture_env {
        command.env(name, value);
    }
    command
}

impl Fixture {
    /// Builds the fixture, or returns why the PHP oracle cannot run here.
    pub fn build() -> Result<Fixture, String> {
        let repo = repo_root();
        php_available(&repo)?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "molly-mcp-parity-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let base = root.join("app");
        copy_dir(&repo.join("vendor/orchestra/testbench-core/laravel"), &base);
        // The skeleton may carry a previous run's knowledge database.
        let _ = std::fs::remove_dir_all(base.join(".molly"));
        let db = base.join("database/database.sqlite");
        std::fs::write(&db, b"").map_err(|e| e.to_string())?;
        let knowledge = base.join(".molly/knowledge.sqlite");
        let tuitor = root.join("tuitor/packs");
        std::fs::create_dir_all(&tuitor).map_err(|e| e.to_string())?;

        let fixture = Fixture {
            root,
            base,
            db,
            knowledge,
            tuitor,
            repo,
            task_id: "0f0f0f0f-aaaa-4bbb-8ccc-0123456789ab".to_owned(),
        };
        fixture.write_composer_lock();
        fixture.migrate()?;
        fixture.seed_tasks();
        fixture.seed_knowledge();
        Ok(fixture)
    }

    fn write_composer_lock(&self) {
        let lock = json!({
            "packages": [
                {"name": "laravel/framework", "version": "v13.2.0", "source": {"reference": "abc"}},
                {"name": "livewire/livewire", "version": "v4.0.0"},
            ],
            "packages-dev": [],
        });
        std::fs::write(
            self.base.join("composer.lock"),
            serde_json::to_string_pretty(&lock).unwrap(),
        )
        .expect("composer.lock");
    }

    fn migrate(&self) -> Result<(), String> {
        let env = self.php_env();
        let output = php_command(&env, &self.repo, &["migrate", "--force"])
            .output()
            .map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "testbench migrate failed: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ))
        }
    }

    pub fn php_env(&self) -> Vec<(&'static str, &Path)> {
        vec![
            ("APP_BASE_PATH", self.base.as_path()),
            ("DB_DATABASE", self.db.as_path()),
            ("MOLLY_KNOWLEDGE_DATABASE", self.knowledge.as_path()),
            ("MOLLY_TUITOR_PACKS", self.tuitor.as_path()),
        ]
    }

    fn seed_tasks(&self) {
        let db = rusqlite::Connection::open(&self.db).expect("open app db");
        let other = "1a1a1a1a-aaaa-4bbb-8ccc-0123456789cd";
        for (id, nickname) in [
            (self.task_id.as_str(), Some("alpha")),
            (other, Some("beta")),
        ] {
            db.execute(
                "insert into molly_tasks (id, prompt, workspace, paths, test_path, status, nickname, created_at, updated_at) \
                 values (?1, 'prompt', '/tmp/work', '[]', 'tests/FooTest.php', 'pending', ?2, '2026-12-01 10:00:00', '2026-12-01 10:00:00')",
                rusqlite::params![id, nickname],
            )
            .expect("insert task");
        }
        // thread t-shared moved from alpha to beta; t-alpha stays with alpha.
        for (task, thread, at) in [
            (
                self.task_id.as_str(),
                "T-11111111-1111-4111-8111-111111111111",
                "2026-12-01 10:01:00",
            ),
            (
                self.task_id.as_str(),
                "T-22222222-2222-4222-8222-222222222222",
                "2026-12-01 10:02:00",
            ),
            (
                other,
                "T-22222222-2222-4222-8222-222222222222",
                "2026-12-01 10:03:00",
            ),
        ] {
            db.execute(
                "insert into molly_task_threads (task_id, thread_id, linked_at) values (?1, ?2, ?3)",
                rusqlite::params![task, thread, at],
            )
            .expect("insert thread");
        }
    }

    fn seed_knowledge(&self) {
        let mut store = KnowledgeStore::open(&self.knowledge).expect("knowledge store");
        for (namespace, version, key, label) in [
            ("laravel", "13", "Illuminate\\Queue\\Queue", "Queue"),
            (
                "nativephp",
                "desktop-2",
                "Native\\Desktop\\Window",
                "Window",
            ),
        ] {
            let source = source_id(namespace, version, "documentation", "docs/queues");
            let node = node_id(namespace, version, "class", key);
            let snapshot = GraphSnapshot::new(
                namespace.to_owned(),
                version.to_owned(),
                vec![json!({
                    "namespace": namespace, "version": version, "type": "documentation",
                    "key": "docs/queues", "title": "Queues", "location": "https://example.test/docs/queues",
                    "revision": "abc123", "digest": "d1g3st", "metadata": {"path": "queues.md"},
                })],
                vec![json!({
                    "namespace": namespace, "version": version, "type": "class", "key": key,
                    "label": label, "source_ids": [source], "metadata": {"file": "src/Queue.php"},
                })],
                vec![],
            )
            .expect("snapshot");
            let _ = node;
            store.replace_snapshot(&snapshot).expect("replace snapshot");
        }
    }

    /// The Rust server's configuration for this fixture.
    pub fn rust_args(&self) -> Vec<String> {
        vec![
            "--workspace".into(),
            self.base.to_string_lossy().into_owned(),
            "--database".into(),
            self.db.to_string_lossy().into_owned(),
            "--knowledge".into(),
            self.knowledge.to_string_lossy().into_owned(),
            "--tuitor-packs".into(),
            self.tuitor.to_string_lossy().into_owned(),
            "--package-root".into(),
            self.repo.to_string_lossy().into_owned(),
        ]
    }
}

/// One line per request, as the transport frames them.
pub fn script(requests: &[Value]) -> String {
    let mut text = String::new();
    for request in requests {
        text.push_str(&serde_json::to_string(request).unwrap());
        text.push('\n');
    }
    text
}

/// A request line that is not JSON, or otherwise not built from a `Value`.
pub fn raw(line: &str) -> Value {
    json!({"__raw": line})
}

fn framed(requests: &[Value]) -> String {
    let mut text = String::new();
    for request in requests {
        match request.get("__raw").and_then(Value::as_str) {
            Some(line) => text.push_str(line),
            None => text.push_str(&serde_json::to_string(request).unwrap()),
        }
        text.push('\n');
    }
    text
}

/// Sends every request to the PHP server in one session and returns its output lines.
pub fn php_lines(fixture: &Fixture, requests: &[Value]) -> Vec<String> {
    let env = fixture.php_env();
    let mut command = php_command(&env, &fixture.repo, &["mcp:start", "molly"]);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn php");
    let mut stdin = child.stdin.take().expect("php stdin");
    let input = framed(requests);
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let output = child.wait_with_output().expect("php output");
    let _ = writer.join();
    assert!(
        output.status.success() || !output.stdout.is_empty(),
        "php mcp:start failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Sends every request to the Rust server over the same line framing and returns its output lines.
pub fn rust_lines(fixture: &Fixture, requests: &[Value]) -> Vec<String> {
    let args = fixture.rust_args();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let config = config_from(&refs, |name| std::env::var(name).ok()).expect("config");
    let mut input = Cursor::new(framed(requests).into_bytes());
    let mut output = Vec::new();
    serve_streams(&config, &mut input, &mut output).expect("serve");
    String::from_utf8_lossy(&output)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Compares two JSON values including object key order.
pub fn same_ordered(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|((ka, va), (kb, vb))| ka == kb && same_ordered(va, vb))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_ordered(x, y))
        }
        _ => left == right,
    }
}

/// Runs the requests against both servers and asserts every response line is byte-identical.
/// Returns the Rust lines for further assertions.
pub fn assert_parity(fixture: &Fixture, label: &str, requests: &[Value]) -> Vec<String> {
    let rust = rust_lines(fixture, requests);
    let php: Vec<String> = php_lines(fixture, requests)
        .into_iter()
        .enumerate()
        .map(|(index, line)| only_implemented_tools(&line, rust.get(index).map(String::as_str)))
        .collect();
    let mut failures = Vec::new();
    if php.len() != rust.len() {
        failures.push(format!(
            "{label}: PHP wrote {} lines, Rust wrote {}",
            php.len(),
            rust.len()
        ));
    }
    for (index, (expected, actual)) in php.iter().zip(rust.iter()).enumerate() {
        if expected == actual {
            continue;
        }
        let parsed_same = match (
            serde_json::from_str::<Value>(expected),
            serde_json::from_str::<Value>(actual),
        ) {
            (Ok(a), Ok(b)) => same_ordered(&a, &b),
            _ => false,
        };
        failures.push(format!(
            "{label} line {index} differs (same parsed and ordered: {parsed_same})\n  php : {expected}\n  rust: {actual}"
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    rust
}

pub fn request(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn call(id: i64, tool: &str, arguments: Value) -> Value {
    request(
        id,
        "tools/call",
        json!({"name": tool, "arguments": arguments}),
    )
}

pub fn initialize(id: i64) -> Value {
    request(
        id,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "parity", "version": "1"}}),
    )
}

/// PHP also lists `molly_plan`, `molly_task` and `molly_verify`, which stay on the PHP server.
/// Where both servers answer `tools/list`, drop those three from PHP's answer before comparing.
fn only_implemented_tools(php_line: &str, rust_line: Option<&str>) -> String {
    let (Some(rust_line), Ok(mut php)) = (rust_line, serde_json::from_str::<Value>(php_line))
    else {
        return php_line.to_owned();
    };
    let Ok(rust) = serde_json::from_str::<Value>(rust_line) else {
        return php_line.to_owned();
    };
    let wanted: Vec<String> = match rust["result"]["tools"].as_array() {
        Some(tools) => tools
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect(),
        None => return php_line.to_owned(),
    };
    if let Some(tools) = php["result"]["tools"].as_array_mut() {
        tools.retain(|tool| {
            tool["name"]
                .as_str()
                .is_some_and(|name| wanted.iter().any(|w| w == name))
        });
    }
    molly_mcp::php_json::encode(&php, molly_mcp::php_json::Slashes::Escaped)
}
