//! The Rust redactor against the corpus PHP's `SecretRedactor` generated.
//!
//! `resources/parity/redaction/expected.json` is written by
//! `php scripts/parity/redaction.php --write` from `cases.json`. Pest checks the PHP class
//! against the same file in `tests/Unit/SecretRedactorParityTest.php`.

use std::path::{Path, PathBuf};

use molly_redaction::{
    DotenvError, EnvPair, Redactor, WorkspaceEnv, parse_dotenv, read_workspace_env,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus_dir() -> PathBuf {
    repo_root().join("resources/parity/redaction")
}

fn manifest() -> Value {
    let bytes =
        std::fs::read(corpus_dir().join("expected.json")).expect("expected.json is readable");

    serde_json::from_slice(&bytes).expect("expected.json is valid JSON")
}

fn digest(path: &Path) -> String {
    format!(
        "{:x}",
        Sha256::digest(std::fs::read(path).expect("file is readable"))
    )
}

fn pairs(case: &Value, field: &str) -> Vec<EnvPair> {
    case[field]
        .as_array()
        .expect("pairs is a list")
        .iter()
        .map(|pair| {
            (
                pair[0].as_str().expect("name is a string").to_owned(),
                pair[1]
                    .as_str()
                    .expect("value is a string")
                    .as_bytes()
                    .to_vec(),
            )
        })
        .collect()
}

/// A workspace directory for one case, removed when dropped.
struct Workspace(PathBuf);

impl Workspace {
    fn build(name: &str, spec: &Value) -> Self {
        let path =
            std::env::temp_dir().join(format!("molly-redaction-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("workspace is created");
        let text = spec["content"].as_str().unwrap_or_default();
        // "encoding": "latin1" writes each character up to U+00FF as that one byte.
        let content: Vec<u8> = if spec["encoding"] == "latin1" {
            text.chars()
                .map(|c| u8::try_from(u32::from(c)).expect("a latin1 character"))
                .collect()
        } else {
            text.as_bytes().to_vec()
        };

        match spec["kind"].as_str().expect("kind is a string") {
            "file" => std::fs::write(path.join(".env"), &content).expect("env is written"),
            "directory" => std::fs::create_dir(path.join(".env")).expect("env dir is created"),
            "symlink" => {
                std::fs::write(path.join("target.env"), &content).expect("target is written");
                std::os::unix::fs::symlink(path.join("target.env"), path.join(".env"))
                    .expect("symlink is created");
            }
            "missing" => {}
            other => panic!("unknown workspace kind {other}"),
        }

        Self(path)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn corpus_was_generated_from_the_current_php_class() {
    let manifest = manifest();

    assert_eq!(
        manifest["source_sha256"].as_str(),
        Some(digest(&repo_root().join("src/Redaction/SecretRedactor.php")).as_str()),
        "SecretRedactor.php changed. Run: php scripts/parity/redaction.php --write"
    );
    assert_eq!(
        manifest["cases_sha256"].as_str(),
        Some(digest(&corpus_dir().join("cases.json")).as_str()),
        "cases.json changed. Run: php scripts/parity/redaction.php --write"
    );
}

#[test]
fn every_case_matches_php() {
    let manifest = manifest();
    let cases = manifest["cases"].as_array().expect("cases is a list");
    let mut mismatches = Vec::new();
    let mut unsupported = 0;

    for case in cases {
        let name = case["name"].as_str().expect("name is a string");
        let workspace =
            (!case["workspace"].is_null()).then(|| Workspace::build(name, &case["workspace"]));
        let read = read_workspace_env(workspace.as_ref().map(|workspace| workspace.0.as_path()));

        if case["rust"].as_str() == Some("unsupported") {
            unsupported += 1;

            if !matches!(read, Err(DotenvError::Unsupported(_))) {
                mismatches.push(format!(
                    "{name}: expected the .env to be unsupported, got {read:?}"
                ));
            }

            continue;
        }

        let workspace_env = match read {
            Ok(workspace_env) => workspace_env,
            Err(error) => {
                mismatches.push(format!("{name}: unexpected {error:?}"));
                continue;
            }
        };

        let environment: Vec<EnvPair> = ["process", "env", "server"]
            .iter()
            .flat_map(|field| pairs(case, field))
            .collect();
        let redactor = Redactor::new(&environment, &workspace_env);
        let input = &case["input"];

        let actual = match case["mode"].as_str().expect("mode is a string") {
            "text" => Value::String(
                String::from_utf8(
                    redactor.text(input.as_str().expect("text is a string").as_bytes()),
                )
                .expect("output is UTF-8"),
            ),
            "value" => redactor.value(input),
            "settings" => redactor.settings(input),
            other => panic!("unknown mode {other}"),
        };

        // A "superset" case is one where Rust deliberately redacts more than the PHP that
        // generated the corpus. It must still redact everything PHP redacted. Every other
        // case must match PHP exactly, so Rust never redacts less.
        let wanted = if case["rust"].as_str() == Some("superset") {
            let php = case["expected"].to_string();
            let rust = case["rust_expected"].to_string();
            assert!(
                case["reason"]
                    .as_str()
                    .is_some_and(|reason| !reason.is_empty()),
                "{name}: a superset case needs a reason"
            );
            for marker in php.match_indices("[redacted:").map(|(at, _)| {
                let end = php[at..].find(']').map_or(php.len(), |end| at + end + 1);
                &php[at..end]
            }) {
                assert!(
                    rust.contains(marker),
                    "{name}: rust_expected drops {marker}"
                );
            }
            assert!(
                rust.matches("[redacted:").count() > php.matches("[redacted:").count(),
                "{name}: a superset case must redact more than PHP"
            );
            &case["rust_expected"]
        } else {
            &case["expected"]
        };

        // Compare as text so key order counts, as it does in PHP arrays.
        let (actual, expected) = (actual.to_string(), wanted.to_string());

        if actual != expected {
            mismatches.push(format!("{name}:\n  want {expected}\n  rust {actual}"));
        }
    }

    assert!(
        mismatches.is_empty(),
        "{} of {} cases differ:\n{}",
        mismatches.len(),
        cases.len(),
        mismatches.join("\n")
    );
    assert!(
        unsupported >= 3,
        "the corpus keeps cases the port must refuse"
    );
}

/// Gage's repro on #169: a secret before an unterminated `="` line must be redacted.
/// PHP reads the same file with its tolerant fallback (MME-9530), and so does Rust.
#[test]
fn a_secret_before_an_unterminated_quote_is_still_redacted() {
    for content in [
        "A=1\nMY_TOKEN=synthetic-abcdefghijklmnopqrstuvwx\nB=\"\n",
        "A=1\nMY_TOKEN=synthetic-abcdefghijklmnopqrstuvwx\nB=\"",
        "MY_TOKEN=synthetic-abcdefghijklmnopqrstuvwx\nB=\"open\nstill open\n",
    ] {
        let workspace = Workspace::build(
            "unterminated",
            &serde_json::json!({"kind": "file", "content": content}),
        );
        let env = read_workspace_env(Some(&workspace.0)).expect("readable");
        let redactor = Redactor::new(&[], &env);

        assert_eq!(
            redactor.text(b"x synthetic-abcdefghijklmnopqrstuvwx y"),
            b"x [redacted:MY_TOKEN] y",
            "{content:?}"
        );
    }
}

#[test]
fn the_corpus_covers_every_mode_and_each_workspace_kind() {
    let manifest = manifest();
    let cases = manifest["cases"].as_array().expect("cases is a list");

    for mode in ["text", "value", "settings"] {
        assert!(
            cases.iter().any(|case| case["mode"] == mode),
            "no {mode} case"
        );
    }

    for kind in ["file", "symlink", "directory", "missing"] {
        assert!(
            cases.iter().any(|case| case["workspace"]["kind"] == kind),
            "no {kind} workspace case"
        );
    }
}

#[test]
fn invalid_dotenv_reads_as_an_empty_environment() {
    let workspace = Workspace::build(
        "invalid",
        &serde_json::json!({"kind": "file", "content": "bad name=1\n"}),
    );

    assert_eq!(
        read_workspace_env(Some(&workspace.0)),
        Ok(WorkspaceEnv::Invalid)
    );
}

/// Redact `text` the way the redactor does for a workspace whose `.env` holds `content`.
fn redact_with_env(content: &[u8], text: &str) -> String {
    String::from_utf8(redact_bytes_with_env(content, text.as_bytes())).expect("output is UTF-8")
}

fn redact_bytes_with_env(content: &[u8], text: &[u8]) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!(
        "molly-redaction-{}-{:x}",
        std::process::id(),
        Sha256::digest(content)
            .iter()
            .take(4)
            .fold(0u32, |sum, byte| sum << 8 | u32::from(*byte))
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("workspace is created");
    std::fs::write(dir.join(".env"), content).expect("env is written");

    let env = read_workspace_env(Some(&dir)).expect("readable");
    let redacted = Redactor::new(&[], &env).text(text);
    let _ = std::fs::remove_dir_all(&dir);

    redacted
}

/// Gage's cases on #177: a bad quote must never hide a later secret, in either quote style.
#[test]
fn a_bad_quote_never_hides_a_later_secret() {
    let secret = "synthetic-canary-abcdefgh";

    for content in [
        format!("BAD=\"oops\nMY_TOKEN=\"{secret}\"\n"),
        format!("BAD='oops\nMY_TOKEN='{secret}'\n"),
        format!("BAD=\"oops\nMY_TOKEN={secret}\nNAME=\"x\"\n"),
        format!("BAD=\"oops\nMY_TOKEN={secret}\nALSO='oops\n"),
        format!("BAD=\"oops\nMY_TOKEN=\"{secret}\"\nBAD2='oops\n"),
        format!("MY_TOKEN={secret}\nbad name=1\n"),
        format!("bad name=1\nMY_TOKEN={secret}\n"),
    ] {
        assert_eq!(
            redact_with_env(content.as_bytes(), &format!("saw {secret}")),
            "saw [redacted:MY_TOKEN]",
            "{content:?}"
        );
    }
}

#[test]
fn a_leading_byte_order_mark_does_not_hide_the_first_secret_of_a_rejected_file() {
    let secret = "synthetic-canary-abcdefgh";
    let content = format!("\u{FEFF}MY_TOKEN={secret}\nB=\"\n");

    assert_eq!(
        redact_with_env(content.as_bytes(), &format!("saw {secret}")),
        "saw [redacted:MY_TOKEN]"
    );
}

/// The fallback must not choke on a large file whose first line is an unterminated quote.
#[test]
fn a_large_file_with_a_bad_first_line_is_read_quickly() {
    let secret = "synthetic-canary-abcdefgh";

    for bad_first in [true, false] {
        let mut lines = vec!["A=1".to_owned(); 40_000];

        lines[if bad_first { 0 } else { 39_999 }] = "BAD=\"oops".to_owned();
        lines[20_000] = format!("MY_TOKEN={secret}");

        let started = std::time::Instant::now();
        let redacted = redact_with_env(lines.join("\n").as_bytes(), &format!("saw {secret}"));
        let elapsed = started.elapsed();

        assert_eq!(redacted, "saw [redacted:MY_TOKEN]");
        assert!(
            elapsed < std::time::Duration::from_secs(1),
            "40k lines took {elapsed:?} (bad line first: {bad_first})"
        );
    }
}

/// A quoted value with a trailing word, then a multi-line value for the same name: both values
/// are redacted, as in PHP.
#[test]
fn a_later_multi_line_value_for_a_name_already_seen_is_redacted_too() {
    let redacted = redact_with_env(
        b"B_SECRET=\"a#canary1-value\" tail\nexport  B_SECRET=\"canary2-value\n  more-canary2\"\n",
        "one a#canary1-value two canary2-value\n  more-canary2 three",
    );

    assert_eq!(
        redacted,
        "one [redacted:B_SECRET] two [redacted:B_SECRET] three"
    );
}

/// Shapes that were quadratic: many two-line values for one name, and a long well-formed file
/// whose last line opens a quote, which merges the strict and tolerant pairs.
#[test]
fn large_files_with_many_values_are_read_in_linear_time() {
    let mut two_line = String::new();

    for index in 0..50_000 {
        two_line.push_str(&format!(
            "M_TOKEN=\"first-{index}-0123456789\nsecond-{index}\"\n"
        ));
    }

    two_line.push_str("BAD=\"\n");

    let mut quote_last = String::new();

    for index in 0..100_000 {
        quote_last.push_str(&format!("KEY_{index}_TOKEN=value-{index}-0123456789\n"));
    }

    quote_last.push_str("BAD=\"\n");

    for (label, content, text, expected) in [
        (
            "two-line values",
            two_line,
            "saw first-49999-0123456789\nsecond-49999",
            "saw [redacted:M_TOKEN]",
        ),
        (
            "quote on the last line",
            quote_last,
            "saw value-99999-0123456789",
            "saw [redacted:KEY_99999_TOKEN]",
        ),
    ] {
        let started = std::time::Instant::now();
        let redacted = redact_with_env(content.as_bytes(), text);
        let elapsed = started.elapsed();

        assert_eq!(redacted, expected, "{label}");
        assert!(
            elapsed < std::time::Duration::from_secs(3),
            "{label} took {elapsed:?}"
        );
    }
}

/// A 10 MB line of backslashes neither hangs nor hides the secret before it.
#[test]
fn a_huge_line_of_backslashes_is_read_quickly() {
    let content = format!(
        "MY_TOKEN=canary-secret-1\nA_TOKEN=\"{}\n",
        "\\".repeat(10 * 1024 * 1024)
    );
    let started = std::time::Instant::now();
    let redacted = redact_with_env(content.as_bytes(), "saw canary-secret-1");
    let elapsed = started.elapsed();

    assert_eq!(redacted, "saw [redacted:MY_TOKEN]");
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "took {elapsed:?}"
    );
}

/// A value that stays open past the lookahead cap is treated as unterminated and does not
/// swallow the secrets after it.
#[test]
fn an_open_quote_past_the_lookahead_cap_does_not_swallow_later_secrets() {
    let secret = "synthetic-canary-abcdefgh";
    let mut content = String::from("BAD=\"oops\n");

    for _ in 0..200 {
        content.push_str("filler line\n");
    }

    content.push_str(&format!("MY_TOKEN={secret}\nCLOSER=\"x\"\n"));

    assert_eq!(
        redact_with_env(content.as_bytes(), &format!("saw {secret}")),
        "saw [redacted:MY_TOKEN]"
    );
}

/// Gage's repros on #177 at a79d79dc: next to a quote that never closes, a value is still
/// read the way phpdotenv reads it, so `\$`, `\\` and `\\n` hide nothing, in either order.
#[test]
fn escapes_next_to_a_bad_line_are_read_the_way_phpdotenv_reads_them() {
    for (content, secret) in [
        (
            "BAD=\"oops\nMY_TOKEN=\"p\\$demo-canary-7788\"\n",
            "p$demo-canary-7788",
        ),
        (
            "MY_TOKEN=\"p\\$demo-canary-7788\"\nBAD=\"oops\n",
            "p$demo-canary-7788",
        ),
        (
            "MY_TOKEN='a\\\\bdemo-canary-7791'\nBAD=\"oops\n",
            "a\\\\bdemo-canary-7791",
        ),
        (
            "MY_TOKEN=\"a\\\\nbdemo-canary-7792\"\nBAD=\"oops\n",
            "a\\nbdemo-canary-7792",
        ),
        (
            "BAD=\"oops\nMY_TOKEN=\"a\\\\\\$b-canary-7796\"\n",
            "a\\$b-canary-7796",
        ),
    ] {
        assert_eq!(
            redact_with_env(content.as_bytes(), &format!("saw {secret}")),
            "saw [redacted:MY_TOKEN]",
            "{content:?}"
        );
    }
}

/// PHP resolves `${NAME}` on the lines it reads around a bad one. Rust does not resolve it,
/// so it refuses rather than redact less.
#[test]
fn interpolation_next_to_a_bad_line_is_refused() {
    let workspace = Workspace::build(
        "interpolation-bad-line",
        &serde_json::json!({
            "kind": "file",
            "content": "BASE=interp-canary-7793\nMY_TOKEN=${BASE}-tail\nBAD=\"oops\n",
        }),
    );

    assert!(matches!(
        read_workspace_env(Some(&workspace.0)),
        Err(DotenvError::Unsupported(_))
    ));
}

/// Long backslash runs in every quote style are read exactly, however many backslashes the
/// rest of the file holds and whether or not phpdotenv rejects it.
#[test]
fn long_backslash_runs_are_read_exactly_in_every_quote_style() {
    let runs = format!(
        "A_TOKEN='{b66}runs-canary-a1'\nB_TOKEN=\"{b66}nruns-canary-b2\"\nC_TOKEN=\"{b129}$runs-canary-c3\"\nD_TOKEN={b70}runs-canary-d4\n",
        b66 = "\\".repeat(66),
        b129 = "\\".repeat(129),
        b70 = "\\".repeat(70),
    );
    let text = format!(
        "a {}runs-canary-a1 b {}nruns-canary-b2 c {}$runs-canary-c3 d {}runs-canary-d4",
        "\\".repeat(66),
        "\\".repeat(33),
        "\\".repeat(64),
        "\\".repeat(70),
    );
    let padding = format!("# {}\n", "\\".repeat(70_000));

    for content in [
        runs.clone(),
        format!("{runs}{padding}"),
        format!("{padding}{runs}"),
        format!("{runs}BAD=\"oops\n"),
        format!("BAD=\"oops\n{padding}{runs}"),
    ] {
        assert_eq!(
            redact_with_env(content.as_bytes(), &text),
            "a [redacted:A_TOKEN] b [redacted:B_TOKEN] c [redacted:C_TOKEN] d [redacted:D_TOKEN]",
            "{:?}",
            &content[..content.len().min(80)]
        );
    }
}

/// Gage's 13 MB shape (200k runs of 65 backslashes) and dense short escapes, valid and next
/// to a bad line, stay well inside the time budget.
#[test]
fn dense_backslash_files_are_read_in_linear_time() {
    let run = "\\".repeat(65);
    let dense = "a\\\\b\\$c\\nd".repeat(6);

    for (label, line) in [
        ("comment runs", format!("#{run}")),
        ("double-quoted runs", format!("K=\"{run}n\"")),
        ("single-quoted runs", format!("K='{run}'")),
        (
            "dense double-quoted escapes",
            format!("MY_TOKEN=\"{dense}\""),
        ),
    ] {
        for bad in ["", "BAD=\"oops\n"] {
            let content = format!(
                "{bad}{}MY_TOKEN=canary-secret-9\n",
                format!("{line}\n").repeat(200_000)
            );
            let started = std::time::Instant::now();
            let redacted = redact_with_env(content.as_bytes(), "saw canary-secret-9");
            let elapsed = started.elapsed();

            assert_eq!(redacted, "saw [redacted:MY_TOKEN]", "{label}");
            assert!(
                elapsed < std::time::Duration::from_secs(3),
                "{label} (bad line: {}) took {elapsed:?}",
                !bad.is_empty()
            );
        }
    }
}

/// Gage's blocker 2 on #177 at 8c0bbef: an unterminated quote swallows the secret line
/// after it into a value phpdotenv accepts. The line is still read on its own.
#[test]
fn a_secret_line_swallowed_by_an_unterminated_quote_is_still_redacted() {
    let b129 = "\\".repeat(129);
    let cases = [
        (
            "DB_PASSWORD=pw-demo-canary-x\"".to_owned(),
            "pw-demo-canary-x\"".to_owned(),
        ),
        (
            "DB_PASSWORD=pw-demo-canary-\"".to_owned(),
            "pw-demo-canary-\"".to_owned(),
        ),
        (
            "DB_PASSWORD=pw-demo-canary-\\\\\"".to_owned(),
            "pw-demo-canary-\\\\\"".to_owned(),
        ),
        (
            "DB_PASSWORD=pw-demo-canary-\\\\x\"".to_owned(),
            "pw-demo-canary-\\\\x\"".to_owned(),
        ),
        (
            format!("DB_PASSWORD=cv758u1-{b129}\"#tail"),
            format!("cv758u1-{b129}\""),
        ),
    ];
    let padding = format!("# {}\n", "\\".repeat(70_000));

    for (line, secret) in cases {
        for bad in ["BAD=\"oops\n", "export BAD=\"unterminated \\\"\n"] {
            for content in [
                format!("{bad}{line}\n"),
                format!("{padding}{bad}{line}\n"),
                format!("{bad}{line}\nOTHER='open\n"),
            ] {
                assert_eq!(
                    redact_with_env(content.as_bytes(), &format!("saw {secret} end")),
                    "saw [redacted:DB_PASSWORD] end",
                    "{line:?} after {bad:?}"
                );
            }
        }
    }
}

/// Gage's blockers 1 and 3 on #177 at 8c0bbef: a variable that runs on into the text
/// resolved after it, and a reference shadowed inside a multi-line value behind 1,100
/// other references. Rust does not resolve `${NAME}`, so it refuses every form, valid,
/// padded or next to a bad line, and PHP answers instead.
#[test]
fn a_joined_secret_line_is_read_on_its_own_whatever_form_its_name_takes() {
    let padding = format!("# {}\n", "\\".repeat(70_000));
    let cases = [
        (
            "my.dotted_KEY=\"first unterminated\nmy.dotted_KEY=\" # dotted-canary-0123 \"  \n",
            "my.dotted_KEY",
        ),
        (
            "OTHER=\"first unterminated\n'MY_TOKEN'=\" # dotted-canary-0123 \"\n",
            "MY_TOKEN",
        ),
        (
            "OTHER=\"first unterminated\nexport\t'MY_TOKEN'=\" # dotted-canary-0123 \"\n",
            "MY_TOKEN",
        ),
    ];

    for (env, name) in cases {
        for content in [env.to_owned(), format!("{padding}{env}")] {
            assert_eq!(
                redact_with_env(content.as_bytes(), "saw # dotted-canary-0123 end"),
                format!("saw[redacted:{name}]end"),
                "{env:?}"
            );
        }
    }
}

/// A and B each hold 255 earlier values, and a value refers to both: 65,536 forms.
fn cap_shape(length: usize) -> String {
    let earlier: String = (0..255)
        .map(|i| format!("A=alpha-{i}\nB=bravo-{i}\n"))
        .collect();

    format!(
        "{earlier}MY_TOKEN=\"synthetic-cap-canary-${{A}}${{B}}-{}\"\n",
        "x".repeat(length)
    )
}

#[test]
fn run_on_and_shadowed_references_are_refused() {
    let shadow = "BASE=shadow-canary-3141real\nNOTE=\"start\nBASE=fakevalue\nend\"\nMY_TOKEN=\"${BASE}-tail\"\n";
    let many: String = (1..=5)
        .map(|i| format!("A=a{i}\n"))
        .chain((0..1100).map(|k| format!("MY_TOKEN_{k}=${{A}}-{k}\n")))
        .collect();
    let padding = format!("# {}\n", "\\".repeat(70_000));

    for env in [
        "PART=runon-canary-8899xyz\nX=RT}\nMY_TOKEN=\"${PA${X}-tail\"\n".to_owned(),
        "PART=runon-canary-8899xyz\nX=}\nMY_TOKEN=\"${PART${X}-tail\"\n".to_owned(),
        "PART=runon-canary-8899xyz\nX={PART}\nMY_TOKEN=\"$${X}-tail\"\n".to_owned(),
        "PART=runon-canary-8899xyz\nX=RT}\nMY_TOKEN=${PA${X}-tail\n".to_owned(),
        shadow.to_owned(),
        format!("{many}{shadow}"),
        cap_shape(2000),
        cap_shape(100_000),
    ] {
        for content in [
            env.clone(),
            format!("{padding}{env}"),
            format!("BAD=\"oops\n{env}"),
            format!("BAD=\"oops\n{padding}{env}"),
        ] {
            let dir = std::env::temp_dir().join(format!(
                "molly-redaction-{}-refused-{:x}",
                std::process::id(),
                Sha256::digest(content.as_bytes())[0]
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("workspace is created");
            std::fs::write(dir.join(".env"), &content).expect("env is written");
            let read = read_workspace_env(Some(&dir));
            let _ = std::fs::remove_dir_all(&dir);

            assert!(
                matches!(read, Err(DotenvError::Unsupported(_))),
                "{:?}",
                &content[content.len().saturating_sub(60)..]
            );
        }
    }
}

/// Gage's matrix on #177: after `\n`, `\r`, `\t`, `\f` or `\v` in double quotes, phpdotenv
/// keeps the rest of the lexer's 1000-byte token through `mb_substr()`, which writes one `?`
/// for each invalid UTF-8 sequence. The expected bytes are phpdotenv 5.8.1's, checked in
/// Pest against `Dotenv::parse()`. Read padded, unpadded and next to a bad line.
#[test]
fn invalid_utf8_after_an_escape_is_read_the_way_phpdotenv_reads_it() {
    let a998 = "a".repeat(998).into_bytes();
    let a999 = "a".repeat(999).into_bytes();
    let cases: Vec<(Vec<u8>, Vec<u8>)> = vec![
        (
            b"q7-demo-canary-5150\\n\xFF".to_vec(),
            b"q7-demo-canary-5150\n?".to_vec(),
        ),
        (
            b"a\\tb\xE9c-latin1-canary".to_vec(),
            b"a\tb?c-latin1-canary".to_vec(),
        ),
        (
            b"cut-canary-01\\r\xE2\x82y\xC0\xAFz".to_vec(),
            b"cut-canary-01\r?y??z".to_vec(),
        ),
        (
            b"\xE9pre-canary-02\\f\xE9".to_vec(),
            b"\xE9pre-canary-02\x0C?".to_vec(),
        ),
        (
            b"space-canary-03\\v\xFF \xFF".to_vec(),
            b"space-canary-03\x0B? \xFF".to_vec(),
        ),
        (
            b"utf8-canary-04\\n\xC3\xA9".to_vec(),
            b"utf8-canary-04\n\xC3\xA9".to_vec(),
        ),
        (
            b"surrogate-canary-05\\n\xED\xA0\x80\xF4\x90\x80\x80".to_vec(),
            b"surrogate-canary-05\n???????".to_vec(),
        ),
        (
            [b"edge-canary-998\\n".as_slice(), &a998, b"\xE9"].concat(),
            [b"edge-canary-998\n".as_slice(), &a998, b"?"].concat(),
        ),
        (
            [b"edge-canary-999\\n".as_slice(), &a999, b"\xE9"].concat(),
            [b"edge-canary-999\n".as_slice(), &a999, b"\xE9"].concat(),
        ),
        (
            [b"edge-canary-cut\\n".as_slice(), &a998, b"\xC3\xA9"].concat(),
            [b"edge-canary-cut\n".as_slice(), &a998, b"?\xA9"].concat(),
        ),
    ];
    let padding = format!("# {}\n", "\\".repeat(70_000)).into_bytes();

    for (value, expected) in cases {
        let env = [b"MY_TOKEN=\"".as_slice(), &value, b"\"\n"].concat();
        assert_eq!(
            parse_dotenv(&env).expect("phpdotenv accepts it"),
            vec![("MY_TOKEN".to_owned(), expected.clone())],
            "{value:?}"
        );

        for content in [
            env.clone(),
            [padding.as_slice(), &env].concat(),
            [env.as_slice(), b"BAD=\"oops\n"].concat(),
            [b"BAD=\"oops\n".as_slice(), &padding, &env].concat(),
        ] {
            assert_eq!(
                redact_bytes_with_env(&content, &[b"saw ".as_slice(), &expected].concat()),
                b"saw [redacted:MY_TOKEN]",
                "{value:?}"
            );
        }
    }
}
