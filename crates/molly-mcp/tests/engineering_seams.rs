//! MME-9852 verification for seam guidance on the read-only engineering MCP server: the same
//! `seam_guidance` document as `molly-core ask`, a project fixed by the server operator, source
//! snippets that follow disclosure, and no leakage between two bound projects.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use molly_knowledge::app_index::{AppSourceFile, index_application};
use molly_knowledge::composer_lock::{DetailedLockSummary, summarize_detailed};
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::store::KnowledgeStore;
use serde_json::{Value, json};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "molly-mcp-seams-{label}-{}-{nanos}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir.canonicalize().expect("canonical"))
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

const LOCK: &str = r#"{"packages":[{"name":"laravel/framework","version":"v12.4.1","source":{"reference":"ref-12.4.1"}}],"packages-dev":[]}"#;

const FILES: &[(&str, &str)] = &[
    (
        "app/Http/Controllers/ReadyController.php",
        "<?php\n\nnamespace App\\Http\\Controllers;\n\nclass ReadyController\n{\n    public function __invoke()\n    {\n        return response()->json(['ready' => true]);\n    }\n}\n",
    ),
    (
        "app/Services/ReadinessChecker.php",
        "<?php\n\nnamespace App\\Services;\n\nclass ReadinessChecker\n{\n    public function ready(): bool\n    {\n        return true;\n    }\n}\n",
    ),
    (
        "app/Services/ReadinessCheckerFactory.php",
        "<?php\n\nnamespace App\\Services;\n\nclass ReadinessCheckerFactory\n{\n    public function make(): ReadinessChecker\n    {\n        return new ReadinessChecker();\n    }\n}\n",
    ),
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dir");
    for entry in std::fs::read_dir(from).expect("read") {
        let path = entry.expect("entry").path();
        let target = to.join(path.file_name().expect("name"));
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).expect("copy");
        }
    }
}

/// A project with the fixture application and, when `note` is set, an edited controllers pack.
fn project(label: &str, note: Option<&str>) -> TempDir {
    let dir = TempDir::new(label);
    std::fs::write(dir.path().join("composer.lock"), LOCK).expect("lock");
    for (path, contents) in FILES {
        let target = dir.path().join(path);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("dirs");
        std::fs::write(target, contents).expect("file");
    }
    if let Some(note) = note {
        let pack = dir
            .path()
            .join("resources/molly/seams/laravel-framework/controllers");
        copy_dir(
            &repo().join("resources/seams/packs/laravel-framework/controllers"),
            &pack,
        );
        let instructions = pack.join("instructions.md");
        let mut text = std::fs::read_to_string(&instructions).expect("instructions");
        text.push_str(&format!("\n{note}\n"));
        std::fs::write(instructions, text).expect("write");
    }
    dir
}

fn lock() -> DetailedLockSummary {
    summarize_detailed(LOCK).expect("lock")
}

fn seed(db: &Path, project: &Path) {
    let mut store = KnowledgeStore::open(db).expect("store");
    let entry = |key: &str, content: &str, symbol: &str| FrameworkDocEntry {
        doc_key: key.to_string(),
        title: format!("Laravel 12.x {key}"),
        url_or_path: format!("https://laravel.com/docs/12.x/{key}"),
        span: "L1-L20".to_string(),
        content: content.to_string(),
        license: "MIT".to_string(),
        acquired_at: "2026-12-20T12:00:00Z".to_string(),
        compatible_versions: vec!["12.".to_string()],
        symbols: vec![symbol.to_string()],
    };
    index_framework_docs(
        &mut store,
        "ws-seams",
        &lock(),
        "laravel/framework",
        "12.x",
        "docs-12-r1",
        &[
            entry(
                "container",
                "Illuminate\\Container\\Container builds type-hinted dependencies without a binding.",
                "Illuminate\\Container\\Container",
            ),
            entry(
                "routing",
                "Illuminate\\Routing\\Router maps Route::get to an invokable controller.",
                "Illuminate\\Routing\\Router",
            ),
        ],
        "2026-12-20T12:00:00Z",
    )
    .expect("docs");
    let files: Vec<AppSourceFile> = FILES
        .iter()
        .map(|(path, _)| AppSourceFile {
            path: (*path).to_string(),
            content: std::fs::read_to_string(project.join(path)).expect("file"),
        })
        .collect();
    index_application(
        &mut store,
        "ws-seams",
        "app-rev-1",
        &files,
        "2026-12-20T12:01:00Z",
    )
    .expect("app");
}

fn compile() -> Value {
    json!({
        "mode": "ask",
        "workspace_id": "ws-seams",
        "account_id": "acct-seams",
        "base_revision": "app-rev-1",
        "grant": {
            "workspace_id": "ws-seams",
            "account_id": "acct-seams",
            "allowed_namespaces": ["framework", "application", "work"],
            "revoked": false,
            "expired": false,
        },
        "composer_lock": lock(),
        "framework_packages": ["laravel/framework"],
        "concept": "stateless controller",
        "explicit_references": ["container", "routing"],
        "explicit_targets": FILES.iter().map(|(path, _)| *path).collect::<Vec<_>>(),
        "include_application": true,
    })
}

struct Session {
    responses: Vec<Value>,
    raw: String,
}

fn mcp(cwd: &Path, args: &[&str], calls: &[(u64, &str, Value)]) -> Session {
    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-mcp"))
        .args(args)
        .current_dir(cwd)
        .env_remove("MOLLY_ENGINEERING_DISCLOSE_SOURCE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("molly-mcp starts");
    {
        let mut stdin = child.stdin.take().expect("stdin");
        let init = json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"seams-fixture","version":"1"}}});
        writeln!(stdin, "{init}").expect("write");
        for (id, tool, arguments) in calls {
            let call = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":tool,"arguments":arguments}});
            writeln!(stdin, "{call}").expect("write");
        }
        let list = json!({"jsonrpc":"2.0","id":999,"method":"tools/list"});
        writeln!(stdin, "{list}").expect("write");
    }
    let output = child.wait_with_output().expect("exits");
    let raw = String::from_utf8(output.stdout).expect("utf8");
    let responses = raw
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("json line"))
        .collect();
    Session { responses, raw }
}

impl Session {
    fn response(&self, id: u64) -> &Value {
        self.responses
            .iter()
            .find(|response| response["id"] == json!(id))
            .unwrap_or_else(|| panic!("no response {id}: {}", self.raw))
    }

    fn doc(&self, id: u64) -> Value {
        let response = self.response(id);
        assert_ne!(response["result"]["isError"], true, "{response}");
        response["result"]["structuredContent"].clone()
    }

    fn error_code(&self, id: u64) -> Value {
        let response = self.response(id);
        assert_eq!(response["result"]["isError"], true, "{response}");
        response["result"]["structuredContent"]["error"]["code"].clone()
    }
}

fn core_ask(cwd: &Path, store: &Path, workspace: &Path, request: &Value) -> Output {
    let path = cwd.join("ask.json");
    std::fs::write(&path, serde_json::to_vec(request).expect("json")).expect("write");
    let core = Path::new(env!("CARGO_BIN_EXE_molly-mcp"))
        .parent()
        .expect("bin dir")
        .join("molly-core");
    Command::new(core)
        .args([
            "ask",
            "--request",
            path.to_str().expect("utf8"),
            "--store",
            store.to_str().expect("utf8"),
            "--workspace",
            workspace.to_str().expect("utf8"),
            "--json",
        ])
        .current_dir(cwd)
        .output()
        .expect("molly-core runs (build it with cargo build -p molly-core)")
}

fn pack_digest(doc: &Value) -> String {
    doc["seam_guidance"]["seams"]
        .as_array()
        .expect("seams")
        .iter()
        .find(|seam| seam["source_guide_id"] == "MME-6433")
        .and_then(|seam| seam["pack"]["digest"].as_str())
        .unwrap_or_else(|| panic!("no controllers pack: {doc:#}"))
        .to_owned()
}

#[test]
fn retrieve_and_check_return_the_same_seam_guidance_as_molly_core_ask() {
    let project = project("parity", None);
    let state = TempDir::new("state");
    let db = state.path().join("knowledge.sqlite");
    seed(&db, project.path());
    let arguments = json!({"compile": compile(), "seams": {}});
    let session = mcp(
        state.path(),
        &[
            "--store",
            db.to_str().expect("utf8"),
            "--project",
            project.path().to_str().expect("utf8"),
            "--disclose-source",
        ],
        &[
            (1, "molly_engineering_retrieve", arguments.clone()),
            (2, "molly_engineering_check", arguments.clone()),
        ],
    );
    let retrieved = session.doc(1);
    let checked = session.doc(2);
    let output = core_ask(
        state.path(),
        &db,
        project.path(),
        &json!({"compile": compile(), "seams": {}}),
    );
    let asked: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    let guidance = &retrieved["seam_guidance"];
    assert_eq!(guidance["status"], "ok", "{guidance:#}");
    assert_eq!(guidance, &checked["seam_guidance"]);
    assert_eq!(
        guidance, &asked["seam_guidance"],
        "MCP and molly-core ask must agree"
    );
    assert_eq!(retrieved["pack_sha256"], asked["pack_sha256"]);
    assert_eq!(guidance["writes"], 0);
    assert_eq!(guidance["approvals"], 0);
    assert!(!molly_seams::ask::has_score_field(guidance));
    let factory = guidance["comparisons"]
        .as_array()
        .expect("comparisons")
        .iter()
        .find(|c| c["construction"] == "hand_rolled_factory")
        .unwrap_or_else(|| panic!("{:#}", guidance["comparisons"]));
    assert_eq!(factory["abstraction"]["text"], "new ReadinessChecker(");
    assert_eq!(factory["status"], "compared");

    // The schema advertises seams on retrieve and check only.
    let tools = session.response(999)["result"]["tools"]
        .as_array()
        .expect("tools")
        .clone();
    for tool in tools {
        let has = tool["inputSchema"]["properties"].get("seams").is_some();
        assert_eq!(
            has,
            tool["name"] != "molly_engineering_read_source",
            "{}",
            tool["name"]
        );
        if has {
            assert_eq!(
                tool["inputSchema"]["properties"]["seams"]["additionalProperties"],
                false
            );
        }
    }
}

#[test]
fn the_project_is_fixed_by_the_server_and_tool_arguments_cannot_choose_one() {
    let project = project("unbound", None);
    let other = project_with_note("other");
    let state = TempDir::new("state");
    let db = state.path().join("knowledge.sqlite");
    seed(&db, project.path());
    let db_arg = db.to_str().expect("utf8");
    let session = mcp(
        state.path(),
        &["--store", db_arg],
        &[
            (
                1,
                "molly_engineering_retrieve",
                json!({"compile": compile(), "seams": {}}),
            ),
            (
                2,
                "molly_engineering_retrieve",
                json!({"compile": compile(), "seams": {"workspace": other.path().to_str()}}),
            ),
            (
                3,
                "molly_engineering_read_source",
                json!({"compile": compile(), "item_id": "x", "seams": {}}),
            ),
            (
                4,
                "molly_engineering_check",
                json!({"compile": compile(), "seams": {"package_root": "/"}}),
            ),
        ],
    );
    let doc = session.doc(1);
    assert_eq!(doc["seam_guidance"]["status"], "blocked");
    assert_eq!(
        doc["seam_guidance"]["blockers"][0]["code"],
        "SEAM_PROJECT_UNBOUND"
    );
    assert_eq!(doc["seam_guidance"]["seams"], json!([]));
    assert_eq!(session.error_code(2), "INVALID_ARGUMENTS");
    assert_eq!(session.error_code(3), "INVALID_ARGUMENTS");
    assert_eq!(session.error_code(4), "INVALID_ARGUMENTS");
    assert!(!session.raw.contains("OTHER-ONLY"));

    // A server bound to another workspace refuses before compiling, and gives no guidance.
    let bound = mcp(
        state.path(),
        &[
            "--store",
            db_arg,
            "--workspace",
            "ws-other",
            "--project",
            project.path().to_str().expect("utf8"),
        ],
        &[(
            1,
            "molly_engineering_check",
            json!({"compile": compile(), "seams": {}}),
        )],
    );
    let doc = bound.doc(1);
    assert_eq!(doc["scope_authorized"], false);
    assert_eq!(doc["seam_guidance"]["status"], "blocked");
    assert_eq!(
        doc["seam_guidance"]["blockers"][0]["code"],
        "SEAM_SCOPE_UNAUTHORIZED"
    );
}

fn project_with_note(note: &str) -> TempDir {
    project(note, Some(&format!("{}-ONLY", note.to_uppercase())))
}

#[test]
fn two_servers_bound_to_two_projects_never_share_local_overrides() {
    let alpha = project_with_note("alpha");
    let beta = project_with_note("beta");
    let state = TempDir::new("state");
    let db = state.path().join("knowledge.sqlite");
    seed(&db, alpha.path());
    let arguments =
        json!({"compile": compile(), "seams": {"seam_ids": ["laravel-framework/controllers"]}});
    let run = |root: &Path| {
        mcp(
            state.path(),
            &[
                "--store",
                db.to_str().expect("utf8"),
                "--project",
                root.to_str().expect("utf8"),
            ],
            &[(1, "molly_engineering_retrieve", arguments.clone())],
        )
    };
    let (alpha_session, beta_session) = (run(alpha.path()), run(beta.path()));
    let (alpha_digest, beta_digest) = (
        pack_digest(&alpha_session.doc(1)),
        pack_digest(&beta_session.doc(1)),
    );
    assert_ne!(alpha_digest, beta_digest);
    assert!(!alpha_session.raw.contains(&beta_digest));
    assert!(!beta_session.raw.contains(&alpha_digest));
    assert!(
        !alpha_session
            .raw
            .contains(&beta.path().display().to_string())
    );
    assert!(
        !beta_session
            .raw
            .contains(&alpha.path().display().to_string())
    );
    for session in [&alpha_session, &beta_session] {
        let doc = session.doc(1);
        let seam = &doc["seam_guidance"]["seams"][0];
        assert_eq!(seam["pack"]["origin"], "application");
    }
}

#[test]
fn application_snippets_in_guidance_follow_source_disclosure() {
    let project = project("withheld", None);
    let state = TempDir::new("state");
    let db = state.path().join("knowledge.sqlite");
    seed(&db, project.path());
    let session = mcp(
        state.path(),
        &[
            "--store",
            db.to_str().expect("utf8"),
            "--project",
            project.path().to_str().expect("utf8"),
        ],
        &[(
            1,
            "molly_engineering_retrieve",
            json!({"compile": compile(), "seams": {}}),
        )],
    );
    let doc = session.doc(1);
    assert_eq!(doc["source_disclosure"], false);
    let guidance = &doc["seam_guidance"];
    let comparisons = guidance["comparisons"].as_array().expect("comparisons");
    assert!(!comparisons.is_empty(), "{guidance:#}");
    for comparison in comparisons {
        assert_eq!(comparison["abstraction"]["text"], Value::Null);
        assert_eq!(comparison["abstraction"]["text_withheld"], true);
        assert!(comparison["abstraction"]["line"].is_u64());
    }
    assert_eq!(guidance["clever"]["matches_withheld"], true);
    assert!(
        guidance["clever"]["sites"]
            .as_array()
            .expect("sites")
            .iter()
            .all(|site| site["match"].is_null())
    );
    assert!(
        !session.raw.contains("new ReadinessChecker("),
        "{}",
        session.raw
    );
}
