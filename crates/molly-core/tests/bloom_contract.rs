//! `molly-core bloom-contract` against `php artisan molly:bloom-contract`: the contract for the
//! demo task, byte for byte as `TaskContract::toJson()` writes it, from the standalone record
//! and from an application database; the redacted request; the guards; and the file's place
//! and permissions.
//!
//! The offline checks compare with the answers `contract_oracle.php` recorded in
//! `crates/molly-bloom/tests/fixtures/task_contract_cases.jsonl`. When `php` is on PATH, the
//! live checks build the same contract with the PHP classes and compare the bytes.

mod demo_support;

use std::io::Write as _;
use std::process::{Command, Output, Stdio};

use demo_support::{
    Temp, checkout, git, mode, molly, php_runs, repo_root, sha256_hex, stderr, stdout,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const WORKSPACE_ID: &str = "bbbbbbbb-2222-4222-8222-000000000002";
const TEST_ID: &str = "cccccccc-3333-4333-8333-000000000003";
const BRANCH: &str = "feature/greeting";
const PROMPT: &str = "Return Hello from the greeting helper.";

/// A checkout with the PHP demo task saved, and its HEAD.
fn demo_workspace(label: &str, home: &Temp) -> (Temp, String) {
    let workspace = checkout(label);
    let output = molly(
        &workspace.path,
        &home.path,
        &["demo", "--workspace", workspace.text(), "--json"],
        &[],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let head = git(&workspace.path, &["rev-parse", "HEAD"]);

    (workspace, head)
}

fn saved_task(workspace: &Temp) -> Value {
    let text = std::fs::read_to_string(workspace.join(".molly/tasks/demo-greeting.json"))
        .expect("the demo task");
    serde_json::from_str(&text).expect("a record")
}

fn export(workspace: &Temp, home: &Temp, task: &str, base_sha: &str, extra: &[&str]) -> Output {
    let mut args = vec![
        "bloom-contract",
        task,
        "--workspace",
        workspace.text(),
        "--workspace-id",
        WORKSPACE_ID,
        "--branch",
        BRANCH,
        "--base-sha",
        base_sha,
        "--acceptance-test-id",
        TEST_ID,
    ];
    args.extend_from_slice(extra);
    molly(&home.path, &home.path, &args, &[])
}

/// PHP's answer for the first export case of the molly-bloom fixture: its `json` and `pretty`.
fn recorded_export() -> (String, String) {
    let cases = std::fs::read_to_string(
        repo_root().join("crates/molly-bloom/tests/fixtures/task_contract_cases.jsonl"),
    )
    .expect("the contract cases");
    for line in cases.lines() {
        let case: Value = serde_json::from_str(line).expect("a case");
        if case["request"]["export"]["task_id"] == "aaaaaaaa-1111-4111-8111-000000000001"
            && case["request"]["export"]["workspace"] == "/tmp/demo"
            && case["answer"]["json"].is_string()
        {
            return (
                case["answer"]["json"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                case["answer"]["pretty"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            );
        }
    }
    panic!("no recorded export case");
}

/// The recorded PHP answer with this run's values in place of the fixture's.
fn expected(text: &str, task_id: &str, workspace: &str, base_sha: &str, digest: &str) -> String {
    text.replace("aaaaaaaa-1111-4111-8111-000000000001", task_id)
        .replace("/tmp/demo", workspace)
        .replace("0123456789abcdef0123456789abcdef01234567", base_sha)
        .replace(
            "5f0c3a2b9d8e7f6a5b4c3d2e1f0a9b8c7d6e5f4a3b2c1d0e9f8a7b6c5d4e3f2a",
            digest,
        )
}

/// The contract the PHP classes build for `input`, from `contract_oracle.php`.
fn php_export(input: &Value) -> Value {
    let mut php = Command::new("php")
        .arg(repo_root().join("crates/molly-bloom/tests/support/contract_oracle.php"))
        .arg(repo_root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("php starts");
    php.stdin
        .take()
        .expect("stdin")
        .write_all(format!("{}\n", json!({"export": input})).as_bytes())
        .expect("the request");
    let output = php.wait_with_output().expect("php finishes");

    serde_json::from_str(stdout(&output).trim()).expect("an answer")
}

#[test]
fn the_demo_task_exports_the_contract_php_builds_byte_for_byte() {
    let home = Temp::new("bloom-demo-home");
    let (workspace, head) = demo_workspace("bloom-demo", &home);
    let task = saved_task(&workspace);
    let task_id = task["id"].as_str().expect("an ID");
    let digest = task["test_digest"].as_str().expect("a digest");
    assert_eq!(
        digest,
        sha256_hex(&std::fs::read(workspace.join("tests/Feature/GreetingTest.php")).expect("test"))
    );

    let json = export(&workspace, &home, "demo-greeting", &head, &["--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    assert_eq!(stderr(&json), "");
    let file = workspace.join(".molly/bloom-contract.json");
    let written = std::fs::read_to_string(&file).expect("the contract file");
    assert_eq!(
        stdout(&json),
        format!("{written}\n"),
        "--json prints the file's bytes"
    );
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&workspace.join(".molly")), 0o700);

    let (recorded_json, recorded_pretty) = recorded_export();
    assert_eq!(
        written,
        expected(&recorded_json, task_id, workspace.text(), &head, digest),
        "the bytes PHP's TaskContract::toJson() wrote for the same values"
    );

    let text = export(&workspace, &home, "demo-greeting", &head, &[]);
    assert_eq!(text.status.code(), Some(0), "{}", stderr(&text));
    let notes = format!(
        "\n Bloom workspace: {WORKSPACE_ID}\n\n Branch: {BRANCH}\n\n Protected test: tests/Feature/GreetingTest.php\n\n"
    );
    assert_eq!(
        stdout(&text),
        format!(
            "{notes}{}\n",
            expected(&recorded_pretty, task_id, workspace.text(), &head, digest)
        )
    );

    if php_runs("the_demo_task_exports_the_contract_php_builds_byte_for_byte") {
        let answer = php_export(&json!({
            "task_id": task_id,
            "request": PROMPT,
            "owner": "local",
            "name": "workspace",
            "workspace": workspace.text(),
            "bloom_workspace_id": WORKSPACE_ID,
            "branch": BRANCH,
            "base_sha": head,
            "paths": ["app/Greeting.php"],
            "test_path": "tests/Feature/GreetingTest.php",
            "acceptance_test_id": TEST_ID,
            "test_digest": digest,
            "attempt_budget": 3,
        }));
        assert_eq!(answer["json"], written.as_str());
        assert_eq!(
            stdout(&text),
            format!("{notes}{}\n", answer["pretty"].as_str().expect("pretty"))
        );
    }
}

#[test]
fn a_task_id_finds_the_record_and_each_export_gets_a_new_acceptance_test_id() {
    let home = Temp::new("bloom-id-home");
    let (workspace, head) = demo_workspace("bloom-id", &home);
    let task_id = saved_task(&workspace)["id"]
        .as_str()
        .expect("an ID")
        .to_uppercase();
    let args = |extra: &'static str| {
        vec![
            "bloom-contract".to_owned(),
            format!(" {task_id}\n"),
            "--workspace".to_owned(),
            workspace.text().to_owned(),
            "--workspace-id".to_owned(),
            WORKSPACE_ID.to_owned(),
            "--branch".to_owned(),
            extra.to_owned(),
            "--base-sha".to_owned(),
            head.clone(),
            "--json".to_owned(),
        ]
    };
    let mut ids = Vec::new();
    for branch in ["one", "two"] {
        let owned = args(branch);
        let borrowed: Vec<&str> = owned.iter().map(String::as_str).collect();
        let output = molly(&home.path, &home.path, &borrowed, &[]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let contract: Value = serde_json::from_str(&stdout(&output)).expect("a contract");
        assert_eq!(contract["branch"], branch);
        let id = contract["acceptance_tests"][0]["id"]
            .as_str()
            .expect("an ID")
            .to_owned();
        assert_eq!(id.as_bytes()[14], b'4', "a version 4 UUID: {id}");
        ids.push(id);
    }
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn the_rust_demo_task_is_refused_with_the_contract_rule_and_nothing_is_written() {
    let home = Temp::new("bloom-rust-home");
    let workspace = checkout("bloom-rust");
    let demo = molly(
        &workspace.path,
        &home.path,
        &["demo", "--target", "rust", "--json"],
        &[],
    );
    assert_eq!(demo.status.code(), Some(0), "{}", stderr(&demo));
    let head = git(&workspace.path, &["rev-parse", "HEAD"]);

    let output = export(&workspace, &home, "demo-greeting", &head, &["--json"]);
    assert_eq!(output.status.code(), Some(1));
    let message = "CONTRACT_FIELD_INVALID: acceptance_tests.path must be a PHP file under tests/.";
    assert_eq!(
        stdout(&output),
        format!("{}\n", json!({"status": "error", "error": message}))
    );
    assert_eq!(stderr(&output), format!("{message}\n"));
    assert!(!workspace.join(".molly/bloom-contract.json").exists());
}

/// Fails with `message` on stdout as JSON and on stderr, and writes no contract.
fn refused(workspace: &Temp, output: &Output, message: &str) {
    assert_eq!(output.status.code(), Some(1), "{}", stdout(output));
    let document: Value = serde_json::from_str(&stdout(output)).expect("an error document");
    assert_eq!(document, json!({"status": "error", "error": message}));
    assert_eq!(stderr(output).trim_end(), message);
    assert!(!workspace.join(".molly/bloom-contract.json").exists());
}

#[test]
fn the_contract_rules_refuse_bad_values_with_the_php_messages() {
    let home = Temp::new("bloom-rules-home");
    let (workspace, head) = demo_workspace("bloom-rules", &home);
    let field = |rule: &str| format!("CONTRACT_FIELD_INVALID: {rule}");

    let missing = molly(
        &home.path,
        &home.path,
        &[
            "bloom-contract",
            "demo-greeting",
            "--workspace",
            workspace.text(),
            "--json",
        ],
        &[],
    );
    refused(
        &workspace,
        &missing,
        &field("bloom_workspace_id must be a UUID."),
    );

    for (extra, rule) in [
        (
            &["--branch", ""][..],
            "workspace_path and branch are required.",
        ),
        (
            &["--owner", ""],
            "repository.owner and repository.name are required.",
        ),
        (
            &["--acceptance-test-id", "nope"],
            "acceptance_tests.id must be a UUID.",
        ),
    ] {
        let mut args = vec!["--json"];
        args.extend_from_slice(extra);
        refused(
            &workspace,
            &export(&workspace, &home, "demo-greeting", &head, &args),
            &field(rule),
        );
    }
    refused(
        &workspace,
        &export(
            &workspace,
            &home,
            "demo-greeting",
            &head.to_uppercase(),
            &["--json"],
        ),
        &field("base_sha must be a 40-character Git SHA."),
    );

    std::fs::write(
        home.join("settings.json"),
        r#"{"schema_version":1,"settings":{"loop":{"max_iterations":11}}}"#,
    )
    .expect("settings");
    refused(
        &workspace,
        &export(&workspace, &home, "demo-greeting", &head, &["--json"]),
        &field("attempt_budget must be between 1 and 10."),
    );
    std::fs::write(
        home.join("settings.json"),
        r#"{"schema_version":1,"settings":{"loop":{"max_iterations":"7"}}}"#,
    )
    .expect("settings");
    let seven = export(&workspace, &home, "demo-greeting", &head, &["--json"]);
    let contract: Value = serde_json::from_str(&stdout(&seven)).expect("a contract");
    assert_eq!(contract["attempt_budget"], 7, "(int) \"7\" is 7");
}

#[test]
fn an_unknown_task_and_a_bad_workspace_are_refused() {
    let home = Temp::new("bloom-unknown-home");
    let (workspace, head) = demo_workspace("bloom-unknown", &home);
    refused(
        &workspace,
        &export(&workspace, &home, "no-such-task", &head, &["--json"]),
        "TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.",
    );
    refused(
        &workspace,
        &export(&workspace, &home, "../../etc/passwd", &head, &["--json"]),
        "TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.",
    );

    let nowhere = home.join("nowhere");
    let output = molly(
        &home.path,
        &home.path,
        &[
            "bloom-contract",
            "demo-greeting",
            "--workspace",
            nowhere.to_str().expect("utf-8"),
            "--json",
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).contains("WORKSPACE_INVALID: "),
        "{}",
        stdout(&output)
    );

    let usage = molly(&home.path, &home.path, &["bloom-contract"], &[]);
    assert_eq!(usage.status.code(), Some(2));
    assert!(stderr(&usage).starts_with("bloom-contract needs a saved task name or ID"));
}

#[test]
fn a_linked_contract_path_is_refused_and_its_target_is_untouched() {
    let home = Temp::new("bloom-link-home");
    let (workspace, head) = demo_workspace("bloom-link", &home);
    let outside = home.join("outside.json");
    std::fs::write(&outside, "keep").expect("outside");
    std::os::unix::fs::symlink(&outside, workspace.join(".molly/bloom-contract.json"))
        .expect("link");

    let output = export(&workspace, &home, "demo-greeting", &head, &["--json"]);
    assert_eq!(output.status.code(), Some(1));
    let document: Value = serde_json::from_str(&stdout(&output)).expect("an error document");
    let message = document["error"].as_str().expect("a message");
    assert!(
        message.starts_with(&format!(
            "WORKSPACE_PATH_ESCAPE: {}/.molly/bloom-contract.json is a symbolic link to ",
            workspace.text()
        )),
        "{message}"
    );
    assert_eq!(std::fs::read_to_string(&outside).expect("outside"), "keep");
}

/// The `molly_tasks` table of the PHP migrations, with the columns the export reads.
const TASKS: &str = r#"CREATE TABLE "molly_tasks" ("id" varchar not null, "prompt" text not null, "workspace" text not null, "paths" text not null, "test_path" text not null, "status" varchar not null default 'pending', "source" text, "stop_requested_at" datetime, "created_at" datetime, "updated_at" datetime, "nickname" varchar, "context_snapshot" text, "test_digest" varchar, "allow_test_edits" tinyint(1) not null default '0', primary key ("id"))"#;

struct Row<'a> {
    id: &'a str,
    nickname: &'a str,
    prompt: &'a str,
    digest: Option<&'a str>,
    allow_test_edits: bool,
    snapshot: Option<&'a str>,
}

fn database(path: &std::path::Path, workspace: &Temp, rows: &[Row<'_>]) {
    let connection = Connection::open(path).expect("sqlite");
    connection.execute(TASKS, []).expect("the table");
    for row in rows {
        connection
            .execute(
                "insert into molly_tasks (id, nickname, prompt, workspace, paths, test_path, test_digest, allow_test_edits, context_snapshot) values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    row.id,
                    row.nickname,
                    row.prompt,
                    workspace.text(),
                    r#"["app/Models/Order.php"]"#,
                    "tests/Feature/OrderTest.php",
                    row.digest,
                    i64::from(row.allow_test_edits),
                    row.snapshot,
                ],
            )
            .expect("a task");
    }
}

/// A token that its shape alone gives away, made while the test runs.
fn token() -> String {
    format!("ghp_{}", "a1".repeat(18))
}

#[test]
fn a_task_in_the_application_database_is_exported_with_its_request_redacted() {
    let home = Temp::new("bloom-db-home");
    let workspace = checkout("bloom-db");
    let head = git(&workspace.path, &["rev-parse", "HEAD"]);
    let digest = "5f0c3a2b9d8e7f6a5b4c3d2e1f0a9b8c7d6e5f4a3b2c1d0e9f8a7b6c5d4e3f2a";
    let password = "value-without-shape-value-without-shape";
    std::fs::write(
        workspace.join(".env"),
        format!("APP_KEY=base64:{}\n", "k".repeat(44)),
    )
    .expect(".env");
    let prompt = format!(
        "Total the order. Use {} and {password}, and base64:{}.",
        token(),
        "k".repeat(44)
    );
    std::fs::create_dir_all(workspace.join("database")).expect("database folder");
    database(
        &workspace.join("database/database.sqlite"),
        &workspace,
        &[
            Row {
                id: "dddddddd-4444-4444-8444-000000000004",
                nickname: "order-total",
                prompt: &prompt,
                digest: Some(digest),
                allow_test_edits: false,
                snapshot: Some(r#"{"settings_overrides":{"loop":{"max_iterations":5}}}"#),
            },
            Row {
                id: "eeeeeeee-5555-4555-8555-000000000005",
                nickname: "unapproved",
                prompt: "Write it.",
                digest: None,
                allow_test_edits: false,
                snapshot: None,
            },
            Row {
                id: "ffffffff-6666-4666-8666-000000000006",
                nickname: "editable",
                prompt: "Write it.",
                digest: Some(digest),
                allow_test_edits: true,
                snapshot: None,
            },
        ],
    );

    // Found in <workspace>/database/database.sqlite without --database.
    let output = molly(
        &workspace.path,
        &home.path,
        &[
            "bloom-contract",
            "ORDER-TOTAL",
            "--workspace-id",
            WORKSPACE_ID,
            "--branch",
            BRANCH,
            "--base-sha",
            &head,
            "--owner",
            "sifrious",
            "--name",
            "shop",
            "--acceptance-test-id",
            TEST_ID,
            "--json",
        ],
        &[("PROBE_PASSWORD", password)],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let written = std::fs::read_to_string(workspace.join(".molly/bloom-contract.json"))
        .expect("the contract");
    assert_eq!(stdout(&output), format!("{written}\n"));
    for secret in [token(), password.to_owned(), "k".repeat(44)] {
        assert!(!written.contains(&secret), "{written}");
    }
    let contract: Value = serde_json::from_str(&written).expect("a contract");
    assert_eq!(
        contract["request"],
        "Total the order. Use [redacted:github_token] and [redacted:PROBE_PASSWORD], and [redacted:APP_KEY]."
    );
    assert_eq!(contract["task_id"], "dddddddd-4444-4444-8444-000000000004");
    assert_eq!(
        contract["attempt_budget"], 5,
        "the task's settings overrides"
    );
    assert_eq!(
        contract["repository"],
        json!({"provider": "git", "owner": "sifrious", "name": "shop", "url": workspace.text()})
    );
    assert_eq!(
        contract["allowed_write_paths"],
        json!(["app/Models/Order.php"])
    );
    assert_eq!(
        contract["protected_paths"],
        json!(["tests/Feature/OrderTest.php"])
    );

    if php_runs("a_task_in_the_application_database_is_exported_with_its_request_redacted") {
        let answer = php_export(&json!({
            "task_id": "dddddddd-4444-4444-8444-000000000004",
            "request": contract["request"],
            "owner": "sifrious",
            "name": "shop",
            "workspace": workspace.text(),
            "bloom_workspace_id": WORKSPACE_ID,
            "branch": BRANCH,
            "base_sha": head,
            "paths": ["app/Models/Order.php"],
            "test_path": "tests/Feature/OrderTest.php",
            "acceptance_test_id": TEST_ID,
            "test_digest": digest,
            "attempt_budget": 5,
        }));
        assert_eq!(answer["json"], written.as_str());
    }

    // The guards of ExportBloomContract, with an explicit --database.
    let elsewhere = Temp::new("bloom-db-elsewhere");
    let database = workspace.join("database/database.sqlite");
    for (task, message) in [
        (
            "unapproved",
            "PROTECTED_TEST_MISSING: Export a Bloom contract only after the required Pest test is approved.",
        ),
        (
            "editable",
            "TEST_PROTECTED: Export a Bloom contract only for the default protected-test workflow.",
        ),
    ] {
        std::fs::remove_file(workspace.join(".molly/bloom-contract.json")).ok();
        let output = molly(
            &elsewhere.path,
            &home.path,
            &[
                "bloom-contract",
                task,
                "--workspace",
                elsewhere.text(),
                "--database",
                database.to_str().expect("utf-8"),
                "--workspace-id",
                WORKSPACE_ID,
                "--branch",
                BRANCH,
                "--base-sha",
                &head,
                "--json",
            ],
            &[],
        );
        refused(&workspace, &output, message);
    }
}

#[test]
fn a_standalone_task_is_found_when_the_database_does_not_hold_it() {
    let home = Temp::new("bloom-fallback-home");
    let (workspace, head) = demo_workspace("bloom-fallback", &home);
    std::fs::create_dir_all(workspace.join("database")).expect("database folder");
    database(&workspace.join("database/database.sqlite"), &workspace, &[]);

    let output = export(&workspace, &home, "demo-greeting", &head, &["--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let contract: Value = serde_json::from_str(&stdout(&output)).expect("a contract");
    assert_eq!(contract["task_id"], saved_task(&workspace)["id"]);
}

/// `WORKSPACE_INVALID` repeats the path it was given, so a token in it reaches the message.
#[test]
fn a_secret_in_a_failure_message_is_redacted() {
    let home = Temp::new("bloom-secret-home");
    let workspace = home.join(&token());
    let workspace = workspace.to_str().expect("utf-8");
    for json in [true, false] {
        let mut args = vec![
            "bloom-contract",
            "demo-greeting",
            "--workspace",
            workspace,
            "--workspace-id",
            WORKSPACE_ID,
        ];
        if json {
            args.push("--json");
        }
        let output = molly(&home.path, &home.path, &args, &[]);
        assert_eq!(output.status.code(), Some(1));
        let all = format!("{}{}", stdout(&output), stderr(&output));
        assert!(all.contains("WORKSPACE_INVALID: "), "{all}");
        assert!(all.contains("[redacted:github_token]"), "{all}");
        assert!(!all.contains(&token()), "{all}");
    }
}
