//! A task journal fixture: a workspace, a SQLite database built by the PHP migrations, and rows
//! that cover every section of the journal and the redaction cases. The same fixture is read by
//! `php artisan molly:journal` and by `molly-core journal`.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rusqlite::{Connection, params};
use sha2::{Digest as _, Sha256};

use super::php_oracle::php;

/// A secret in the environment of both commands, with Markdown characters in it.
pub const ENV_SECRET: &str = "tok_en*val_ue_1234";
/// A secret in the workspace `.env` file only.
pub const FILE_SECRET: &str = "hunter2-hunter2-hunter2";

pub const RICH: &str = "aaaaaaaa-1111-4111-8111-000000000001";
pub const EMPTY: &str = "aaaaaaaa-2222-4222-8222-000000000002";
pub const APPROVED: &str = "aaaaaaaa-3333-4333-8333-000000000003";
pub const STALE: &str = "aaaaaaaa-4444-4444-8444-000000000004";
pub const MERGED: &str = "aaaaaaaa-5555-4555-8555-000000000005";

static TEMPLATE: OnceLock<Option<PathBuf>> = OnceLock::new();
static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// An empty database with the tables of every PHP migration.
fn template(repo: &Path) -> Option<&'static PathBuf> {
    TEMPLATE
        .get_or_init(|| {
            let path = std::env::temp_dir().join(format!(
                "molly-journal-template-{}.sqlite",
                std::process::id()
            ));
            std::fs::write(&path, b"").ok()?;
            let database = path.to_str()?;
            let output = php(
                repo,
                "migrate",
                &["--force"],
                &[("DB_CONNECTION", "sqlite"), ("DB_DATABASE", database)],
            );

            output.status.success().then_some(path)
        })
        .as_ref()
}

/// stdout with the time of the check masked.
pub fn masked(stdout: &str) -> String {
    let marker = "\"checked_at\":\"";
    let Some(start) = stdout.find(marker) else {
        return stdout.to_owned();
    };
    let value = start + marker.len();
    let stamp = stdout.get(value..value + 25).expect("a timestamp follows");
    let bytes = stamp.as_bytes();
    assert!(
        bytes.get(4) == Some(&b'-') && bytes.get(10) == Some(&b'T') && stamp.ends_with("+00:00"),
        "checked_at is a UTC ISO-8601 time: {stamp}"
    );

    format!("{}<time>{}", &stdout[..value], &stdout[value + 25..])
}

/// The name a file under `.molly` has in the golden folders. Git would ignore `.molly` files,
/// because the `.gitignore` that Molly writes there says `*`, so the folders hold `molly/gitignore`.
pub fn golden_name(path: &str) -> String {
    path.replacen(".molly/", "molly/", 1)
        .replace("/.gitignore", "/gitignore")
}

/// Where the PHP output of the golden scenarios is kept.
pub fn goldens() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/task_journal")
}

/// The tables the journal reads, as the PHP migrations leave them. `journal_golden.rs` builds its
/// database from this text when PHP is not installed, and `journal_parity.rs` uses the migrations.
pub const SCHEMA: &str = r#"
CREATE TABLE "molly_tasks" ("id" varchar not null, "prompt" text not null, "workspace" text not null, "paths" text not null, "test_path" text not null, "status" varchar not null default 'pending', "source" text, "stop_requested_at" datetime, "created_at" datetime, "updated_at" datetime, "nickname" varchar, "context_snapshot" text, "test_digest" varchar, "allow_test_edits" tinyint(1) not null default '0', "worker_id" varchar, "claimed_at" datetime, "lease_expires_at" datetime, "heartbeat_at" datetime, "attempt_number" integer not null default '0', "idempotency_key" varchar, "project_id" varchar, "workspace_id" varchar, "repository_id" varchar, "repository_remote_identity" varchar, "checkout_id" varchar, "checkout_kind" varchar, "base_sha" varchar, "branch" varchar, "bloom_workspace_id" varchar, primary key ("id"));
CREATE UNIQUE INDEX "molly_tasks_nickname_unique" on "molly_tasks" ("nickname");
CREATE TABLE "molly_runs" ("id" varchar not null, "prompt" text not null, "workspace" text not null, "status" varchar not null, "report" text not null, "created_at" datetime, "updated_at" datetime, "task_id" varchar, "effective_config" text, "project_id" varchar, "workspace_id" varchar, "repository_id" varchar, "repository_remote_identity" varchar, "checkout_id" varchar, "checkout_kind" varchar, "base_sha" varchar, "branch" varchar, "bloom_workspace_id" varchar, "ended_at" datetime, foreign key("task_id") references "molly_tasks"("id"), primary key ("id"));
CREATE TABLE "molly_lifecycle_events" ("sequence" integer primary key autoincrement not null, "event_id" varchar not null, "workspace" text not null, "type" varchar not null, "task_id" varchar not null, "run_id" varchar, "occurred_at" varchar not null, "payload" text not null);
CREATE UNIQUE INDEX "molly_lifecycle_events_event_id_unique" on "molly_lifecycle_events" ("event_id");
"#;

/// One fixture: the files and the database a command reads.
pub struct Fixture {
    pub root: PathBuf,
    pub workspace: PathBuf,
    pub database: PathBuf,
}

/// A path as text.
pub fn text(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}

impl Fixture {
    /// Builds the fixture, or `None` when the migrations cannot run.
    pub fn new(repo: &Path, label: &str) -> Option<Self> {
        Self::build(label, Some(template(repo)?))
    }

    /// Builds the fixture from `SCHEMA`, without PHP.
    pub fn without_php(label: &str) -> Option<Self> {
        Self::build(label, None)
    }

    fn build(label: &str, template: Option<&Path>) -> Option<Self> {
        let number = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().canonicalize().ok()?.join(format!(
            "molly-journal-{label}-{}-{number}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("ws");
        std::fs::create_dir_all(workspace.join("app")).ok()?;
        std::fs::create_dir_all(workspace.join("tests")).ok()?;
        let database = root.join("database.sqlite");
        match template {
            Some(template) => {
                std::fs::copy(template, &database).ok()?;
            }
            None => Connection::open(&database)
                .ok()?
                .execute_batch(SCHEMA)
                .ok()?,
        }

        let fixture = Self {
            root,
            workspace,
            database,
        };
        fixture.write_files();
        fixture.seed();
        fixture.reset();

        Some(fixture)
    }

    fn write_files(&self) {
        let workspace = &self.workspace;
        std::fs::write(workspace.join("app/Thing.php"), "<?php // thing\n").expect("file");
        std::fs::write(workspace.join("app/Other.php"), "<?php // other\n").expect("file");
        std::fs::write(workspace.join("tests/ThingTest.php"), "<?php // test\n").expect("file");
        std::fs::write(
            workspace.join(".env"),
            format!("APP_NAME=Fixture\nMOLLY_FIXTURE_DB_PASSWORD=\"{FILE_SECRET}\"\n"),
        )
        .expect(".env");
    }

    /// The workspace as a fixture starts: no `.molly` folder except the lifecycle file.
    pub fn reset(&self) {
        let molly = self.workspace.join(".molly");
        let _ = std::fs::remove_dir_all(&molly);
        std::fs::create_dir_all(&molly).expect(".molly");
        std::fs::write(molly.join("lifecycle.jsonl"), self.lifecycle_file()).expect("lifecycle");
    }

    /// The digest of the files of the approved task, as `DigestTaskFiles` computes it.
    fn digest(&self) -> String {
        let hash = |path: &str| hex(&std::fs::read(self.workspace.join(path)).expect("file"));
        let text = format!(
            "app/Thing.php\0{}\ntests/ThingTest.php\0{}\n",
            hash("app/Thing.php"),
            hash("tests/ThingTest.php")
        );

        hex(text.as_bytes())
    }

    fn lifecycle_file(&self) -> String {
        let line = |event: &str, kind: &str, task: &str, schema: &str, payload: &str| {
            format!(
                "{{\"schema\":\"{schema}\",\"event_id\":\"{event}\",\"type\":\"{kind}\",\"occurred_at\":\"2026-12-01T10:00:00Z\",\"task_id\":\"{task}\",\"run_id\":null,\"payload\":{payload}}}"
            )
        };
        let current = "molly.lifecycle_event.v1";
        [
            // Only in the file.
            line(
                "f0000000-0000-4000-8000-000000000001",
                "workspace_prepared",
                RICH,
                current,
                "{}",
            ),
            // The row with this ID says merged-adjacent things and wins.
            line(
                "e0000000-0000-4000-8000-000000000002",
                "failed",
                RICH,
                current,
                "{}",
            ),
            "this line is not an event".to_owned(),
            String::new(),
            "{}".to_owned(),
            line(
                "f0000000-0000-4000-8000-000000000003",
                "created",
                RICH,
                "molly.lifecycle_event.v9",
                "{\"url\":\"https://example.test/older\"}",
            ),
            line(
                "f0000000-0000-4000-8000-000000000004",
                "created",
                RICH,
                current,
                "[1]",
            ),
            line(
                "F0000000-0000-4000-8000-000000000005",
                "agent_started",
                RICH,
                current,
                "{\"url\":\"\",\"sha\":\"\"}",
            ),
        ]
        .join("\n")
            + "\n"
    }

    fn seed(&self) {
        let connection = Connection::open(&self.database).expect("database");
        let workspace = text(&self.workspace);
        let task = |id: &str,
                    nickname: Option<&str>,
                    prompt: &str,
                    paths: &str,
                    digest: Option<&str>,
                    status: &str,
                    source: Option<&str>,
                    created: &str,
                    stop: Option<&str>| {
            connection
                .execute(
                    "insert into molly_tasks (id, nickname, prompt, workspace, paths, test_path, test_digest, allow_test_edits, status, source, stop_requested_at, created_at, updated_at) values (?1, ?2, ?3, ?4, ?5, 'tests/ThingTest.php', ?6, 0, ?7, ?8, ?9, ?10, '2026-12-02 11:30:15')",
                    params![id, nickname, prompt, workspace, paths, digest, status, source, stop, created],
                )
                .expect("task");
        };
        let run = |id: &str, task: &str, status: &str, report: &str, created: &str| {
            connection
                .execute(
                    "insert into molly_runs (id, task_id, prompt, workspace, status, report, created_at, updated_at) values (?1, ?2, 'p', ?3, ?4, ?5, ?6, '2026-12-02 12:00:00')",
                    params![id, task, workspace, status, report, created],
                )
                .expect("run");
        };
        let event = |id: &str, kind: &str, task: &str, payload: &str| {
            connection
                .execute(
                    "insert into molly_lifecycle_events (event_id, workspace, type, task_id, run_id, occurred_at, payload) values (?1, ?2, ?3, ?4, null, '2026-12-01T10:00:00Z', ?5)",
                    params![id, workspace, kind, task, payload],
                )
                .expect("event");
        };

        let rich_prompt = format!(
            "Add `Thing` support.\r\nUse sk-FIXTUREabcdefghijklmnopqrstuvwx and {ENV_SECRET} (_*)\nÅsa — <script>alert('x')</script> & more\u{85}tail {FILE_SECRET}\nghp_{} AKIAIOSFODNN7EXAMPLE",
            "A1b2C3d4E5".repeat(4)
        );
        let source = format!(
            r#"{{"issue_url":"https://github.com/o/r/issues/1?key={ENV_SECRET}","issue_digest":"abc_def","github_comment_url":"https://github.com/o/r/issues/1#c-2","linked_pr":{{"url":"https://github.com/o/r/pull/2","merge_sha":"0123456789abcdef"}},"test_lock":{{"approved_by":"mme [human]","reason":"locked_by *test* {FILE_SECRET}","before_digest":"old-digest","after_run":"{RUN_TWO}","red_baseline":{{"classification":"missing_behavior"}}}}}}"#
        );
        task(
            RICH,
            Some("rich-task"),
            &rich_prompt,
            r#"["app/Thing.php","app/Other.php"]"#,
            Some("digest_123"),
            "completed",
            Some(&source),
            "2026-12-01 10:00:00",
            Some("2026-12-01 10:30:00"),
        );
        task(
            EMPTY,
            None,
            "Nothing yet",
            "[]",
            None,
            "pending",
            None,
            "2026-12-01 10:00:00",
            None,
        );
        task(
            APPROVED,
            Some("approved-task"),
            "Approved work",
            r#"["app/Thing.php"]"#,
            Some("approved-digest"),
            "completed",
            Some(r#"{"test_lock":{"reason":"no approver"}}"#),
            "2026-12-01 09:00:00",
            None,
        );
        task(
            STALE,
            Some("stale-approval"),
            "Approval for other files",
            r#"["app/Thing.php"]"#,
            Some("d"),
            "completed",
            Some("[]"),
            "2026-12-01 09:30:00",
            None,
        );
        task(
            MERGED,
            Some("merged-pr"),
            "Merged elsewhere",
            "[]",
            None,
            "completed",
            Some(
                r#"{"linked_pr":{"url":"https://github.com/o/r/pull/9","merge_sha":"fedcba9876543210"}}"#,
            ),
            "2026-12-03 08:00:00",
            None,
        );

        connection
            .execute(
                "update molly_tasks set allow_test_edits = 1 where id = ?1",
                [MERGED],
            )
            .expect("allow edits");

        let secrets = format!("sk-FIXTUREabcdefghijklmnopqrstuvwx {ENV_SECRET} {FILE_SECRET}");
        run(
            RUN_ONE,
            RICH,
            "failed",
            &report_failed(&secrets),
            "2026-12-01 10:05:00",
        );
        run(
            RUN_TWO,
            RICH,
            "completed",
            &report_complete(&secrets),
            "2026-12-01 10:10:00",
        );
        run(RUN_THREE, RICH, "stopped", "{}", "2026-12-01 10:10:00");
        run(
            RUN_FOUR,
            RICH,
            "failed",
            "not json at all",
            "2026-12-01 10:20:00",
        );
        run(
            RUN_FIVE,
            RICH,
            "completed",
            r#"{"review":{"status":"x","findings":[]},"verification":"str","authored_test":[],"verification_receipts":"x","summary":"","error":"E: <b>&amp;</b>","complexity_before":"str"}"#,
            "2026-12-01 10:21:00",
        );
        run(
            "bbbbbbbb-0000-4000-8000-000000000006",
            APPROVED,
            "completed",
            r#"{"summary":"Approved run"}"#,
            "2026-12-01 09:05:00",
        );
        run(
            "bbbbbbbb-0000-4000-8000-000000000007",
            STALE,
            "failed",
            r#"{"error":"Nope"}"#,
            "2026-12-01 09:35:00",
        );

        let digest = self.digest();
        event(
            "e0000000-0000-4000-8000-000000000001",
            "created",
            RICH,
            "{}",
        );
        event(
            "e0000000-0000-4000-8000-000000000002",
            "pull_request_opened",
            RICH,
            &format!(
                r#"{{"url":"https://github.com/o/r/pull/2?access={ENV_SECRET}","sha":"abc_123"}}"#
            ),
        );
        event(
            "e0000000-0000-4000-8000-000000000003",
            "merged",
            RICH,
            r#"{"merge_sha":"deadbeefdeadbeef"}"#,
        );
        event(
            "e0000000-0000-4000-8000-000000000004",
            "future.event",
            RICH,
            r#"{"url":"https://example.test/future","sha":42,"merge_sha":"ignored"}"#,
        );
        event(
            "e0000000-0000-4000-8000-000000000005",
            "created",
            APPROVED,
            "{}",
        );
        event(
            "e0000000-0000-4000-8000-000000000006",
            "approval_requested",
            APPROVED,
            "{}",
        );
        event(
            "e0000000-0000-4000-8000-000000000007",
            "approval_resolved",
            APPROVED,
            &format!(r#"{{"approved_digest":"{digest}"}}"#),
        );
        event(
            "e0000000-0000-4000-8000-000000000008",
            "approval_requested",
            STALE,
            "{}",
        );
        event(
            "e0000000-0000-4000-8000-000000000009",
            "approval_resolved",
            STALE,
            r#"{"approved_digest":"not-the-digest"}"#,
        );
    }

    /// Every file under `.molly`, with its mode, by path relative to the workspace.
    pub fn snapshot(&self) -> BTreeMap<String, (Option<Vec<u8>>, u32)> {
        let mut found = BTreeMap::new();
        collect(&self.workspace, &self.workspace.join(".molly"), &mut found);

        found
    }

    /// The environment both commands run with.
    pub fn environment(&self) -> Vec<(&'static str, String)> {
        vec![("MOLLY_FIXTURE_API_TOKEN", ENV_SECRET.to_owned())]
    }
}

fn collect(base: &Path, path: &Path, found: &mut BTreeMap<String, (Option<Vec<u8>>, u32)>) {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return;
    };
    let relative = path
        .strip_prefix(base)
        .expect("below the workspace")
        .to_string_lossy()
        .into_owned();
    let mode = metadata.permissions().mode() & 0o7777;
    if metadata.is_dir() {
        found.insert(relative, (None, mode));
        let mut children: Vec<PathBuf> = std::fs::read_dir(path)
            .expect("read dir")
            .map(|entry| entry.expect("entry").path())
            .collect();
        children.sort();
        for child in children {
            collect(base, &child, found);
        }
    } else if metadata.is_file() {
        found.insert(relative, (Some(std::fs::read(path).expect("read")), mode));
    } else {
        found.insert(format!("{relative} (link)"), (None, 0));
    }
}

pub const RUN_ONE: &str = "bbbbbbbb-0000-4000-8000-000000000001";
pub const RUN_TWO: &str = "bbbbbbbb-0000-4000-8000-000000000002";
pub const RUN_THREE: &str = "bbbbbbbb-0000-4000-8000-000000000003";
pub const RUN_FOUR: &str = "bbbbbbbb-0000-4000-8000-000000000004";
pub const RUN_FIVE: &str = "bbbbbbbb-0000-4000-8000-000000000005";

fn report_failed(secrets: &str) -> String {
    serde_json::json!({
        "error": format!("RUN_FAILED: used {secrets} and base64:{}", "QUJD".repeat(10)),
        "stop_reason": "Stopped by <person> & co",
        "summary": "First try",
        "verification": {
            "status": "failed", "tests": 3, "assertions": 5, "failures": 1, "errors": 0, "skipped": 0,
            "isolation": "landlock", "reason": "Expected \"x\" got <b>y</b>\nsecond line",
        },
    })
    .to_string()
}

fn report_complete(secrets: &str) -> String {
    serde_json::json!({
        "summary": format!("Done.\r\nSecond line with Å and {secrets}\nthird_line* eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"),
        "verification": {
            "status": "passed", "tests": 12, "assertions": 30, "failures": 0, "errors": 0, "skipped": 2,
            "isolation": "container", "error": "warn",
        },
        "authored_test": {
            "classification": "test_broken", "reason": "Cannot run: _x_",
            "causes": [
                {"cause": "syntax_error", "explanation": "Line 3 (here) is wrong.", "tests": ["it does a_b", "c.d #1"]},
                "not a cause",
                {"cause": 5},
            ],
        },
        "verification_receipts": [
            {"verifier": "pest", "state": "passed", "evidence_digest": "abc123"},
            "x",
            {"verifier": "tarpit"},
        ],
        "review": {
            "status": "needs_changes",
            "checks": {
                "A": {"status": "pass", "evidence": "line1\nline2 `code`"},
                "B": {"status": "skipped"},
                "C": "bad",
                "D": {"status": "fail", "evidence": 5},
            },
            "reason": "Because", "error": "It broke",
            "findings": [
                {"code": "D", "severity": "high", "classification": "accidental", "path": "app/Thing.php", "line": 12, "problem": "Too much\nstate", "recommendation": "Derive it"},
                "bad",
                {"code": ["x"]},
            ],
        },
        "complexity_before": {
            "status": "ok", "reason": "Measured", "detail": "All files",
            "probes": [
                {
                    "name": "line-count", "status": "ok",
                    "metrics": {"total_lines": 120, "blank_lines": 10.5, "ratio": 0.30000000000000004, "flag": true, "off": false, "text": "12", "label": "words", "big": 1e25, "small": 0.00001, "whole": 3.0, "nested": [1], "neg": -2},
                    "warnings": ["w1", 2, ["x"]],
                    "skip_reason": "none", "caveats": ["c1", "c1", "c2"],
                },
                {"key": "k2", "status": "skipped", "skip_reason": "nope", "caveats": ["c1"]},
                "bad",
                {"metrics": {"a_b": 1}, "caveats": "str"},
            ],
        },
        "complexity_after": {"status": "skipped", "reason": "No tool", "probes": []},
    })
    .to_string()
}
