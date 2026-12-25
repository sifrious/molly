//! `molly-core journal` against the journals `php artisan molly:journal` wrote for the fixture in
//! `support/journal_fixture.rs` (MME-9514). The expected files are committed under
//! `tests/fixtures/task_journal/`, so this test runs without PHP. `journal_parity.rs` rewrites
//! them from PHP when `MOLLY_WRITE_GOLDENS=1` is set.

mod support;

use support::journal_fixture::{
    APPROVED, EMPTY, ENV_SECRET, Fixture, MERGED, RICH, STALE, golden_name, goldens, masked, text,
};
use support::php_oracle::{rust, summary};

/// The golden folder, the workspace-relative command arguments, and whether the first argument
/// is a `--project` flag.
fn scenarios(workspace: &str) -> Vec<(&'static str, Vec<String>)> {
    let json = |reference: &str| vec![reference.to_owned(), "--json".to_owned()];

    vec![
        ("rich_by_id_json", json(RICH)),
        ("no_runs_no_nickname_json", json(EMPTY)),
        ("approved_digest_json", json(APPROVED)),
        ("stale_approval_json", json(STALE)),
        ("merged_without_events_json", json(MERGED)),
        (
            "project_json",
            vec![
                "--project".to_owned(),
                format!("--workspace={workspace}"),
                "--json".to_owned(),
            ],
        ),
        (
            "glossary_with_old_markers",
            vec![
                "--project".to_owned(),
                format!("--workspace={workspace}"),
                "--json".to_owned(),
            ],
        ),
    ]
}

#[test]
fn rust_writes_the_journals_php_wrote() {
    let fixture = Fixture::without_php("golden").expect("the fixture builds from the schema");
    let workspace = text(&fixture.workspace).to_owned();
    let database = text(&fixture.database).to_owned();

    for (name, args) in scenarios(&workspace) {
        fixture.reset();
        if name == "glossary_with_old_markers" {
            std::fs::write(
                fixture.workspace.join(".molly/GLOSSARY.md"),
                "# Mine\n\n<!-- molly:glossary:start -->\nold\n<!-- molly:glossary:end -->\n\nAfter\n",
            )
            .expect("glossary");
        }
        let mut arguments = vec!["journal".to_owned()];
        arguments.extend(args);
        arguments.extend(["--database".to_owned(), database.clone()]);
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let output = rust(&arguments, &[("MOLLY_FIXTURE_API_TOKEN", ENV_SECRET)]);
        let (stdout, code, _) = summary(&output);
        assert_eq!(
            code,
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let folder = goldens().join(name);
        assert!(folder.is_dir(), "{name}: the golden folder is committed");
        let expected_stdout =
            std::fs::read_to_string(folder.join("stdout.txt")).expect("stdout.txt");
        assert_eq!(
            masked(&stdout).replace(&workspace, "<workspace>"),
            expected_stdout,
            "{name}: stdout"
        );

        let written = fixture.snapshot();
        for (path, (contents, _)) in &written {
            let Some(contents) = contents else { continue };
            if path.ends_with("lifecycle.jsonl") || path.ends_with("stdout.txt") {
                continue;
            }
            let expected = std::fs::read(folder.join(golden_name(path)))
                .unwrap_or_else(|_| panic!("{name}: {path} has a golden"));
            assert_eq!(
                String::from_utf8_lossy(contents),
                String::from_utf8_lossy(&expected),
                "{name}: {path}"
            );
        }
        let golden_files = written
            .keys()
            .filter(|path| !path.ends_with("lifecycle.jsonl") && written[*path].0.is_some())
            .count();
        let committed = walk(&folder);
        assert_eq!(
            committed, golden_files,
            "{name}: the golden folder holds the same number of files"
        );
    }
}

/// The files in a folder, without `stdout.txt`.
fn walk(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder)
        .expect("golden folder")
        .map(|entry| entry.expect("entry").path())
        .map(|path| {
            if path.is_dir() {
                walk(&path)
            } else {
                usize::from(path.file_name().is_some_and(|name| name != "stdout.txt"))
            }
        })
        .sum()
}

#[test]
fn the_database_comes_from_the_option_the_environment_or_the_workspace() {
    let fixture = Fixture::without_php("database").expect("the fixture builds from the schema");
    let database = text(&fixture.database).to_owned();
    let workspace = text(&fixture.workspace).to_owned();
    let before = std::fs::read(&fixture.database).expect("database");
    let environment = [("MOLLY_FIXTURE_API_TOKEN", ENV_SECRET)];
    let succeeds = |args: &[&str], envs: &[(&str, &str)]| {
        let output = rust(args, envs);
        let (stdout, code, stderr) = summary(&output);
        (stdout, code, stderr)
    };

    // DB_DATABASE, as `php artisan` reads it.
    let mut envs = environment.to_vec();
    envs.push(("DB_DATABASE", database.as_str()));
    let (stdout, code, _) = succeeds(&["journal", RICH, "--json"], &envs);
    assert_eq!(code, Some(0), "{stdout}");

    // database/database.sqlite in the workspace.
    std::fs::create_dir_all(fixture.workspace.join("database")).expect("database folder");
    std::fs::copy(
        &fixture.database,
        fixture.workspace.join("database/database.sqlite"),
    )
    .expect("copy");
    let (stdout, code, _) = succeeds(
        &[
            "journal",
            MERGED,
            &format!("--workspace={workspace}"),
            "--json",
        ],
        &environment,
    );
    assert_eq!(code, Some(0), "{stdout}");

    // An in-memory database is nobody's file, and a missing file is named.
    let mut memory = environment.to_vec();
    memory.push(("DB_DATABASE", ":memory:"));
    let (stdout, code, stderr) = succeeds(&["journal", RICH, "--json"], &memory);
    assert_eq!(code, Some(1));
    assert!(stderr.starts_with("DATABASE_UNAVAILABLE: "), "{stderr}");
    assert!(stdout.starts_with("{\"task\":\"aaaaaaaa-1111-4111-8111-000000000001\",\"status\":\"error\",\"error\":\"DATABASE_UNAVAILABLE: "), "{stdout}");
    let missing = format!("{database}.missing");
    let (_, code, stderr) = succeeds(
        &["journal", RICH, "--json", "--database", &missing],
        &environment,
    );
    assert_eq!(code, Some(1));
    assert!(stderr.contains(&missing), "{stderr}");

    assert_eq!(
        std::fs::read(&fixture.database).expect("database"),
        before,
        "the database is never written"
    );
}

#[test]
fn journal_arguments_are_checked() {
    for args in [
        &["journal", "a", "b"][..],
        &["journal", "--nope"],
        &["journal", "--workspace"],
        &["settings", "--json=1"],
        &["settings-set"],
    ] {
        let output = rust(args, &[]);
        let expected = if args == ["settings-set"] {
            Some(1)
        } else {
            Some(2)
        };
        assert_eq!(
            output.status.code(),
            expected,
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
