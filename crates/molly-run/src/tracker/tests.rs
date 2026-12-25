use super::*;
use crate::command::Command;
use crate::durable::now_ms;
use crate::entry;
use crate::journal::Journal;
use crate::testing;

#[test]
fn comment_ids_are_stable_uuid_shaped_and_differ_by_subject() {
    let a = comment_id("run-a", "started");
    assert_eq!(a, comment_id("run-a", "started"));
    assert_ne!(a, comment_id("run-a", "other"));
    assert_ne!(a, comment_id("run-b", "started"));
    let parts: Vec<&str> = a.split('-').collect();
    assert_eq!(
        parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
        vec![8, 4, 4, 4, 12]
    );
    assert!(parts[2].starts_with('4'));
    assert!(matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'));
}

#[test]
fn only_https_or_loopback_http_urls_are_allowed() {
    assert!(tracker_url_error("https://api.linear.app/graphql").is_none());
    assert!(tracker_url_error("http://127.0.0.1:9/graphql").is_none());
    assert!(tracker_url_error("http://localhost:9/graphql").is_none());
    assert!(tracker_url_error("http://[::1]:9/graphql").is_none());
    assert!(tracker_url_error("http://127.0.0.2/graphql").is_none());
    assert!(tracker_url_error("http://api.linear.app/graphql").is_some());
    assert!(tracker_url_error("http://evil.example/graphql").is_some());
    assert!(tracker_url_error("file:///etc/passwd").is_some());
    // userinfo: the host is the LAN address, not localhost
    assert!(tracker_url_error("http://localhost:1@10.0.0.45:9/graphql").is_some());
    assert!(tracker_url_error("http://127.0.0.1:1@10.0.0.45:9/graphql").is_some());
    assert!(tracker_url_error("https://user:lin_api_SECRET@api.linear.app/graphql").is_some());
    // suffix / sibling names
    assert!(tracker_url_error("http://localhost./graphql").is_some());
    assert!(tracker_url_error("http://localhost.evil.com/graphql").is_some());
    assert!(tracker_url_error("http://127.0.0.1.evil.com/graphql").is_some());
    // percent-encoded hosts
    assert!(tracker_url_error("http://localhost%2eevil.com/graphql").is_some());
    assert!(tracker_url_error("http://127.0.0.1%2eevil.com/graphql").is_some());
    assert!(tracker_url_error("http://%6cocalhost/graphql").is_some());
    assert!(tracker_url_error("http://::1/graphql").is_some());
    assert_eq!(
        tracker_url_error("https://user:pass@api.linear.app/graphql").as_deref(),
        Some("userinfo not allowed")
    );
    assert_eq!(
        tracker_url_error("http://evil.example/graphql").as_deref(),
        Some("tracker url must be https (or http on loopback)")
    );
}

#[test]
fn posted_payloads_use_the_public_substitutes_from_the_scrub_map() {
    let names =
        parse_codename_map(r#"{"z-codename-fixture":"public-run","ZPrivateName":"public-name"}"#)
            .expect("map");
    let body = "Molly run `z-codename-fixture` started. Mentions ZPrivateName.";
    let scrubbed = apply_names(&names, body);
    assert_eq!(
        scrubbed,
        "Molly run `public-run` started. Mentions public-name."
    );
    assert!(!scrubbed.contains("z-codename-fixture"));
    assert!(!scrubbed.contains("ZPrivateName"));
    assert!(parse_codename_map("[]").is_err());
    assert!(parse_codename_map(r#"{"":"x"}"#).is_err());
}

#[test]
fn case_variant_names_are_scrubbed_in_every_posted_field() {
    // Fixture names only. Keys match ASCII-case-insensitively; values stay as written.
    let names = parse_codename_map(
            r#"{"zq-run":"pub-run","ZqBeta":"public-beta","zqtest":"pubtest","zq-codename-alpha":"public-alpha"}"#,
        )
        .expect("map");
    let entries = vec![
        json!({"phase": "intent", "epoch": 1, "command": "ZQTEST_Command"}),
        json!({"phase": "result", "command": "verify", "inputs": {"attempt": 1, "diff_sha256": "aa"}, "result": {"verdict": {"outcome": "PASS", "checks": [{"check": "commands", "detail": {"protected_tests_confirmed": ["zqtest_exact", "ZQTEST_upper", "azqtestb_embedded", "ZqBeta_exact", "zqbeta_lower", "ZQBETA_upper"]}}]}}}),
        json!({"phase": "result", "command": "conclude", "inputs": {}, "result": {"verdict": "PASS", "attempts": 1, "failed_attempts": 0, "prompt_tokens": 1, "completion_tokens": 1}}),
    ];
    let found = updates("ZQ-run", &entries, &testing::redactor());
    assert_eq!(found.len(), 3);
    let bodies: Vec<String> = found
        .iter()
        .map(|update| apply_names(&names, &update.body))
        .collect();
    // Every posted field (run id, first command, evidence path, protected tests, conclusion).
    let joined = bodies.join(
        "
",
    );
    for leaked in [
        "ZQ-run",
        "zq-run",
        "ZQTEST_Command",
        "zqtest_exact",
        "ZQTEST_upper",
        "azqtestb_embedded",
        "ZqBeta_exact",
        "zqbeta_lower",
        "ZQBETA_upper",
        "ZqBeta",
        "zqtest",
    ] {
        assert!(
            !joined.contains(leaked),
            "private name leaked ({leaked}): {joined}"
        );
    }
    assert!(bodies[0].contains("`pub-run`"), "{}", bodies[0]);
    assert!(bodies[0].contains("`pubtest_Command`"), "{}", bodies[0]);
    assert!(
        bodies[1].contains("<evidence>/pub-run/verify/"),
        "{}",
        bodies[1]
    );
    assert!(
            bodies[1].contains(
                "protected tests confirmed: pubtest_exact, pubtest_upper, apubtestb_embedded, public-beta_exact, public-beta_lower, public-beta_upper"
            ),
            "{}",
            bodies[1]
        );
    assert!(bodies[2].contains("`pub-run`"), "{}", bodies[2]);
    assert!(bodies[2].contains("<evidence>/pub-run/"), "{}", bodies[2]);
}

#[test]
fn tracker_failed_error_text_is_codename_scrubbed() {
    let names = parse_codename_map(r#"{"ZqBeta":"public-beta"}"#).expect("map");
    let scrubbed = apply_names(&names, "Linear refused ZqBeta and zqbeta_lower");
    assert_eq!(scrubbed, "Linear refused public-beta and public-beta_lower");
    assert!(!scrubbed.to_ascii_lowercase().contains("zqbeta"));
}

#[test]
#[cfg(unix)]
fn a_default_map_that_is_a_directory_or_dangling_symlink_is_an_error() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let home =
        std::env::temp_dir().join(format!("molly-scrub-home-{}-{nanos}", std::process::id()));
    let dir = home.join(".config/molly");
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("linear-scrub.json");

    std::fs::create_dir(&path).expect("map dir");
    let error = load_codename_map_at(None, Some(home.clone())).expect_err("dir");
    assert!(error.contains("not a readable file"), "{error}");
    std::fs::remove_dir(&path).expect("rmdir");

    std::os::unix::fs::symlink(dir.join("missing-target.json"), &path).expect("symlink");
    let error = load_codename_map_at(None, Some(home.clone())).expect_err("dangling");
    assert!(error.contains("not a readable file"), "{error}");
    std::fs::remove_file(&path).expect("unlink");

    let loaded = load_codename_map_at(None, Some(home.clone())).expect("missing");
    assert!(loaded.missing && loaded.names.is_empty());

    std::fs::write(&path, "{}").expect("empty");
    let loaded = load_codename_map_at(None, Some(home)).expect("empty");
    assert!(loaded.missing && loaded.names.is_empty());
}

fn check(attempt: usize, diff: &str) -> Command {
    Command::Verify {
        attempt,
        diff_sha256: diff.to_owned(),
    }
}

fn judged(attempt: usize, diff: &str, outcome: &str) -> Value {
    let confirmed =
        json!([{"check": "commands", "detail": {"protected_tests_confirmed": ["t_one"]}}]);
    entry::result(
        &check(attempt, diff),
        &json!({"diff": "+ a", "verdict": {"outcome": outcome, "checks": confirmed}}),
    )
}

fn asked() -> Value {
    let command = Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: "p".to_owned(),
        tier: None,
    };
    entry::seal(entry::intent(&command), 0, 1, 1000, "")
}

#[test]
fn updates_are_deduped_by_subject() {
    let entries = vec![asked(), judged(1, "aa", "FAIL"), judged(1, "aa", "PASS")];
    let found = updates("run-a", &entries, &testing::redactor());
    assert_eq!(
        found
            .iter()
            .map(|update| update.subject.clone())
            .collect::<Vec<_>>(),
        vec!["started".to_owned(), check(1, "aa").key("run-a")]
    );
    assert!(found[1].body.contains("**FAIL**"));
}

#[test]
fn debug_never_shows_the_token() {
    let config = TrackerConfig {
        url: "https://x".to_owned(),
        issue: "MME-1".to_owned(),
        token: "lin_api_SECRET".to_owned(),
        names: vec![(b"secret-codename".to_vec(), "public-name".to_owned())],
    };
    let shown = format!("{config:?}");
    assert!(!shown.contains("SECRET"));
    assert!(!shown.contains("secret-codename"));
}

#[test]
fn updates_come_from_journal_entries_in_order() {
    let conclusion = json!({"verdict": "FAIL", "attempts": 1, "failed_attempts": 1, "prompt_tokens": 3, "completion_tokens": 4});
    let entries = vec![
        asked(),
        judged(1, "dd", "PASS"),
        entry::result(&Command::Conclude, &conclusion),
    ];
    let found = updates("run-a", &entries, &testing::redactor());
    assert_eq!(
        found.iter().map(|update| update.kind).collect::<Vec<_>>(),
        vec!["started", "verdict", "concluded"]
    );
    assert!(
        found[0]
            .body
            .contains("First journaled step: `model_request`")
    );
    assert!(found[1].body.contains("**PASS**") && found[1].body.contains("`dd`"));
    assert!(found[1].body.contains("t_one"));
    assert!(!found.iter().any(|update| update.body.contains("/Users/")));
    assert_eq!(found[2].subject, Command::Conclude.key("run-a"));
}

/// A total that leaves out requests says so. A conclusion from before accounting schema 2 reads
/// as it did then.
#[test]
fn a_comment_does_not_give_a_partial_token_total_as_the_whole() {
    let body = |accounting: Value, prompt: Value, completion: Value| {
        let mut conclusion = json!({"verdict": "PASS", "attempts": 1, "failed_attempts": 0, "prompt_tokens": prompt, "completion_tokens": completion});
        if !accounting.is_null() {
            conclusion["accounting"] = accounting;
        }
        let entries = [entry::result(&Command::Conclude, &conclusion)];
        let found = updates("run-a", &entries, &testing::redactor());
        found.last().expect("concluded").body.clone()
    };
    let schema_1 = body(Value::Null, json!(3), json!(4));
    assert!(schema_1.contains("0 failed, 3+4 tokens."), "{schema_1}");
    let complete = body(json!({"completeness": "complete"}), json!(3), json!(4));
    assert!(complete.contains("0 failed, 3+4 tokens."), "{complete}");
    let partial = body(json!({"completeness": "partial"}), json!(3), json!(4));
    assert!(
        partial.contains("3+4 tokens from the requests that reported them (partial)"),
        "{partial}"
    );
    let unknown = body(json!({"completeness": "unknown"}), Value::Null, Value::Null);
    assert!(
        unknown.contains("tokens unknown, because no request reported them"),
        "{unknown}"
    );
    assert!(!unknown.contains("null"), "{unknown}");
}

/// The subject is computed, so a post that an old journal recorded under the stored key
/// is still found.
#[test]
fn only_updates_without_a_tracker_entry_are_unposted() {
    let mut entries = vec![asked(), judged(1, "aa", "PASS")];
    assert_eq!(unposted("run-a", &entries, &testing::redactor()).len(), 2);
    entries.push(json!({"phase": "tracker", "subject": "started", "comment_id": "c"}));
    entries.push(
        json!({"phase": "tracker", "subject": check(1, "aa").key("run-a"), "comment_id": "c"}),
    );
    assert!(unposted("run-a", &entries, &testing::redactor()).is_empty());
}

const TOKEN: &str = "lin_api_SECRET";

/// A run directory with the lease and a journal that has one thing to post.
struct Posting {
    dir: PathBuf,
    lease: Lease,
    journal: Journal,
}

impl Posting {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "molly-tracker-{label}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        let lease = Lease::acquire(&dir, "run-a", 60_000).expect("lease").0;
        let mut journal = Journal::open(&dir, "run-a", &lease).expect("journal");
        journal.append(asked()).expect("append");
        Self {
            dir,
            lease,
            journal,
        }
    }

    fn post(&mut self, url: &str) {
        let names = vec![(b"zqbeta".to_vec(), "public-beta".to_owned())];
        let config =
            TrackerConfig::new(url.to_owned(), "MME-1".to_owned(), TOKEN.to_owned(), names);
        post(&config, "run-a", &mut self.journal, &self.lease).expect("never fails the run");
    }

    fn last(&self) -> &Value {
        self.journal.entries().last().expect("entry")
    }
}

impl Drop for Posting {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Answer one request after another with `replies`, each on its own connection.
fn linear(replies: Vec<(u16, Value)>) -> String {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}/graphql", listener.local_addr().expect("addr"));
    std::thread::spawn(move || {
        for (status, reply) in replies {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let _ = reader.read_exact(&mut vec![0; length]);
            let body = reply.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

fn issue() -> (u16, Value) {
    (200, json!({"data": {"issue": {"id": "issue-1"}}}))
}

#[test]
fn a_post_is_recorded_once_under_its_subject() {
    for reply in [
        json!({"data": {"commentCreate": {"success": true}}}),
        // An earlier process posted it and died before it could record that.
        json!({"errors": [{"message": "Comment with this id already exists"}]}),
    ] {
        let mut posting = Posting::new("once");
        posting.post(&linear(vec![issue(), (200, reply)]));
        assert_eq!(posting.last()["phase"], "tracker");
        assert_eq!(posting.last()["subject"], "started");
        assert_eq!(posting.last()["comment_id"], comment_id("run-a", "started"));
        let entries = posting.journal.entries().len();
        // Nothing is left to post, so an address that answers nobody does not matter.
        posting.post("http://127.0.0.1:1/graphql");
        assert_eq!(posting.journal.entries().len(), entries);
    }
}

#[test]
fn a_failure_is_recorded_without_the_token_and_private_names() {
    let refused = json!({"errors": [{"message": format!("ZqBeta refused {TOKEN}")}]});
    for (label, replies, field, value, error) in [
        ("down", vec![], "step", "resolve_issue", ""),
        (
            "unknown-issue",
            vec![(200, refused)],
            "step",
            "resolve_issue",
            "public-beta refused <token>",
        ),
        (
            "no-issue",
            vec![(200, json!({"data": {"issue": null}}))],
            "step",
            "resolve_issue",
            "issue not found",
        ),
        (
            "refused-comment",
            vec![issue(), (200, json!({"errors": [{"message": "no"}]}))],
            "kind",
            "started",
            "the tracker did not accept the comment",
        ),
        (
            "lost-comment",
            vec![issue(), (500, json!({}))],
            "kind",
            "started",
            "",
        ),
    ] {
        let mut posting = Posting::new(label);
        posting.post(&linear(replies));
        let entry = posting.last();
        assert_eq!(entry["phase"], "tracker_failed", "{label}");
        assert_eq!(entry[field], value, "{label}");
        let text = entry["error"].as_str().expect("error");
        assert!(!text.is_empty(), "{label}");
        if !error.is_empty() {
            assert_eq!(text, error, "{label}");
        }
        assert!(!entry.to_string().contains(TOKEN), "{entry}");
    }
}
