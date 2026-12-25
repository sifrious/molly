//! `molly-core settings` and `settings-set` against `php artisan molly:settings` and
//! `molly:settings-set` (MME-9514): the same stdout bytes, exit codes, stderr lines and
//! `settings.json` files, with PHP writing for Rust to read and Rust writing for PHP to read.
//! Without PHP and the Testbench skeleton each test prints SKIPPED and passes.

mod support;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use support::php_oracle::{assert_same_with, oracle, php, rust};

static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A fresh Molly home that does not exist yet.
fn home(label: &str) -> PathBuf {
    let number = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let base = std::env::temp_dir()
        .canonicalize()
        .expect("temp dir")
        .join(format!(
            "molly-settings-{label}-{}-{number}",
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&base);

    base
}

/// The file with its `updated_at` line removed, since the time differs between two writes.
fn without_time(path: &Path) -> String {
    std::fs::read_to_string(path)
        .expect("settings.json")
        .lines()
        .filter(|line| !line.contains("\"updated_at\""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn env_of<'a>(home: &'a Path, extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut envs = vec![("MOLLY_HOME", home.to_str().expect("utf-8 path"))];
    envs.extend_from_slice(extra);

    envs
}

/// Runs one command in PHP with `php_home` and in Rust with `rust_home`, and compares them with
/// the home path removed from the output.
fn compare(
    label: &str,
    repo: &Path,
    command: (&str, &str),
    args: &[&str],
    php_home: &Path,
    rust_home: &Path,
) {
    compare_with(label, repo, command, args, php_home, rust_home, &[]);
}

fn compare_with(
    label: &str,
    repo: &Path,
    command: (&str, &str),
    args: &[&str],
    php_home: &Path,
    rust_home: &Path,
    extra: &[(&str, &str)],
) {
    let php_output = php(repo, command.0, args, &env_of(php_home, extra));
    let rust_output = rust(&[&[command.1], args].concat(), &env_of(rust_home, extra));
    let (php_text, rust_text) = (
        php_home.to_str().expect("utf-8").to_owned(),
        rust_home.to_str().expect("utf-8").to_owned(),
    );
    // PHP's output names its home and Rust's names its own: compare both with one placeholder.
    let both = move |text: &str| {
        text.replace(&php_text, "<home>")
            .replace(&rust_text, "<home>")
    };
    assert_same_with(label, &php_output, &rust_output, &both);
}

#[test]
fn settings_json_matches_php_for_defaults_and_saved_values() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    let (a, b) = (home("defaults-php"), home("defaults-rust"));
    compare(
        "defaults",
        &repo,
        ("molly:settings", "settings"),
        &["--json"],
        &a,
        &b,
    );

    // The same saved file, read by both.
    let shared = home("saved");
    let patch = r#"{"loop":{"max_iterations":5,"timeout_seconds":"slow"},"runtime":{"agent":"ollama","model":"qwen/é-3"},"usage":{"allow_metered":true,"claude_code_dir":"~/x"}}"#;
    let wrote = php(
        &repo,
        "molly:settings-set",
        &["--json", &format!("--patch={patch}")],
        &env_of(&shared, &[]),
    );
    assert_eq!(
        wrote.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&wrote.stderr)
    );
    compare(
        "saved",
        &repo,
        ("molly:settings", "settings"),
        &["--json"],
        &shared,
        &shared,
    );
    compare(
        "saved, human output",
        &repo,
        ("molly:settings", "settings"),
        &[],
        &shared,
        &shared,
    );
}

#[test]
fn php_writes_and_rust_reads_then_rust_writes_and_php_reads() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    let home = home("roundtrip");
    let envs = env_of(&home, &[]);

    // PHP writes, Rust reads.
    let first = php(
        &repo,
        "molly:settings-set",
        &["--json", r#"--patch={"loop":{"max_iterations":7}}"#],
        &envs,
    );
    assert_eq!(first.status.code(), Some(0));
    let php_view = php(&repo, "molly:settings", &["--json"], &envs);
    let rust_view = rust(&["settings", "--json"], &envs);
    assert_eq!(
        rust_view.stdout, php_view.stdout,
        "Rust reads what PHP wrote"
    );

    // Rust writes, PHP reads.
    let second = rust(
        &[
            "settings-set",
            "--json",
            r#"--patch={"runtime":{"agent":"amp"},"usage":{"local_min_free_gb":2.5}}"#,
        ],
        &envs,
    );
    assert_eq!(
        second.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let php_view = php(&repo, "molly:settings", &["--json"], &envs);
    let rust_view = rust(&["settings", "--json"], &envs);
    assert_eq!(
        php_view.stdout, rust_view.stdout,
        "PHP reads what Rust wrote"
    );
    let view: serde_json::Value = serde_json::from_slice(&php_view.stdout).expect("JSON");
    assert_eq!(view["settings"]["loop"]["max_iterations"], 7);
    assert_eq!(view["settings"]["runtime"]["agent"], "amp");
    assert_eq!(view["settings"]["usage"]["local_min_free_gb"], 2.5);
    assert_eq!(
        view["effective"]["runtime"]["model"],
        serde_json::Value::Null
    );
}

#[test]
fn both_write_the_same_file_and_modes() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    for (label, patch) in [
        (
            "nested",
            r#"{"loop":{"max_iterations":9},"runtime":{"model":"a/b é 😀"}}"#,
        ),
        ("empty", "{}"),
        ("list", "[]"),
        ("float", r#"{"usage":{"local_min_free_gb":1.0}}"#),
    ] {
        let (php_home, rust_home) = (
            home(&format!("{label}-php")),
            home(&format!("{label}-rust")),
        );
        compare(
            label,
            &repo,
            ("molly:settings-set", "settings-set"),
            &["--json", &format!("--patch={patch}")],
            &php_home,
            &rust_home,
        );
        assert_eq!(
            without_time(&rust_home.join("settings.json")),
            without_time(&php_home.join("settings.json")),
            "{label}: settings.json differs"
        );
        for path in [&php_home, &rust_home] {
            let file = std::fs::metadata(path.join("settings.json"))
                .expect("file")
                .permissions()
                .mode()
                & 0o777;
            let folder = std::fs::metadata(path)
                .expect("folder")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!((file, folder), (0o600, 0o700), "{label}: modes of {path:?}");
        }
        let (php_home, rust_home) = (
            home(&format!("{label}-php-human")),
            home(&format!("{label}-rust-human")),
        );
        compare(
            &format!("{label}, human output"),
            &repo,
            ("molly:settings-set", "settings-set"),
            &[&format!("--patch={patch}")],
            &php_home,
            &rust_home,
        );
    }
}

#[test]
fn a_second_patch_merges_into_the_saved_file_like_php() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    let (php_home, rust_home) = (home("merge-php"), home("merge-rust"));
    for patch in [
        r#"{"loop":{"max_iterations":9}}"#,
        r#"{"loop":{"timeout_seconds":30},"runtime":{"model":"m"}}"#,
        r#"{"loop":null}"#,
    ] {
        compare(
            patch,
            &repo,
            ("molly:settings-set", "settings-set"),
            &["--json", &format!("--patch={patch}")],
            &php_home,
            &rust_home,
        );
        assert_eq!(
            without_time(&rust_home.join("settings.json")),
            without_time(&php_home.join("settings.json")),
            "{patch}"
        );
    }
}

#[test]
fn refusals_match_php_including_stderr() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    let cases: [(&str, Vec<&str>); 9] = [
        ("unknown key", vec!["--json", r#"--patch={"nope":1}"#]),
        (
            "unknown nested key",
            vec!["--json", r#"--patch={"loop":{"max_iteratons":1}}"#],
        ),
        ("list patch", vec!["--json", "--patch=[1]"]),
        ("missing patch", vec!["--json"]),
        ("blank patch", vec!["--json", "--patch=  "]),
        ("not json", vec!["--json", "--patch=[oops"]),
        ("scalar", vec!["--json", "--patch=5"]),
        ("not json, human output", vec!["--patch={bad"]),
        ("unknown key, human output", vec![r#"--patch={"x":1}"#]),
    ];
    for (label, args) in cases {
        let (php_home, rust_home) = (home("refuse-php"), home("refuse-rust"));
        compare(
            label,
            &repo,
            ("molly:settings-set", "settings-set"),
            &args,
            &php_home,
            &rust_home,
        );
        assert!(
            !rust_home.join("settings.json").exists(),
            "{label}: nothing is saved"
        );
    }
}

#[test]
fn files_other_than_a_current_settings_file_read_like_php() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    let files = [
        ("invalid json", "{not json"),
        ("empty file", ""),
        (
            "old schema",
            r#"{"schema_version":2,"settings":{"loop":{"max_iterations":9}}}"#,
        ),
        (
            "float schema",
            r#"{"schema_version":1.0,"settings":{"loop":{"max_iterations":9}}}"#,
        ),
        (
            "settings not an array",
            r#"{"schema_version":1,"settings":"x"}"#,
        ),
        ("no settings", r#"{"schema_version":1}"#),
        (
            "stray keys",
            r#"{"schema_version":1,"settings":{"gone":1,"loop":{"max_iterations":4,"gone":2},"runtime":"text"}}"#,
        ),
        ("a list", "[1,2]"),
        ("a scalar", "5"),
        (
            "big numbers",
            r#"{"schema_version":1,"settings":{"loop":{"max_iterations":12345678901234567890,"timeout_seconds":1.5e3}}}"#,
        ),
        (
            "ascii keys with unicode",
            r#"{"schema_version":1,"settings":{"runtime":{"model":"é😀/x"}}}"#,
        ),
    ];
    for (label, contents) in files {
        let shared = home("files");
        std::fs::create_dir_all(&shared).expect("home");
        std::fs::write(shared.join("settings.json"), contents).expect("write");
        compare(
            label,
            &repo,
            ("molly:settings", "settings"),
            &["--json"],
            &shared,
            &shared,
        );
        // A failed read stops a patch too, and the file is left alone.
        compare(
            &format!("{label}, set"),
            &repo,
            ("molly:settings-set", "settings-set"),
            &["--json", r#"--patch={"loop":{"max_iterations":2}}"#],
            &shared,
            &shared_copy(&shared, label),
        );
    }
}

#[test]
fn a_save_keeps_the_verifier_folders_like_php() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    let php_home = home("verifier-php");
    std::fs::create_dir_all(&php_home).expect("home");
    std::fs::write(
        php_home.join("settings.json"),
        r#"{"verifier":{"path_dirs":["/opt/tools/bin"]},"schema_version":1,"settings":{},"7":"seven"}"#,
    )
    .expect("write");
    let rust_home = shared_copy(&php_home, "verifier");
    compare(
        "verifier",
        &repo,
        ("molly:settings-set", "settings-set"),
        &["--json", r#"--patch={"loop":{"max_iterations":2}}"#],
        &php_home,
        &rust_home,
    );
    let saved = without_time(&rust_home.join("settings.json"));
    assert_eq!(saved, without_time(&php_home.join("settings.json")));
    let saved: serde_json::Value = serde_json::from_str(&saved).expect("JSON");
    assert_eq!(saved["verifier"]["path_dirs"][0], "/opt/tools/bin");
}

/// A copy of the home, so PHP and Rust each patch their own file.
fn shared_copy(source: &Path, label: &str) -> PathBuf {
    let copy = home(&format!("copy-{}", label.replace(' ', "-")));
    std::fs::create_dir_all(&copy).expect("copy home");
    std::fs::copy(source.join("settings.json"), copy.join("settings.json")).expect("copy file");

    copy
}

#[test]
fn a_read_only_settings_file_is_refused_like_php() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    let (php_home, rust_home) = (home("readonly-php"), home("readonly-rust"));
    for path in [&php_home, &rust_home] {
        std::fs::create_dir_all(path).expect("home");
        std::fs::write(
            path.join("settings.json"),
            r#"{"schema_version":1,"settings":{}}"#,
        )
        .expect("write");
        std::fs::set_permissions(
            path.join("settings.json"),
            std::fs::Permissions::from_mode(0o400),
        )
        .expect("chmod");
    }
    compare(
        "read-only",
        &repo,
        ("molly:settings-set", "settings-set"),
        &["--json", r#"--patch={"loop":{"max_iterations":2}}"#],
        &php_home,
        &rust_home,
    );
    assert_eq!(
        std::fs::read_to_string(rust_home.join("settings.json")).expect("file"),
        r#"{"schema_version":1,"settings":{}}"#
    );
}

#[test]
fn effective_settings_follow_the_application_layer_like_php() {
    let Some(repo) = oracle("settings_cli") else {
        return;
    };
    let saved = home("effective");
    let wrote = php(
        &repo,
        "molly:settings-set",
        &[
            "--json",
            r#"--patch={"runtime":{"agent":"ollama","model":"saved-model"},"loop":{"timeout_seconds":99}}"#,
        ],
        &env_of(&saved, &[]),
    );
    assert_eq!(wrote.status.code(), Some(0));
    for (label, extra) in [
        ("agent from the application", vec![("MOLLY_AGENT", "amp")]),
        (
            "model from the application",
            vec![("MOLLY_LOCAL_MODEL", "app-model")],
        ),
        (
            "both",
            vec![
                ("MOLLY_AGENT", "ollama"),
                ("MOLLY_LOCAL_MODEL", "both-model"),
            ],
        ),
        (
            "literal values",
            vec![("MOLLY_AGENT", "null"), ("MOLLY_LOCAL_MODEL", "\"quoted\"")],
        ),
        ("empty", vec![("MOLLY_AGENT", "(empty)")]),
    ] {
        compare_with(
            label,
            &repo,
            ("molly:settings", "settings"),
            &["--json"],
            &saved,
            &saved,
            &extra,
        );
    }
}
