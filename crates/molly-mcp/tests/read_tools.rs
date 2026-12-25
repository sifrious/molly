//! The read-only `molly_knowledge`, `molly_plan` and `molly_verify` tools: sample calls, parity
//! with the PHP tools' replies (`tests/fixtures/php-read-corpus.json`, built by
//! `generate_php_corpus.pest.php` from the PHP classes), and proof that nothing writes.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use molly_mcp::engineering::ServerConfig;
use molly_mcp::readonly::{
    PLAN_READ_OPERATIONS, PLAN_WRITE_OPERATIONS, READ_TOOLS, ReadToolsConfig,
    VERIFY_READ_OPERATIONS, VERIFY_WRITE_OPERATIONS, bundled_source_paths, call_read_tool,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "molly-mcp-read-tools-test-{label}-{}-{nanos}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn corpus() -> Value {
    serde_json::from_str(include_str!("fixtures/php-read-corpus.json")).expect("corpus")
}

fn fixture_store() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/knowledge.sqlite")
}

struct Rig {
    _dir: Temp,
    config: ServerConfig,
    plans_db: PathBuf,
    evidence: PathBuf,
}

impl Rig {
    fn tools(&self) -> &ReadToolsConfig {
        self.config.read_tools.as_ref().expect("read tools")
    }

    fn call(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<Value, molly_mcp::engineering::ToolFailure> {
        call_read_tool(&self.config, self.tools(), name, arguments)
    }
}

/// A project directory with the PHP-built knowledge store, a plans database holding the PHP
/// corpus's rows, and an empty evidence directory.
fn rig() -> Rig {
    let dir = Temp::new("rig");
    let project = dir.0.join("project");
    std::fs::create_dir_all(project.join("storage/molly/acceptance")).unwrap();
    std::fs::write(
        project.join("composer.lock"),
        r#"{"packages":[{"name":"laravel/framework","version":"v13.0.0"}],"packages-dev":[]}"#,
    )
    .unwrap();
    let store = dir.0.join("knowledge.sqlite");
    std::fs::copy(fixture_store(), &store).unwrap();
    let plans_db = dir.0.join("plans.sqlite");
    let connection = rusqlite::Connection::open(&plans_db).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE molly_plans (id varchar not null, description text not null, review_mode varchar not null, answers text not null, suggestion text, guide_version varchar not null, created_at datetime, updated_at datetime, primary key (id));",
        )
        .unwrap();
    for row in corpus()["plan_rows"].as_array().unwrap() {
        let text = |key: &str| row[key].as_str().map(str::to_owned);
        connection
            .execute(
                "INSERT INTO molly_plans VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![
                    text("id"),
                    text("description"),
                    text("review_mode"),
                    text("answers"),
                    text("suggestion"),
                    text("guide_version"),
                    text("created_at"),
                    text("updated_at"),
                ],
            )
            .unwrap();
    }
    drop(connection);
    let mut tools = ReadToolsConfig::new(&project);
    tools.plans_db = Some(plans_db.clone());
    let evidence = tools.evidence_root.clone();
    let config = ServerConfig {
        store,
        read_tools: Some(tools),
        ..ServerConfig::default()
    };
    Rig {
        _dir: dir,
        config,
        plans_db,
        evidence,
    }
}

/// Every file under `root` with its bytes' hash, to prove nothing changed.
fn snapshot(root: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                let name = path.strip_prefix(base).unwrap().display().to_string();
                out.insert(name, format!("{:x}", Sha256::digest(&bytes)));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn normalize_revision(mut value: Value) -> Value {
    if let Some(current) = value.pointer_mut("/freshness/current/revision") {
        *current = json!("<revision>");
    }
    if let Some(hash) = value.pointer_mut("/freshness/current/lock_hash") {
        // PHP reads the Testbench app, which has no composer.lock; the rig has one for Laravel.
        *hash = json!("<lock>");
    }
    value
}

#[test]
fn knowledge_matches_the_php_tool_on_every_corpus_query() {
    let rig = rig();
    let corpus = corpus();
    let cases = corpus["knowledge"].as_array().unwrap();
    assert!(cases.len() >= 15);
    let mut compared = 0;
    for case in cases {
        let got = rig.call("molly_knowledge", case["arguments"].clone());
        if case["ok"] == true {
            let want = normalize_revision(case["structured"].clone());
            let got =
                normalize_revision(got.unwrap_or_else(|failure| {
                    panic!("{}: {}", case["arguments"], failure.message)
                }));
            assert_eq!(got, want, "{}", case["arguments"]);
        } else if let Some(failed) = case.get("validation") {
            let failure = got.expect_err("validation failure");
            assert_eq!(failure.code, "INVALID_ARGUMENTS");
            for (field, rules) in failed.as_object().unwrap() {
                for rule in rules.as_array().unwrap() {
                    let name = format!("{field}:{}", rule.as_str().unwrap());
                    assert!(
                        failure.message.contains(&name),
                        "{}: {name}",
                        failure.message
                    );
                }
            }
        } else {
            let failure = got.expect_err("error");
            assert_eq!(
                failure.message,
                case["error"].as_str().unwrap(),
                "{}",
                case["arguments"]
            );
        }
        compared += 1;
    }
    assert_eq!(compared, cases.len());
}

#[test]
fn knowledge_sample_call_returns_provenance() {
    let rig = rig();
    let reply = rig
        .call(
            "molly_knowledge",
            json!({"concept": "Mobile", "namespace": "nativephp", "version": "mobile-4", "depth": 1, "limit": 20}),
        )
        .expect("reply");
    assert_eq!(reply["version"], "mobile-4");
    assert_eq!(reply["freshness"]["status"], "missing");
    let node = &reply["nodes"][0];
    assert!(node["sources"][0]["revision"].is_string(), "{node}");
}

#[test]
fn knowledge_laravel_reads_the_major_version_from_composer_lock() {
    let rig = rig();
    let lock =
        r#"{"packages":[{"name":"laravel/framework","version":"v13.2.0"}],"packages-dev":[]}"#;
    std::fs::write(rig.tools().project.join("composer.lock"), lock).unwrap();
    let mismatch = rig
        .call(
            "molly_knowledge",
            json!({"concept": "Queue", "version": "12"}),
        )
        .expect_err("version mismatch");
    assert_eq!(
        mismatch.message,
        "KNOWLEDGE_VERSION_MISMATCH: Laravel 13 is installed, not Laravel 12."
    );
    // The fixture store holds no Laravel graph, so a matching version finds nothing.
    let empty = rig
        .call(
            "molly_knowledge",
            json!({"concept": "Queue", "version": "13"}),
        )
        .expect("reply");
    assert_eq!(empty["version"], "13");
    assert_eq!(empty["nodes"], json!([]));
    assert_eq!(empty["freshness"]["status"], "missing");
}

#[test]
fn knowledge_reports_a_stale_graph_like_php() {
    let rig = rig();
    let lock =
        r#"{"packages":[{"name":"laravel/framework","version":"v13.2.0"}],"packages-dev":[]}"#;
    let project = &rig.tools().project;
    std::fs::write(project.join("composer.lock"), lock).unwrap();
    std::fs::create_dir_all(project.join(".molly/graphs")).unwrap();
    std::fs::write(
        project.join(".molly/graphs/manifest.json"),
        r#"{"schema_version":1,"units":[{"id":"laravel:laravel/framework","status":"ready","package":"laravel/framework","exact_version":"13.1.0","revision":"no-git"}]}"#,
    )
    .unwrap();
    let failure = rig
        .call("molly_knowledge", json!({"concept": "Queue"}))
        .expect_err("stale");
    assert_eq!(failure.code, "GRAPH_STALE");
    assert_eq!(
        failure.message,
        "GRAPH_STALE: The laravel graph was built for 13.1.0, but composer.lock now has 13.2.0. Run php artisan molly:graphs-bootstrap to rebuild it."
    );
}

#[test]
fn plan_show_matches_the_php_tool_for_every_saved_plan() {
    let rig = rig();
    let corpus = corpus();
    let cases = corpus["plan_show"].as_array().unwrap();
    assert!(cases.len() >= 6);
    for case in cases {
        let got = rig.call("molly_plan", case["arguments"].clone());
        if case["ok"] == true {
            assert_eq!(got.expect("reply"), case["structured"], "{}", case["name"]);
        } else {
            let failure = got.expect_err("error");
            assert_eq!(
                failure.message,
                case["error"].as_str().unwrap(),
                "{}",
                case["name"]
            );
            assert_eq!(failure.code, "PLAN_NOT_FOUND");
        }
    }
}

#[test]
fn bundled_planning_sources_cover_guide_json() {
    let guide: Value =
        serde_json::from_str(include_str!("../../../resources/planning/guide.json")).unwrap();
    let mut wanted: Vec<&str> = guide["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|source| source["path"].as_str().unwrap())
        .collect();
    let mut have = bundled_source_paths();
    wanted.sort_unstable();
    have.sort_unstable();
    assert_eq!(have, wanted);
}

#[test]
fn write_operations_are_refused_and_change_nothing() {
    let rig = rig();
    let before = snapshot(&rig._dir.0);
    let plan_id = corpus()["plan_rows"][0]["id"].as_str().unwrap().to_owned();
    let mut attempts: Vec<(&str, Value, &str)> = Vec::new();
    for operation in PLAN_WRITE_OPERATIONS {
        attempts.push((
            "molly_plan",
            json!({"operation": operation, "description": "New plan", "id": plan_id, "step": "outcome", "answer": "yes"}),
            operation,
        ));
    }
    for operation in VERIFY_WRITE_OPERATIONS {
        attempts.push(("molly_verify", json!({"operation": operation}), operation));
    }
    assert_eq!(attempts.len(), 6);
    for (tool, arguments, operation) in attempts {
        let failure = rig.call(tool, arguments).expect_err(operation);
        assert_eq!(failure.code, "TOOL_NOT_ALLOWED", "{operation}");
        assert!(failure.message.contains("read-only"), "{}", failure.message);
        assert!(failure.message.contains(operation), "{}", failure.message);
    }
    assert_eq!(snapshot(&rig._dir.0), before);
}

#[test]
fn a_bad_write_request_gets_the_validation_verdict_first() {
    let rig = rig();
    let failure = rig
        .call("molly_plan", json!({"operation": "create"}))
        .expect_err("invalid");
    assert_eq!(failure.code, "INVALID_ARGUMENTS");
    assert!(
        failure.message.contains("description:RequiredIf"),
        "{}",
        failure.message
    );
    let failure = rig
        .call("molly_verify", json!({"operation": "bogus"}))
        .expect_err("invalid");
    assert!(
        failure.message.contains("operation:In"),
        "{}",
        failure.message
    );
}

fn write(path: &Path, document: &Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_vec_pretty(document).unwrap()).unwrap();
}

fn seed_evidence(root: &Path) {
    write(
        &root.join("latest.json"),
        &json!({"schema": "molly.acceptance-verification-pointer/1", "run_id": "run-1", "candidate_sha": null, "updated_at": null}),
    );
    write(
        &root.join("runs/run-1/result.json"),
        &json!({"schema": "molly.acceptance-verification/1", "status": "completed", "exit_code": 0, "run_id": "run-1", "empty_object": {}, "checks": []}),
    );
    write(
        &root.join("runs/run-1/checks/M04.2/attempt-1.json"),
        &json!({"check_id": "M04.2", "attempt": 1, "status": "blocked"}),
    );
    write(
        &root.join("runs/run-1/checks/M04.2/attempt-2.json"),
        &json!({"check_id": "M04.2", "attempt": 2, "status": "passed"}),
    );
}

#[test]
fn verify_reads_latest_and_check_evidence() {
    let rig = rig();
    let empty = rig
        .call("molly_verify", json!({"operation": "latest"}))
        .expect_err("none");
    assert_eq!(empty.code, "VERIFICATION_NOT_FOUND");
    assert_eq!(
        empty.message,
        "VERIFICATION_NOT_FOUND: Molly has no saved verification evidence in that directory."
    );

    seed_evidence(&rig.evidence);
    let latest = rig
        .call("molly_verify", json!({"operation": "latest"}))
        .expect("latest");
    // PHP decodes a saved empty object as an empty array.
    assert_eq!(latest["empty_object"], json!([]));
    assert_eq!(latest["run_id"], "run-1");

    let newest = rig
        .call(
            "molly_verify",
            json!({"operation": "check_evidence", "check_id": "M04.2"}),
        )
        .expect("newest attempt");
    assert_eq!(newest["attempt"], 2);
    let first = rig
        .call(
            "molly_verify",
            json!({"operation": "check_evidence", "check_id": "M04.2", "attempt": 1}),
        )
        .expect("attempt 1");
    assert_eq!(first["status"], "blocked");
    let missing = rig
        .call(
            "molly_verify",
            json!({"operation": "check_evidence", "check_id": "M04.9"}),
        )
        .expect_err("missing");
    assert_eq!(
        missing.message,
        "CHECK_EVIDENCE_NOT_FOUND: Molly has no saved evidence for M04.9."
    );
    let skipped = rig
        .call(
            "molly_verify",
            json!({"operation": "check_evidence", "check_id": "M04.2", "attempt": 3}),
        )
        .expect_err("attempt 3");
    assert_eq!(skipped.code, "CHECK_EVIDENCE_NOT_FOUND");
    let required = rig
        .call("molly_verify", json!({"operation": "check_evidence"}))
        .expect_err("check_id");
    assert!(required.message.contains("check_id:RequiredIf"));
}

#[test]
fn verify_turns_a_saved_invalid_document_into_php_style_errors() {
    let rig = rig();
    seed_evidence(&rig.evidence);
    write(
        &rig.evidence.join("runs/run-1/result.json"),
        &json!({"status": "invalid", "exit_code": 4, "reason_code": "CANDIDATE_MISMATCH", "message": "Molly did not run the checks."}),
    );
    let failure = rig
        .call("molly_verify", json!({"operation": "latest"}))
        .expect_err("invalid");
    assert_eq!(failure.code, "CANDIDATE_MISMATCH");
    assert_eq!(
        failure.message,
        "CANDIDATE_MISMATCH: Molly did not run the checks."
    );
}

#[test]
fn verify_keeps_evidence_paths_inside_the_evidence_directory() {
    let rig = rig();
    seed_evidence(&rig.evidence);
    for path in ["../elsewhere", "/etc", "sub/../../x"] {
        let failure = rig
            .call(
                "molly_verify",
                json!({"operation": "latest", "evidence": path}),
            )
            .expect_err(path);
        assert_eq!(failure.code, "INVALID_ARGUMENTS", "{path}");
    }
    // A subdirectory of the evidence directory is fine. A relative path is read against the
    // project, as PHP reads it against its working directory.
    seed_evidence(&rig.evidence.join("nested"));
    for path in [
        "storage/molly/acceptance/nested".to_owned(),
        rig.evidence.join("nested").display().to_string(),
    ] {
        let reply = rig
            .call(
                "molly_verify",
                json!({"operation": "latest", "evidence": path}),
            )
            .expect(&path);
        assert_eq!(reply["run_id"], "run-1");
    }
    // Naming the default directory by its relative path works like leaving it out.
    let by_name = rig
        .call(
            "molly_verify",
            json!({"operation": "latest", "evidence": "storage/molly/acceptance"}),
        )
        .expect("relative default");
    assert_eq!(by_name["run_id"], "run-1");
    // A relative path that leaves the evidence directory is refused.
    let failure = rig
        .call(
            "molly_verify",
            json!({"operation": "latest", "evidence": "storage"}),
        )
        .expect_err("outside");
    assert_eq!(failure.code, "INVALID_ARGUMENTS");
    // A file is not an evidence directory (PHP's guard).
    std::fs::write(rig.evidence.join("a-file"), "x").unwrap();
    let failure = rig
        .call(
            "molly_verify",
            json!({"operation": "latest", "evidence": "storage/molly/acceptance/a-file"}),
        )
        .expect_err("file");
    assert_eq!(failure.code, "EVIDENCE_PATH_INVALID");
    assert_eq!(
        failure.message,
        "EVIDENCE_PATH_INVALID: Pass a directory for verification evidence."
    );
    // A link in a middle directory cannot lead out: `runs` and a check directory.
    let outside = rig._dir.0.join("outside");
    seed_evidence(&outside);
    let linked = rig.evidence.join("linked");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::copy(outside.join("latest.json"), linked.join("latest.json")).unwrap();
    std::os::unix::fs::symlink(outside.join("runs"), linked.join("runs")).unwrap();
    let failure = rig
        .call(
            "molly_verify",
            json!({"operation": "latest", "evidence": linked.display().to_string()}),
        )
        .expect_err("linked runs");
    assert_eq!(failure.code, "VERIFICATION_NOT_FOUND");
    let failure = rig
        .call("molly_verify", json!({"operation": "check_evidence", "check_id": "M04.2", "evidence": linked.display().to_string()}))
        .expect_err("linked runs");
    assert_eq!(failure.code, "VERIFICATION_NOT_FOUND");
    let inner = rig.evidence.join("inner");
    seed_evidence(&inner);
    std::fs::remove_dir_all(inner.join("runs/run-1/checks/M04.2")).unwrap();
    std::os::unix::fs::symlink(
        outside.join("runs/run-1/checks/M04.2"),
        inner.join("runs/run-1/checks/M04.2"),
    )
    .unwrap();
    let failure = rig
        .call("molly_verify", json!({"operation": "check_evidence", "check_id": "M04.2", "evidence": inner.display().to_string()}))
        .expect_err("linked check directory");
    assert_eq!(failure.code, "CHECK_EVIDENCE_NOT_FOUND");
    // A link to a file outside is not read either.
    let file_link = rig.evidence.join("file-link");
    seed_evidence(&file_link);
    std::fs::remove_file(file_link.join("latest.json")).unwrap();
    std::os::unix::fs::symlink(outside.join("latest.json"), file_link.join("latest.json")).unwrap();
    assert_eq!(
        rig.call(
            "molly_verify",
            json!({"operation": "latest", "evidence": file_link.display().to_string()})
        )
        .expect_err("linked file")
        .code,
        "VERIFICATION_NOT_FOUND"
    );
    // A pointer or check id cannot walk out of the directory.
    write(
        &rig.evidence.join("latest.json"),
        &json!({"run_id": "../../x"}),
    );
    assert_eq!(
        rig.call("molly_verify", json!({"operation": "latest"}))
            .expect_err("pointer")
            .code,
        "VERIFICATION_NOT_FOUND"
    );
    let failure = rig
        .call(
            "molly_verify",
            json!({"operation": "check_evidence", "check_id": "../../a"}),
        )
        .expect_err("check id");
    assert_eq!(failure.code, "INVALID_ARGUMENTS");
}

#[test]
fn inspect_permissions_is_refused_by_name_and_runs_nothing() {
    let rig = rig();
    seed_evidence(&rig.evidence);
    let before = snapshot(&rig._dir.0);
    let failure = rig
        .call("molly_verify", json!({"operation": "inspect_permissions"}))
        .expect_err("not ported");
    assert_eq!(failure.code, "OPERATION_NOT_PORTED");
    assert!(
        failure.message.contains("inspect_permissions"),
        "{}",
        failure.message
    );
    assert!(
        failure.message.contains("check catalog"),
        "{}",
        failure.message
    );
    // PHP rules still apply first: a malformed candidate is a validation error.
    let failure = rig
        .call(
            "molly_verify",
            json!({"operation": "inspect_permissions", "candidate": 5}),
        )
        .expect_err("invalid");
    assert_eq!(failure.code, "INVALID_ARGUMENTS");
    assert_eq!(snapshot(&rig._dir.0), before);
}

#[test]
fn verify_matches_the_php_tool_on_saved_evidence() {
    let rig = rig();
    let corpus = corpus();
    for (path, document) in corpus["verify_files"].as_object().unwrap() {
        write(&rig.evidence.join(path), document);
    }
    let empty = rig._dir.0.join("project/storage/molly/acceptance/empty");
    std::fs::create_dir_all(&empty).unwrap();
    let cases = corpus["verify"].as_array().unwrap();
    assert!(cases.len() >= 7);
    for case in cases {
        let mut arguments = case["arguments"].clone();
        if case["which"] == "empty" {
            arguments["evidence"] = json!(empty.display().to_string());
        }
        let got = rig.call("molly_verify", arguments.clone());
        if case["ok"] == true {
            assert_eq!(got.expect("reply"), case["structured"], "{arguments}");
        } else {
            let failure = got.expect_err("error");
            assert_eq!(
                failure.message,
                case["error"].as_str().unwrap(),
                "{arguments}"
            );
        }
    }
}

#[test]
fn a_saved_document_over_the_size_cap_is_refused_not_cut() {
    let rig = rig();
    seed_evidence(&rig.evidence);
    std::fs::write(
        rig.evidence.join("runs/run-1/result.json"),
        format!(r#"{{"pad":"{}"}}"#, "x".repeat(1024 * 1024 + 10)),
    )
    .unwrap();
    let failure = rig
        .call("molly_verify", json!({"operation": "latest"}))
        .expect_err("too large");
    assert_eq!(failure.code, "EVIDENCE_TOO_LARGE");
}

#[test]
fn tools_read_only_and_not_started_by_default() {
    let plain = ServerConfig::default();
    assert!(plain.read_tools.is_none());
    assert_eq!(
        READ_TOOLS,
        ["molly_knowledge", "molly_plan", "molly_verify"]
    );
    assert_eq!(PLAN_READ_OPERATIONS, ["show"]);
    assert_eq!(VERIFY_READ_OPERATIONS, ["latest", "check_evidence"]);
}

// ---------------------------------------------------------------------------------------------
// Through the binary
// ---------------------------------------------------------------------------------------------

fn session(args: &[&str], lines: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-mcp"))
        .args(args)
        .env_remove("MOLLY_ENGINEERING_DISCLOSE_SOURCE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn molly-mcp");
    {
        let mut stdin = child.stdin.take().unwrap();
        for line in lines {
            writeln!(stdin, "{line}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn rpc(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn call(id: u64, tool: &str, arguments: Value) -> Value {
    rpc(
        id,
        "tools/call",
        json!({"name": tool, "arguments": arguments}),
    )
}

#[test]
fn the_binary_serves_the_read_tools_only_when_asked() {
    let rig = rig();
    let store = rig.config.store.display().to_string();
    let project = rig.tools().project.display().to_string();
    let plans = rig.plans_db.display().to_string();
    let plan_id = corpus()["plan_rows"][0]["id"].as_str().unwrap().to_owned();
    let before = snapshot(&rig._dir.0);

    let plain = session(&["--store", &store], &[rpc(1, "tools/list", json!({}))]);
    assert_eq!(plain[0]["result"]["tools"].as_array().unwrap().len(), 3);

    let replies = session(
        &[
            "--store",
            &store,
            "--read-tools",
            "--project",
            &project,
            "--plans-db",
            &plans,
        ],
        &[
            rpc(1, "tools/list", json!({})),
            call(
                2,
                "molly_knowledge",
                json!({"concept": "Tarpit", "namespace": "tarpit", "depth": 1}),
            ),
            call(3, "molly_plan", json!({"operation": "show", "id": plan_id})),
            call(
                4,
                "molly_plan",
                json!({"operation": "create", "description": "Write me"}),
            ),
            call(5, "molly_verify", json!({"operation": "run"})),
            call(6, "molly_verify", json!({"operation": "latest"})),
            call(7, "molly_task", json!({"operation": "start"})),
        ],
    );
    let names: Vec<&str> = replies[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "molly_engineering_retrieve",
            "molly_engineering_check",
            "molly_engineering_read_source",
            "molly_knowledge",
            "molly_plan",
            "molly_verify"
        ]
    );
    for tool in replies[0]["result"]["tools"].as_array().unwrap() {
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
        assert_eq!(tool["annotations"]["destructiveHint"], false, "{tool}");
    }
    let knowledge = &replies[1]["result"];
    assert_eq!(knowledge["isError"], false);
    assert_eq!(knowledge["structuredContent"]["namespace"], "tarpit");
    assert_eq!(
        replies[2]["result"]["structuredContent"]["plan"]["id"],
        plan_id
    );
    for index in [3, 4, 6] {
        assert_eq!(
            replies[index]["result"]["isError"], true,
            "{}",
            replies[index]
        );
    }
    assert_eq!(
        replies[3]["result"]["structuredContent"]["error"]["code"],
        "TOOL_NOT_ALLOWED"
    );
    assert_eq!(
        replies[4]["result"]["structuredContent"]["error"]["code"],
        "TOOL_NOT_ALLOWED"
    );
    assert_eq!(
        replies[5]["result"]["structuredContent"]["error"]["code"],
        "VERIFICATION_NOT_FOUND"
    );
    assert_eq!(
        replies[6]["result"]["structuredContent"]["error"]["code"],
        "TOOL_NOT_ALLOWED"
    );
    assert_eq!(snapshot(&rig._dir.0), before);

    let without = session(
        &["--store", &store],
        &[call(
            1,
            "molly_plan",
            json!({"operation": "show", "id": "x"}),
        )],
    );
    assert_eq!(
        without[0]["result"]["structuredContent"]["error"]["code"],
        "TOOL_NOT_ALLOWED"
    );
}

#[test]
fn read_tool_flags_need_read_tools() {
    // `--project` alone is the seam guidance directory since the merge with main, so only the
    // two flags that nothing else reads are refused without `--read-tools`.
    for flags in [["--plans-db", "plans.sqlite"], ["--evidence", "evidence"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_molly-mcp"))
            .args(flags)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{flags:?}");
    }
}
