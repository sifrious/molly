//! `molly-core journal` against `php artisan molly:journal` (MME-9514).
//!
//! Each test builds one fixture (see `support/journal_fixture.rs`), runs the PHP command, then
//! resets the workspace and runs the Rust command on the same database. The files under
//! `.molly` must match byte for byte and by mode, and stdout, the exit code and the last stderr
//! line must match once the time of the check is masked. Without PHP and the Testbench skeleton
//! each test prints SKIPPED and passes.
//!
//! Set `MOLLY_WRITE_GOLDENS=1` to rewrite `tests/fixtures/task_journal/` from the PHP output.

mod support;

use std::path::Path;

use support::journal_fixture::{
    APPROVED, EMPTY, ENV_SECRET, Fixture, MERGED, RICH, STALE, masked, text,
};
use support::php_oracle::{oracle, php, rust, summary};

const SKIP: &str = "journal_parity";

/// Runs the PHP command and the Rust command, and compares what each prints and writes.
/// `prepare` changes the workspace after each reset, so both commands start from the same files.
fn compare(label: &str, fixture: &Fixture, repo: &Path, args: &[&str], prepare: &dyn Fn(&Fixture)) {
    let environment = fixture.environment();
    let envs: Vec<(&str, &str)> = environment
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let database = text(&fixture.database);

    fixture.reset();
    prepare(fixture);
    let mut php_envs = envs.clone();
    php_envs.extend([("DB_CONNECTION", "sqlite"), ("DB_DATABASE", database)]);
    let php_output = php(repo, "molly:journal", args, &php_envs);
    let php_files = fixture.snapshot();

    fixture.reset();
    prepare(fixture);
    let mut rust_args = vec!["journal"];
    rust_args.extend_from_slice(args);
    rust_args.extend(["--database", database]);
    let rust_output = rust(&rust_args, &envs);
    let rust_files = fixture.snapshot();

    let (php_out, php_code, php_err) = summary(&php_output);
    let (rust_out, rust_code, rust_err) = summary(&rust_output);
    assert_eq!(
        masked(&rust_out),
        masked(&php_out),
        "{label}: stdout differs"
    );
    assert_eq!(rust_code, php_code, "{label}: exit code differs");
    assert_eq!(rust_err, php_err, "{label}: stderr line differs");
    assert_eq!(
        rust_files.keys().collect::<Vec<_>>(),
        php_files.keys().collect::<Vec<_>>(),
        "{label}: the files differ"
    );
    for (path, expected) in &php_files {
        let actual = rust_files.get(path).expect("same keys");
        assert_eq!(actual.1, expected.1, "{label}: mode of {path}");
        assert_eq!(
            actual.0.as_deref().map(String::from_utf8_lossy),
            expected.0.as_deref().map(String::from_utf8_lossy),
            "{label}: contents of {path}"
        );
    }

    if std::env::var_os("MOLLY_WRITE_GOLDENS").is_some()
        && php_code == Some(0)
        && GOLDENS.contains(&label)
    {
        write_goldens(label, &php_files, &php_out, text(&fixture.workspace));
    }
}

/// The scenarios whose PHP output is kept in `tests/fixtures/task_journal/`.
const GOLDENS: [&str; 7] = [
    "rich by id, json",
    "no runs, no nickname, json",
    "approved digest, json",
    "stale approval, json",
    "merged without events, json",
    "project, json",
    "glossary with old markers",
];

/// Keeps what PHP wrote, so `journal_golden.rs` can check Rust without PHP.
fn write_goldens(
    label: &str,
    files: &std::collections::BTreeMap<String, (Option<Vec<u8>>, u32)>,
    stdout: &str,
    workspace: &str,
) {
    let folder =
        support::journal_fixture::goldens().join(label.replace([' ', ','], "_").replace("__", "_"));
    let _ = std::fs::remove_dir_all(&folder);
    for (path, (contents, _)) in files {
        let Some(contents) = contents else { continue };
        if path.ends_with("lifecycle.jsonl") {
            continue;
        }
        let target = folder.join(support::journal_fixture::golden_name(path));
        std::fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        std::fs::write(target, contents).expect("golden");
    }
    std::fs::create_dir_all(&folder).expect("mkdir");
    std::fs::write(
        folder.join("stdout.txt"),
        masked(stdout).replace(workspace, "<workspace>"),
    )
    .expect("stdout");
}

fn nothing(_: &Fixture) {}

fn fixture(repo: &Path, label: &str) -> Option<Fixture> {
    let built = Fixture::new(repo, label);
    assert!(
        built.is_some(),
        "the PHP migrations should build the fixture database"
    );

    built
}

#[test]
fn each_task_journal_matches_php() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "task") else {
        return;
    };
    for (name, reference) in [
        ("rich by id", RICH),
        ("rich by nickname", "rich-task"),
        ("rich by messy nickname", "  RICH-Task\n"),
        (
            "rich by upper case id",
            "AAAAAAAA-1111-4111-8111-000000000001",
        ),
        ("no runs, no nickname", EMPTY),
        ("approved digest", APPROVED),
        ("stale approval", STALE),
        ("merged without events", MERGED),
    ] {
        compare(
            &format!("{name}, json"),
            &fixture,
            &repo,
            &[reference, "--json"],
            &nothing,
        );
        compare(
            &format!("{name}, human"),
            &fixture,
            &repo,
            &[reference],
            &nothing,
        );
    }
}

#[test]
fn task_option_order_and_workspace_flags_do_not_matter() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "options") else {
        return;
    };
    let workspace = format!("--workspace={}", text(&fixture.workspace));
    compare(
        "flags first",
        &fixture,
        &repo,
        &["--json", &workspace, RICH],
        &nothing,
    );
}

#[test]
fn project_journal_and_glossary_match_php() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "project") else {
        return;
    };
    let workspace = format!("--workspace={}", text(&fixture.workspace));
    compare(
        "project, json",
        &fixture,
        &repo,
        &["--project", &workspace, "--json"],
        &nothing,
    );
    compare(
        "project, human",
        &fixture,
        &repo,
        &["--project", &workspace],
        &nothing,
    );
    compare(
        "project with a task, json",
        &fixture,
        &repo,
        &["--project", "approved-task", "--json"],
        &nothing,
    );
    compare(
        "project with a task, human",
        &fixture,
        &repo,
        &["--project", "approved-task"],
        &nothing,
    );
}

#[test]
fn the_glossary_keeps_what_people_wrote_outside_the_markers() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "glossary") else {
        return;
    };
    let workspace = format!("--workspace={}", text(&fixture.workspace));
    let args = ["--project", workspace.as_str(), "--json"];
    let write = |contents: &'static str| {
        move |fixture: &Fixture| {
            std::fs::write(fixture.workspace.join(".molly/GLOSSARY.md"), contents)
                .expect("glossary");
        }
    };
    compare(
        "glossary with user text",
        &fixture,
        &repo,
        &args,
        &write("# Mine\n\nCustom: term\n"),
    );
    compare(
        "glossary with old markers",
        &fixture,
        &repo,
        &args,
        &write(
            "# Mine\n\n<!-- molly:glossary:start -->\nold\n<!-- molly:glossary:end -->\n\nAfter\n",
        ),
    );
    compare("empty glossary", &fixture, &repo, &args, &write(""));
    compare(
        "glossary without a final newline",
        &fixture,
        &repo,
        &args,
        &write("x"),
    );
    compare(
        "repeated start marker",
        &fixture,
        &repo,
        &args,
        &write(
            "<!-- molly:glossary:start -->\n<!-- molly:glossary:start -->\n<!-- molly:glossary:end -->",
        ),
    );
    compare(
        "end before start",
        &fixture,
        &repo,
        &args,
        &write("<!-- molly:glossary:end -->\n<!-- molly:glossary:start -->"),
    );
    compare(
        "only an end marker",
        &fixture,
        &repo,
        &args,
        &write("<!-- molly:glossary:end -->"),
    );
    compare(
        "non utf-8 glossary",
        &fixture,
        &repo,
        &args,
        &|fixture: &Fixture| {
            std::fs::write(
                fixture.workspace.join(".molly/GLOSSARY.md"),
                b"\xff\xfe user\n",
            )
            .expect("glossary");
        },
    );
}

#[test]
fn the_glossary_links_the_source_that_the_workspace_has() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "source") else {
        return;
    };
    let workspace = format!("--workspace={}", text(&fixture.workspace));
    let args = ["--project", workspace.as_str(), "--json"];
    compare(
        "vendor copy of the package",
        &fixture,
        &repo,
        &args,
        &|fixture: &Fixture| {
            let source = fixture.workspace.join("vendor/sifrious/molly/src/Journal");
            std::fs::create_dir_all(&source).expect("vendor");
            std::fs::write(source.join("JournalRenderer.php"), "<?php").expect("file");
        },
    );
    compare(
        "the package itself",
        &fixture,
        &repo,
        &args,
        &|fixture: &Fixture| {
            std::fs::create_dir_all(fixture.workspace.join("src/Journal")).expect("src");
            std::fs::write(
                fixture.workspace.join("src/Journal/JournalRenderer.php"),
                "<?php",
            )
            .expect("file");
            std::fs::write(
                fixture.workspace.join("composer.json"),
                r#"{"name":"sifrious/molly"}"#,
            )
            .expect("composer");
        },
    );
    compare(
        "another package with the file",
        &fixture,
        &repo,
        &args,
        &|fixture: &Fixture| {
            std::fs::create_dir_all(fixture.workspace.join("src/Journal")).expect("src");
            std::fs::write(
                fixture.workspace.join("src/Journal/JournalRenderer.php"),
                "<?php",
            )
            .expect("file");
            std::fs::write(
                fixture.workspace.join("composer.json"),
                r#"{"name":"acme/other"}"#,
            )
            .expect("composer");
        },
    );
}

#[test]
fn the_gitignore_of_molly_is_kept_and_extended_like_php() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "gitignore") else {
        return;
    };
    for (label, contents) in [
        ("lines without a star", "node_modules\n"),
        ("no final newline", "a"),
        ("already ending in a star", "a\n*"),
        ("star with a line break", "a\n*\r\n"),
        ("empty file", ""),
        ("star in the middle", "*\nb\n"),
    ] {
        compare(
            &format!("gitignore: {label}"),
            &fixture,
            &repo,
            &[RICH, "--json"],
            &|fixture: &Fixture| {
                std::fs::write(fixture.workspace.join(".molly/.gitignore"), contents)
                    .expect("gitignore");
            },
        );
    }
}

#[test]
fn failures_print_the_same_documents_and_leave_the_same_files() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "failures") else {
        return;
    };
    let missing = format!("--workspace={}", text(&fixture.root.join("missing")));
    let present = format!("--workspace={}", text(&fixture.workspace));
    compare(
        "unknown task, json",
        &fixture,
        &repo,
        &["nope", "--json"],
        &nothing,
    );
    compare("unknown task, human", &fixture, &repo, &["nope"], &nothing);
    compare("no task, json", &fixture, &repo, &["--json"], &nothing);
    compare("no task, human", &fixture, &repo, &[], &nothing);
    compare(
        "project with an unknown task",
        &fixture,
        &repo,
        &["--project", "nope", "--json"],
        &nothing,
    );
    compare(
        "project in a missing workspace",
        &fixture,
        &repo,
        &["--project", &missing, "--json"],
        &nothing,
    );
    compare(
        "project in a missing workspace, human",
        &fixture,
        &repo,
        &["--project", &missing],
        &nothing,
    );
    compare(
        "project in a file",
        &fixture,
        &repo,
        &["--project", "--workspace=/etc/hosts", "--json"],
        &nothing,
    );

    compare(
        "a linked .molly folder",
        &fixture,
        &repo,
        &[RICH, "--json"],
        &|fixture: &Fixture| {
            let outside = fixture.root.join("outside");
            std::fs::create_dir_all(&outside).expect("outside");
            std::fs::remove_dir_all(fixture.workspace.join(".molly")).expect("remove");
            std::os::unix::fs::symlink(&outside, fixture.workspace.join(".molly")).expect("link");
        },
    );
    compare(
        "a linked journal folder",
        &fixture,
        &repo,
        &[RICH, "--json"],
        &|fixture: &Fixture| {
            let outside = fixture.root.join("outside-journal");
            std::fs::create_dir_all(&outside).expect("outside");
            std::os::unix::fs::symlink(&outside, fixture.workspace.join(".molly/journal"))
                .expect("link");
        },
    );
    compare(
        "a file where the journal folder goes",
        &fixture,
        &repo,
        &[RICH, "--json"],
        &|fixture: &Fixture| {
            std::fs::write(fixture.workspace.join(".molly/journal"), "x").expect("file");
        },
    );
    compare(
        "a linked journal file",
        &fixture,
        &repo,
        &[RICH, "--json"],
        &|fixture: &Fixture| {
            std::fs::create_dir_all(fixture.workspace.join(".molly/journal")).expect("dir");
            let target = fixture.root.join("target.md");
            std::fs::write(&target, "x").expect("target");
            std::os::unix::fs::symlink(
                &target,
                fixture.workspace.join(format!(".molly/journal/{RICH}.md")),
            )
            .expect("link");
        },
    );
    compare(
        "a hard linked journal file",
        &fixture,
        &repo,
        &[RICH, "--json"],
        &|fixture: &Fixture| {
            std::fs::create_dir_all(fixture.workspace.join(".molly/journal")).expect("dir");
            let target = fixture.root.join("hard.md");
            std::fs::write(&target, "x").expect("target");
            std::fs::hard_link(
                &target,
                fixture.workspace.join(format!(".molly/journal/{RICH}.md")),
            )
            .expect("link");
        },
    );
    compare(
        "a hard linked project journal",
        &fixture,
        &repo,
        &["--project", &present, "--json"],
        &|fixture: &Fixture| {
            let target = fixture.root.join("hard-project.md");
            std::fs::write(&target, "x").expect("target");
            std::fs::hard_link(&target, fixture.workspace.join(".molly/JOURNAL.md")).expect("link");
        },
    );
    compare(
        "a directory where JOURNAL.md goes",
        &fixture,
        &repo,
        &["--project", &present, "--json"],
        &|fixture: &Fixture| {
            std::fs::create_dir_all(fixture.workspace.join(".molly/JOURNAL.md")).expect("dir");
        },
    );
    compare(
        "a linked gitignore",
        &fixture,
        &repo,
        &[RICH, "--json"],
        &|fixture: &Fixture| {
            let target = fixture.root.join("ignore-target");
            std::fs::write(&target, "x").expect("target");
            std::os::unix::fs::symlink(&target, fixture.workspace.join(".molly/.gitignore"))
                .expect("link");
        },
    );
    compare(
        "an existing task journal is replaced",
        &fixture,
        &repo,
        &[RICH, "--json"],
        &|fixture: &Fixture| {
            std::fs::create_dir_all(fixture.workspace.join(".molly/journal")).expect("dir");
            std::fs::write(
                fixture.workspace.join(format!(".molly/journal/{RICH}.md")),
                "old",
            )
            .expect("old");
        },
    );
}

#[test]
fn a_task_in_a_workspace_that_is_gone_fails_like_php() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "gone") else {
        return;
    };
    let connection = rusqlite::Connection::open(&fixture.database).expect("database");
    connection
        .execute(
            "update molly_tasks set workspace = ?1 where id = ?2",
            rusqlite::params![text(&fixture.root.join("gone")), RICH],
        )
        .expect("update");
    compare(
        "workspace gone",
        &fixture,
        &repo,
        &[RICH, "--json"],
        &nothing,
    );
    compare(
        "project with a task in a gone workspace",
        &fixture,
        &repo,
        &["--project", RICH, "--json"],
        &nothing,
    );
}

#[test]
fn a_bad_lifecycle_row_stops_the_export_like_php() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "badrow") else {
        return;
    };
    let connection = rusqlite::Connection::open(&fixture.database).expect("database");
    connection
        .execute(
            "insert into molly_lifecycle_events (event_id, workspace, type, task_id, run_id, occurred_at, payload) values ('not-a-uuid', ?1, 'created', ?2, null, '2026-12-01T10:00:00Z', '{}')",
            rusqlite::params![text(&fixture.workspace), EMPTY],
        )
        .expect("insert");
    compare(
        "bad event id in the workspace",
        &fixture,
        &repo,
        &[EMPTY, "--json"],
        &nothing,
    );
    let workspace = format!("--workspace={}", text(&fixture.workspace));
    compare(
        "bad event id in the project",
        &fixture,
        &repo,
        &["--project", &workspace, "--json"],
        &nothing,
    );
}

#[test]
fn secrets_are_redacted_before_the_text_is_escaped() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "secrets") else {
        return;
    };
    compare("rich task", &fixture, &repo, &[RICH, "--json"], &nothing);
    let output = rust(
        &[
            "journal",
            RICH,
            "--json",
            "--database",
            text(&fixture.database),
        ],
        &[("MOLLY_FIXTURE_API_TOKEN", ENV_SECRET)],
    );
    assert_eq!(output.status.code(), Some(0));
    let journal =
        std::fs::read_to_string(fixture.workspace.join(format!(".molly/journal/{RICH}.md")))
            .expect("journal");
    for secret in [
        ENV_SECRET,
        "tok\\_en\\*val\\_ue\\_1234",
        "hunter2",
        "sk-FIXTURE",
        "AKIAIOSFODNN7EXAMPLE",
        "eyJhbGci",
    ] {
        assert!(!journal.contains(secret), "{secret} reached the journal");
    }
    for marker in [
        "[redacted:MOLLY_FIXTURE_API_TOKEN]",
        "[redacted:MOLLY_FIXTURE_DB_PASSWORD]",
        "[redacted:api_key]",
        "[redacted:aws_access_key]",
        "[redacted:jwt]",
        "[redacted:github_token]",
    ] {
        assert!(
            journal.contains(
                &marker
                    .replace('[', "\\[")
                    .replace(']', "\\]")
                    .replace('_', "\\_")
            ),
            "{marker} is missing from the journal"
        );
    }
}

#[test]
fn a_report_section_of_the_wrong_type_fails_like_php() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "wrongtype") else {
        return;
    };
    let connection = rusqlite::Connection::open(&fixture.database).expect("database");
    let workspace = format!("--workspace={}", text(&fixture.workspace));
    for (label, report) in [
        ("probes", r#"{"complexity_after":{"probes":"str"}}"#),
        (
            "metrics",
            r#"{"complexity_before":{"probes":[{"metrics":5}]}}"#,
        ),
        ("findings", r#"{"review":{"findings":true}}"#),
        ("causes", r#"{"authored_test":{"causes":1.5}}"#),
        ("tests", r#"{"authored_test":{"causes":[{"tests":"x"}]}}"#),
    ] {
        connection
            .execute(
                "update molly_runs set report = ?1 where id = 'bbbbbbbb-0000-4000-8000-000000000003'",
                [report],
            )
            .expect("update");
        compare(
            &format!("wrong {label}, task"),
            &fixture,
            &repo,
            &[RICH, "--json"],
            &nothing,
        );
        compare(
            &format!("wrong {label}, project"),
            &fixture,
            &repo,
            &["--project", &workspace, "--json"],
            &nothing,
        );
    }
}

#[test]
fn journal_summaries_use_the_current_recorded_pr_and_only_its_merge() {
    let Some(repo) = oracle(SKIP) else { return };
    let Some(fixture) = fixture(&repo, "canonical-pr") else {
        return;
    };
    let db = rusqlite::Connection::open(&fixture.database).expect("database");
    let current = "https://github.com/o/r/pull/21";
    let stale = "https://github.com/o/r/pull/2";
    let sha = "ABCDEFABCDEFABCDEFABCDEFABCDEFABCDEFABCD";
    for (id, kind, url, object_id) in [
        (101, "pull_request_opened", current, None),
        (102, "merged", current, Some(sha)),
        (
            103,
            "merged",
            stale,
            Some("2222222222222222222222222222222222222222"),
        ),
        (
            104,
            "pull_request_opened",
            "https://github.com/o/r/pull/22?query=1",
            None,
        ),
    ] {
        let payload = serde_json::json!({"url": url, "sha": object_id}).to_string();
        db.execute(
            "insert into molly_lifecycle_events (event_id, workspace, type, task_id, run_id, occurred_at, payload) values (?1, ?2, ?3, ?4, null, '2026-12-02T10:00:00Z', ?5)",
            rusqlite::params![format!("e0000000-0000-4000-8000-{id:012}"), text(&fixture.workspace), kind, RICH, payload],
        ).expect("record fixture event");
    }
    let workspace_arg = format!("--workspace={}", text(&fixture.workspace));
    for (args, journal) in [
        (vec![RICH, "--json"], format!(".molly/journal/{RICH}.md")),
        (
            vec!["--project", &workspace_arg, "--json"],
            ".molly/JOURNAL.md".to_owned(),
        ),
    ] {
        compare("current recorded PR", &fixture, &repo, &args, &nothing);
        let markdown = std::fs::read_to_string(fixture.workspace.join(journal)).expect("journal");
        assert!(markdown.contains(r"- Recorded pull request: https://github\.com/o/r/pull/21"));
        assert!(markdown.contains(&format!(
            "- Recorded merge SHA: {}",
            sha.to_ascii_lowercase()
        )));
        assert!(
            !markdown.contains("- Recorded merge SHA: 2222222222222222222222222222222222222222")
        );
    }
}
