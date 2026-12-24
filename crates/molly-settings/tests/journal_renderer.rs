//! `JournalRenderer` and `JournalWriter` edge cases. The comparison with PHP, including the
//! rendered journals of a fixture run set, is `crates/molly-core/tests/journal_parity.rs`.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use molly_settings::{
    Expected, JournalRenderer, JournalWriter, SourceLink, escape, quote, sha256_hex,
};
use serde_json::{Value, json};

fn folder(label: &str) -> String {
    let path: PathBuf = std::env::temp_dir()
        .canonicalize()
        .expect("temp")
        .join(format!(
            "molly-journal-writer-{label}-{}",
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("folder");

    path.to_string_lossy().into_owned()
}

#[test]
fn escape_covers_scalars_and_hides_everything_else() {
    assert_eq!(escape(Some(&json!("a_b"))), "a\\_b");
    assert_eq!(escape(Some(&json!(true))), "yes");
    assert_eq!(escape(Some(&json!(false))), "no");
    assert_eq!(escape(Some(&json!(12))), "12");
    assert_eq!(escape(Some(&json!(-1.5))), "\\-1\\.5");
    assert_eq!(escape(Some(&json!(3.0))), "3");
    assert_eq!(escape(Some(&json!([1]))), "Not recorded");
    assert_eq!(escape(Some(&json!({"a": 1}))), "Not recorded");
    assert_eq!(escape(Some(&Value::Null)), "Not recorded");
    assert_eq!(escape(None), "Not recorded");
}

#[test]
fn quote_prefixes_every_line_and_needs_a_string() {
    assert_eq!(quote(Some(&json!("a\r\nb\rc\n"))), "> a\n> b\n> c\n> ");
    assert_eq!(quote(Some(&json!(""))), "> ");
    assert_eq!(quote(Some(&json!(5))), "> Not recorded");
    assert_eq!(quote(None), "> Not recorded");
}

#[test]
fn an_empty_task_and_an_empty_project_render_their_placeholders() {
    let renderer = JournalRenderer;
    let task = renderer.render_task(&json!({})).expect("renders");
    assert!(
        task.contains("- Task UUID: Not recorded\n- Nickname: Unnamed\n"),
        "{task}"
    );
    assert!(task.contains("- Stop requested: No\n"), "{task}");
    assert!(
        task.contains("- Test protection: protected\n- Approved test digest: none\n"),
        "{task}"
    );
    assert!(
        task.ends_with("## Attempts\n\nNo attempts recorded.\n"),
        "{task}"
    );
    assert!(
        renderer
            .render_project(&json!([]))
            .expect("renders")
            .ends_with("No tasks recorded.\n")
    );
}

#[test]
fn an_attempt_entry_keeps_its_heading_and_gains_the_task_identity() {
    let entry = json!({"kind": "attempt", "number": 2, "task_id": "t", "nickname": "n", "run": {"id": "r", "status": "failed"}});
    let lines = JournalRenderer.project_entry(&entry).expect("renders");
    assert_eq!(lines.first().map(String::as_str), Some("## Attempt 2"));
    assert_eq!(lines.get(2).map(String::as_str), Some("- Task UUID: t"));
    assert_eq!(lines.get(3).map(String::as_str), Some("- Nickname: n"));
    assert_eq!(lines.get(4).map(String::as_str), Some("- Run UUID: r"));
}

#[test]
fn an_empty_findings_list_says_so() {
    let lines = JournalRenderer
        .review(&json!({"findings": []}))
        .expect("renders");
    assert!(lines.iter().any(|line| line == "No findings recorded."));
    let error = JournalRenderer
        .review(&json!({"findings": "none"}))
        .expect_err("a string is not a list");
    assert_eq!(
        error.0,
        "foreach() argument must be of type array|object, string given"
    );
}

#[test]
fn the_managed_glossary_is_replaced_and_the_rest_is_kept() {
    let renderer = JournalRenderer;
    let link = SourceLink {
        kind: "package_source",
        reference: "package:sifrious/molly/src/Journal/JournalRenderer.php".to_owned(),
    };
    let fresh = String::from_utf8(
        renderer
            .replace_managed_glossary(b"", Some(&link))
            .expect("fresh"),
    )
    .expect("utf-8");
    assert!(
        fresh.starts_with("# Project glossary\n\n<!-- molly:glossary:start -->\n## Molly terms\n"),
        "{fresh}"
    );
    assert!(fresh.ends_with("<!-- molly:glossary:end -->\n"));
    assert!(fresh.contains("- Handoff: A bounded envelope for a child Bloom workspace."));
    assert!(fresh.contains(" Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`\n"));

    let edited = format!(
        "before\n{}\nafter\n",
        fresh.replace("# Project glossary", "x")
    );
    let replaced = renderer
        .replace_managed_glossary(edited.as_bytes(), Some(&link))
        .expect("replaced");
    assert_eq!(String::from_utf8(replaced).expect("utf-8"), edited);

    for broken in [
        "<!-- molly:glossary:start -->",
        "<!-- molly:glossary:end -->",
        "<!-- molly:glossary:start --><!-- molly:glossary:start --><!-- molly:glossary:end -->",
        "<!-- molly:glossary:end --><!-- molly:glossary:start -->",
    ] {
        let error = renderer
            .replace_managed_glossary(broken.as_bytes(), None)
            .expect_err(broken);
        assert_eq!(
            error.0,
            "JOURNAL_WRITE_FAILED: The Molly glossary section markers are incomplete or repeated. Repair the markers before exporting."
        );
    }

    let linked = SourceLink {
        kind: "source",
        reference: "src/Journal/JournalRenderer.php".to_owned(),
    };
    assert!(renderer.glossary_copy(Some(&linked)).contains(
        " Source: [src/Journal/JournalRenderer.php](../src/Journal/JournalRenderer.php)\n"
    ));
    assert!(!renderer.glossary_copy(None).contains("Source:"));
}

#[test]
fn the_writer_creates_private_files_and_refuses_links() {
    let root = folder("links");
    let writer = JournalWriter;
    writer.prepare_molly_directory(&root).expect("prepared");
    let molly = format!("{root}/.molly");
    assert_eq!(
        std::fs::metadata(&molly).expect("dir").permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::read_to_string(format!("{molly}/.gitignore")).expect("ignore"),
        "*\n"
    );
    assert_eq!(
        std::fs::metadata(format!("{molly}/.gitignore"))
            .expect("file")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    let path = format!("{molly}/journal/a.md");
    writer
        .replace_file(&path, b"one", &Expected::Absent)
        .expect("new file");
    writer
        .replace_file(&path, b"two", &Expected::Hash(sha256_hex(b"one")))
        .expect("same hash");
    assert_eq!(std::fs::read_to_string(&path).expect("file"), "two");

    for expected in [Expected::Absent, Expected::Hash(sha256_hex(b"one"))] {
        let error = writer
            .replace_file(&path, b"three", &expected)
            .expect_err("changed");
        assert_eq!(
            error.0,
            "JOURNAL_WRITE_FAILED: The existing file changed during export."
        );
    }
    assert_eq!(std::fs::read_to_string(&path).expect("file"), "two");
    let names: Vec<_> = std::fs::read_dir(format!("{molly}/journal"))
        .expect("dir")
        .collect();
    assert_eq!(names.len(), 1, "the temporary file is removed");

    std::os::unix::fs::symlink("/etc/hosts", format!("{molly}/journal/link.md")).expect("link");
    let error = writer
        .replace_file(&format!("{molly}/journal/link.md"), b"x", &Expected::Skip)
        .expect_err("link");
    assert_eq!(
        error.0,
        "JOURNAL_PATH_INVALID: The journal destination must be a regular file without links."
    );

    std::fs::hard_link(&path, format!("{molly}/journal/hard.md")).expect("hard link");
    assert!(
        writer.validate_file(&path).is_err(),
        "two links to one file"
    );

    std::os::unix::fs::symlink(&root, format!("{molly}/loop")).expect("dir link");
    let error = writer
        .ensure_directory(&format!("{molly}/loop"))
        .expect_err("dir link");
    assert_eq!(
        error.0,
        "JOURNAL_PATH_INVALID: Journal directories must be real directories, not links or files."
    );
}

#[test]
fn a_gitignore_ends_with_a_star_without_losing_lines() {
    for (existing, expected) in [
        ("node_modules\n", "node_modules\n*\n"),
        ("a", "a\n*\n"),
        ("", "\n*\n"),
        ("a\n*", "a\n*"),
        ("a\n*\r\n", "a\n*\r\n"),
        ("*\nb\n", "*\nb\n*\n"),
    ] {
        let root = folder("ignore");
        std::fs::create_dir_all(format!("{root}/.molly")).expect(".molly");
        std::fs::write(format!("{root}/.molly/.gitignore"), existing).expect("file");
        JournalWriter
            .prepare_molly_directory(&root)
            .expect("prepared");
        assert_eq!(
            std::fs::read_to_string(format!("{root}/.molly/.gitignore")).expect("ignore"),
            expected,
            "{existing:?}"
        );
    }
}

#[test]
fn a_linked_molly_folder_is_reported_as_an_escape() {
    let root = folder("escape");
    let outside = folder("escape-outside");
    std::os::unix::fs::symlink(&outside, format!("{root}/.molly")).expect("link");
    let error = JournalWriter
        .prepare_molly_directory(&root)
        .expect_err("escape");
    assert!(
        error.0.starts_with(&format!(
            "WORKSPACE_PATH_ESCAPE: {root}/.molly is a symbolic link to {outside}."
        )),
        "{}",
        error.0
    );

    let error = JournalWriter
        .prepare_molly_directory(&format!("{root}/missing"))
        .expect_err("missing");
    assert_eq!(
        error.0,
        format!(
            "WORKSPACE_INVALID: {root}/missing is not an existing directory. Pass --workspace with your Laravel project root."
        )
    );
}

#[test]
fn a_section_of_the_wrong_type_stops_the_render_as_php_does() {
    let renderer = JournalRenderer;
    for (report, kind) in [
        (json!({"complexity_before": {"probes": "str"}}), "string"),
        (
            json!({"complexity_before": {"probes": [{"metrics": 5}]}}),
            "int",
        ),
        (
            json!({"complexity_before": {"probes": [{"metrics": 1.5}]}}),
            "float",
        ),
        (json!({"complexity_after": {"probes": true}}), "true"),
        (json!({"authored_test": {"causes": false}}), "false"),
        (
            json!({"authored_test": {"causes": [{"tests": "x"}]}}),
            "string",
        ),
    ] {
        let run = json!({"report": report});
        let error = renderer.attempt(&run, 1).expect_err("refused");
        assert_eq!(
            error.0,
            format!("foreach() argument must be of type array|object, {kind} given")
        );
    }
    let lines = renderer.attempt(
        &json!({"report": {"complexity_before": {"probes": []}, "review": {"findings": null}}}),
        1,
    );
    assert!(lines.is_ok(), "an empty list and a null are fine");
}
