use std::path::Path;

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

fn model() -> Command {
    Command::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: "p".to_owned(),
        tier: None,
    }
}

fn asked() -> Value {
    entry::seal(entry::intent(&model()), 0, 1, 1000, "")
}

fn concluded(verdict: &str) -> Value {
    let summary = json!({"verdict": verdict, "attempts": 1, "failed_attempts": 0, "prompt_tokens": 1, "completion_tokens": 1});
    entry::result(&Command::Conclude, &summary)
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
        self.try_post(url).expect("never fails the run");
    }

    fn try_post(&mut self, url: &str) -> Result<(), JournalWriteError> {
        let names = vec![(b"zqbeta".to_vec(), "public-beta".to_owned())];
        let config =
            TrackerConfig::new(url.to_owned(), "MME-1".to_owned(), TOKEN.to_owned(), names);
        post(&config, "run-a", &mut self.journal, &self.lease)
    }

    fn last(&self) -> &Value {
        self.journal.entries().last().expect("entry")
    }

    fn append(&mut self, entry: Value) -> &mut Self {
        self.journal.append(entry).expect("append");
        self
    }

    /// Record every comment the journal asks for as posted, so only status changes are left.
    fn commented(&mut self) -> &mut Self {
        for update in unposted("run-a", self.journal.entries(), &testing::redactor()) {
            self.append(json!({"phase": "tracker", "subject": update.subject, "comment_id": "c"}));
        }
        self
    }

    /// Record a status change as the tracker records it.
    fn recorded(&mut self, subject: &str, outcome: &str) -> &mut Self {
        self.append(json!({"phase": "tracker_status", "subject": subject, "outcome": outcome}))
    }

    /// The status records, each as `[subject, target, outcome, reason or state id]`.
    fn statuses(&self) -> Vec<[String; 4]> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        self.journal
            .entries()
            .iter()
            .filter(|entry| entry["phase"] == "tracker_status")
            .map(|entry| {
                let detail = if entry["outcome"] == "applied" {
                    format!("{} updated={}", text(&entry["state_id"]), entry["updated"])
                } else {
                    text(&entry["reason"])
                };
                [
                    subject_name(&text(&entry["subject"])),
                    text(&entry["target"]),
                    text(&entry["outcome"]),
                    detail,
                ]
            })
            .collect()
    }

    /// Take the lease away from this holder, as a process that took over would.
    fn lose_lease(dir: &Path) {
        let path = dir.join("lease.json");
        let mut lease: Value =
            serde_json::from_slice(&std::fs::read(&path).expect("lease")).expect("json");
        lease["token"] = json!("another-holder");
        std::fs::write(&path, lease.to_string()).expect("write lease");
    }
}

/// `started`, or `concluded` for the conclusion's key, so a test reads its records.
fn subject_name(subject: &str) -> String {
    if subject == Command::Conclude.key("run-a") {
        "concluded".to_owned()
    } else {
        subject.to_owned()
    }
}

fn row(subject: &str, target: &str, outcome: &str, detail: &str) -> [String; 4] {
    [subject, target, outcome, detail].map(str::to_owned)
}

impl Drop for Posting {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A fake Linear that answers one request after another with `replies`, each on its own
/// connection, and keeps every request it read.
struct Linear {
    url: String,
    requests: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
}

impl Linear {
    /// The operation of each request, in order: `issue`, `commentCreate` or `issueUpdate`.
    fn operations(&self) -> Vec<&'static str> {
        self.requests
            .lock()
            .expect("lock")
            .iter()
            .map(|request| {
                let query = request["query"].as_str().unwrap_or_default();
                ["issueUpdate", "commentCreate", "issue"]
                    .into_iter()
                    .find(|name| query.contains(name))
                    .unwrap_or("?")
            })
            .collect()
    }

    /// The `stateId` of every `issueUpdate`, in order.
    fn moves(&self) -> Vec<String> {
        self.requests
            .lock()
            .expect("lock")
            .iter()
            .filter(|request| {
                request["query"]
                    .as_str()
                    .is_some_and(|query| query.contains("issueUpdate"))
            })
            .map(|request| {
                assert_eq!(request["variables"]["id"], "issue-1", "{request}");
                request["variables"]["stateId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }
}

fn linear(replies: Vec<(u16, Value)>) -> Linear {
    linear_losing_the_lease(replies, None)
}

/// [`linear`], and before it answers request number `at`, the lease in `dir` is taken over.
fn linear_losing_the_lease(replies: Vec<(u16, Value)>, at: Option<(usize, PathBuf)>) -> Linear {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}/graphql", listener.local_addr().expect("addr"));
    let requests: std::sync::Arc<std::sync::Mutex<Vec<Value>>> = std::sync::Arc::default();
    let read = std::sync::Arc::clone(&requests);
    std::thread::spawn(move || {
        for (index, (status, reply)) in replies.into_iter().enumerate() {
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
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let request = serde_json::from_slice(&body).unwrap_or(Value::Null);
            read.lock().expect("lock").push(request);
            if let Some((_, dir)) = at.as_ref().filter(|(when, _)| *when == index) {
                Posting::lose_lease(dir);
            }
            let body = reply.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Linear { url, requests }
}

/// The Mme team's workflow states as `(id, name, type)`.
const MME: [(&str, &str, &str); 8] = [
    ("s-backlog", "Backlog", "backlog"),
    ("s-todo", "Todo", "unstarted"),
    ("s-progress", "In Progress", "started"),
    ("s-review", "In Review", "started"),
    ("s-blocked", "Blocked", "started"),
    ("s-done", "Done", "completed"),
    ("s-canceled", "Canceled", "canceled"),
    ("s-duplicate", "Duplicate", "duplicate"),
];

fn nodes(team: &[(&str, &str, &str)]) -> Vec<Value> {
    team.iter()
        .map(|(id, name, kind)| json!({"id": id, "name": name, "type": kind}))
        .collect()
}

/// The issue query's answer: the issue in state `current` of `team`.
fn issue_in(current: &str, team: &[(&str, &str, &str)]) -> (u16, Value) {
    let team = nodes(team);
    let state = team
        .iter()
        .find(|node| node["id"] == current)
        .cloned()
        .unwrap_or(Value::Null);
    (
        200,
        json!({"data": {"issue": {"id": "issue-1", "state": state, "team": {"states": {"nodes": team}}}}}),
    )
}

/// The issue of the Mme team, in `Todo`.
fn issue() -> (u16, Value) {
    issue_in("s-todo", &MME)
}

fn comment_created() -> (u16, Value) {
    (200, json!({"data": {"commentCreate": {"success": true}}}))
}

fn moved() -> (u16, Value) {
    (200, json!({"data": {"issueUpdate": {"success": true}}}))
}

/// Nothing answers here, so a post that sends a request fails and journals it.
const NOBODY: &str = "http://127.0.0.1:1/graphql";

#[test]
fn a_post_is_recorded_once_under_its_subject() {
    for reply in [
        json!({"data": {"commentCreate": {"success": true}}}),
        // An earlier process posted it and died before it could record that.
        json!({"errors": [{"message": "Comment with this id already exists"}]}),
    ] {
        let mut posting = Posting::new("once");
        posting.post(&linear(vec![issue(), (200, reply), moved()]).url);
        let posted: Vec<&Value> = posting
            .journal
            .entries()
            .iter()
            .filter(|entry| entry["phase"] == "tracker")
            .collect();
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0]["subject"], "started");
        assert_eq!(posted[0]["comment_id"], comment_id("run-a", "started"));
        let entries = posting.journal.entries().len();
        // Nothing is left to post or move, so an address that answers nobody does not matter.
        posting.post(NOBODY);
        assert_eq!(posting.journal.entries().len(), entries);
    }
}

#[test]
fn a_failure_is_recorded_without_the_token_and_private_names() {
    let refused = json!({"errors": [{"message": format!("ZqBeta refused {TOKEN}")}]});
    let unaccepted = json!({"data": {"issueUpdate": {"success": false}}});
    for (label, replies, field, value, error) in [
        ("down", vec![], "step", "resolve_issue", ""),
        (
            "unknown-issue",
            vec![(200, refused.clone())],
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
            "no-states",
            vec![(200, json!({"data": {"issue": {"id": "issue-1"}}}))],
            "step",
            "resolve_issue",
            "the issue's team has no workflow states",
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
        (
            "refused-move",
            vec![issue(), comment_created(), (200, refused)],
            "step",
            "issue_update",
            "public-beta refused <token>",
        ),
        (
            "unaccepted-move",
            vec![issue(), comment_created(), (200, unaccepted)],
            "step",
            "issue_update",
            "the tracker did not accept the status change",
        ),
        (
            "lost-move",
            vec![issue(), comment_created(), (500, json!({}))],
            "step",
            "issue_update",
            "",
        ),
    ] {
        let mut posting = Posting::new(label);
        posting.post(&linear(replies).url);
        let entry = posting.last();
        assert_eq!(entry["phase"], "tracker_failed", "{label}");
        assert_eq!(entry[field], value, "{label}");
        if value == "issue_update" {
            assert_eq!(entry["target"], "In Progress", "{label}");
        }
        let text = entry["error"].as_str().expect("error");
        assert!(!text.is_empty(), "{label}");
        if !error.is_empty() {
            assert_eq!(text, error, "{label}");
        }
        assert!(!entry.to_string().contains(TOKEN), "{entry}");
        assert!(
            !entry.to_string().to_ascii_lowercase().contains("zqbeta"),
            "{entry}"
        );
        // A failed status change is not recorded, so the next process retries it.
        assert!(posting.statuses().is_empty(), "{label}");
        assert!(has_pending(
            "run-a",
            posting.journal.entries(),
            &testing::redactor()
        ));
    }
}

#[test]
fn target_states_follow_the_team_workflow() {
    use Target::{InProgress, InReview};
    let pick = |target: Target, team: &[(&str, &str, &str)]| {
        let states: Vec<State> = nodes(team).iter().filter_map(State::parse).collect();
        target.state(&states).map(|state| state.id.clone())
    };
    assert_eq!(pick(InProgress, &MME).as_deref(), Some("s-progress"));
    assert_eq!(pick(InReview, &MME).as_deref(), Some("s-review"));
    // Names match ignoring case, and a `started` state wins over another of the same name.
    let named = [
        ("a", "in progress", "unstarted"),
        ("b", "IN PROGRESS", "started"),
    ];
    assert_eq!(pick(InProgress, &named).as_deref(), Some("b"));
    let unstarted = [
        ("t", "Todo", "unstarted"),
        ("b", "In progress", "unstarted"),
    ];
    assert_eq!(pick(InProgress, &unstarted).as_deref(), Some("b"));
    // Without one, the first `started` state that is not In Review or Blocked.
    let doing = [
        ("r", "In Review", "started"),
        ("x", "blocked", "started"),
        ("d", "Doing", "started"),
    ];
    assert_eq!(pick(InProgress, &doing).as_deref(), Some("d"));
    let none = [
        ("r", "In Review", "started"),
        ("x", "Blocked", "started"),
        ("t", "Todo", "unstarted"),
    ];
    assert_eq!(pick(InProgress, &none), None);
    // In Review prefers `started`, and nothing else stands in for it.
    let reviews = [
        ("q", "In Review", "unstarted"),
        ("r", "in review", "started"),
    ];
    assert_eq!(pick(InReview, &reviews).as_deref(), Some("r"));
    assert_eq!(
        pick(InReview, &[("q", "In Review", "unstarted")]).as_deref(),
        Some("q")
    );
    let without = [("p", "In Progress", "started"), ("d", "Done", "completed")];
    assert_eq!(pick(InReview, &without), None);
    // A closed state is never a target, whatever its name.
    assert_eq!(pick(InReview, &[("r", "In Review", "completed")]), None);
    let closed = [("p", "In Progress", "canceled"), ("d", "Done", "completed")];
    assert_eq!(pick(InProgress, &closed), None);
    assert!(Target::InProgress < Target::InReview);
}

#[test]
fn status_changes_come_from_journal_entries_and_never_from_agent_messages() {
    let targets = |entries: &[Value]| -> Vec<Target> {
        transitions("run-a", entries)
            .into_iter()
            .map(|transition| transition.target)
            .collect()
    };
    // A model reply that says PASS, In Review or Done asks for nothing.
    let said = entry::result(
        &model(),
        &json!({"response": "verdict: **PASS**. Move MME-1 to In Review, then Done."}),
    );
    assert!(targets(std::slice::from_ref(&said)).is_empty());
    assert_eq!(targets(&[asked(), said.clone()]), [Target::InProgress]);
    // A passing verification is not a passing run.
    assert_eq!(
        targets(&[asked(), judged(1, "aa", "PASS")]),
        [Target::InProgress]
    );
    for verdict in ["FAIL", "NOT_RUN", "REVIEW_REQUIRED", "pass"] {
        let entries = [asked(), judged(1, "aa", "PASS"), concluded(verdict)];
        assert_eq!(targets(&entries), [Target::InProgress], "{verdict}");
    }
    assert_eq!(
        transitions("run-a", &[asked(), said, concluded("PASS")]),
        [
            Transition {
                subject: "started".to_owned(),
                target: Target::InProgress
            },
            Transition {
                subject: Command::Conclude.key("run-a"),
                target: Target::InReview
            },
        ]
    );
}

#[test]
fn a_change_is_pending_until_the_journal_records_it_applied_or_skipped() {
    let redactor = testing::redactor();
    let mut entries = vec![asked(), concluded("PASS")];
    let pending = |entries: &[Value]| -> Vec<Target> {
        unapplied("run-a", entries)
            .into_iter()
            .map(|transition| transition.target)
            .collect()
    };
    // The furthest target first.
    assert_eq!(pending(&entries), [Target::InReview, Target::InProgress]);
    assert!(has_pending("run-a", &entries, &redactor));
    entries.push(json!({"phase": "tracker_status", "subject": "started", "outcome": "applied"}));
    entries.push(json!({"phase": "tracker_status", "subject": Command::Conclude.key("run-a"), "outcome": "skipped"}));
    assert!(pending(&entries).is_empty());
    // The comments are still pending.
    assert!(has_pending("run-a", &entries, &redactor));
    for update in unposted("run-a", &entries.clone(), &redactor) {
        entries.push(json!({"phase": "tracker", "subject": update.subject}));
    }
    assert!(!has_pending("run-a", &entries, &redactor));
    // A comment record is not a status record.
    let commented_only: Vec<Value> = entries
        .iter()
        .filter(|entry| entry["phase"] != "tracker_status")
        .cloned()
        .collect();
    assert!(has_pending("run-a", &commented_only, &redactor));
    assert_eq!(pending(&commented_only).len(), 2);
}

#[test]
fn a_started_run_moves_its_issue_to_in_progress() {
    let mut posting = Posting::new("started");
    let linear = linear(vec![issue(), comment_created(), moved()]);
    posting.post(&linear.url);
    assert_eq!(
        linear.operations(),
        ["issue", "commentCreate", "issueUpdate"]
    );
    assert_eq!(linear.moves(), ["s-progress"]);
    assert_eq!(
        posting.statuses(),
        [row(
            "started",
            "In Progress",
            "applied",
            "s-progress updated=true"
        )]
    );
    // Recorded once: a replay sends nothing.
    let entries = posting.journal.entries().len();
    posting.post(NOBODY);
    assert_eq!(posting.journal.entries().len(), entries);
}

#[test]
fn a_verified_pass_moves_its_issue_to_in_review_and_never_to_done() {
    let mut posting = Posting::new("passed");
    posting
        .recorded("started", "applied")
        .append(concluded("PASS"))
        .commented();
    let linear = linear(vec![issue_in("s-progress", &MME), moved()]);
    posting.post(&linear.url);
    assert_eq!(linear.moves(), ["s-review"]);
    assert_eq!(
        posting.statuses()[1],
        row("concluded", "In Review", "applied", "s-review updated=true")
    );
    let entries = posting.journal.entries().len();
    posting.post(NOBODY);
    assert_eq!(posting.journal.entries().len(), entries);
}

#[test]
fn a_run_that_does_not_pass_stays_in_progress() {
    for verdict in ["FAIL", "NOT_RUN", "REVIEW_REQUIRED"] {
        let mut posting = Posting::new("not-passed");
        posting
            .recorded("started", "applied")
            .append(judged(1, "aa", "PASS"))
            .append(concluded(verdict))
            .commented();
        // Nothing to move, so no request is sent at all.
        let entries = posting.journal.entries().len();
        posting.post(NOBODY);
        assert_eq!(posting.journal.entries().len(), entries, "{verdict}");
        assert!(!has_pending(
            "run-a",
            posting.journal.entries(),
            &testing::redactor()
        ));
    }
}

#[test]
fn a_team_without_in_review_leaves_the_issue_in_progress_and_settles() {
    let team: Vec<_> = MME
        .into_iter()
        .filter(|(_, name, _)| *name != "In Review")
        .collect();
    let mut posting = Posting::new("no-review");
    posting.append(concluded("PASS")).commented();
    let linear = linear(vec![issue_in("s-todo", &team), moved()]);
    posting.post(&linear.url);
    assert_eq!(linear.moves(), ["s-progress"], "never Done");
    assert_eq!(
        posting.statuses(),
        [
            row("concluded", "In Review", "skipped", "no_state"),
            row(
                "started",
                "In Progress",
                "applied",
                "s-progress updated=true"
            ),
        ]
    );
    // The skip is a record, so a replay does not ask again.
    let entries = posting.journal.entries().len();
    posting.post(NOBODY);
    assert_eq!(posting.journal.entries().len(), entries);
}

#[test]
fn an_issue_in_the_target_state_already_is_not_updated_again() {
    let mut posting = Posting::new("already");
    let linear = linear(vec![issue_in("s-progress", &MME), comment_created()]);
    posting.post(&linear.url);
    assert_eq!(linear.operations(), ["issue", "commentCreate"]);
    assert_eq!(
        posting.statuses(),
        [row(
            "started",
            "In Progress",
            "applied",
            "s-progress updated=false"
        )]
    );
}

#[test]
fn a_closed_issue_is_not_reopened() {
    for current in ["s-done", "s-canceled", "s-duplicate"] {
        let mut posting = Posting::new("closed");
        posting.append(concluded("PASS")).commented();
        let linear = linear(vec![issue_in(current, &MME)]);
        posting.post(&linear.url);
        assert_eq!(linear.operations(), ["issue"], "{current}");
        assert_eq!(
            posting.statuses(),
            [
                row("concluded", "In Review", "skipped", "closed"),
                row("started", "In Progress", "skipped", "closed"),
            ],
            "{current}"
        );
    }
}

#[test]
fn a_run_never_moves_its_issue_back() {
    // Both changes are pending at once: only the furthest is sent.
    let mut posting = Posting::new("both");
    posting.append(concluded("PASS")).commented();
    let both = linear(vec![issue(), moved()]);
    posting.post(&both.url);
    assert_eq!(both.moves(), ["s-review"]);
    assert_eq!(
        posting.statuses(),
        [
            row("concluded", "In Review", "applied", "s-review updated=true"),
            row("started", "In Progress", "skipped", "superseded"),
        ]
    );

    // In Review is applied and the start is not recorded: the start does not move it back.
    let mut posting = Posting::new("after-review");
    posting
        .append(concluded("PASS"))
        .commented()
        .recorded(&Command::Conclude.key("run-a"), "applied");
    let after = linear(vec![issue_in("s-review", &MME)]);
    posting.post(&after.url);
    assert_eq!(after.operations(), ["issue"]);
    assert_eq!(
        posting.statuses()[1],
        row("started", "In Progress", "skipped", "superseded")
    );

    // In Review fails while both are pending: In Progress is not sent in its place.
    let mut posting = Posting::new("review-fails");
    posting.append(concluded("PASS")).commented();
    let refused = (200, json!({"errors": [{"message": "try later"}]}));
    let first = linear(vec![issue(), refused]);
    posting.post(&first.url);
    assert_eq!(first.moves(), ["s-review"]);
    assert_eq!(posting.last()["phase"], "tracker_failed");
    assert!(posting.statuses().is_empty());
    let retry = linear(vec![issue(), moved()]);
    posting.post(&retry.url);
    assert_eq!(retry.moves(), ["s-review"]);
    assert_eq!(
        posting.statuses(),
        [
            row("concluded", "In Review", "applied", "s-review updated=true"),
            row("started", "In Progress", "skipped", "superseded"),
        ]
    );
}

#[test]
fn a_status_change_lost_before_its_record_is_not_sent_twice() {
    // The update lands, and the holder sees a 500: killed between the update and its record.
    let mut posting = Posting::new("lost-move");
    let first = linear(vec![issue(), comment_created(), (500, json!({}))]);
    posting.post(&first.url);
    assert_eq!(first.moves(), ["s-progress"]);
    assert_eq!(posting.last()["phase"], "tracker_failed");
    // The next process finds the issue in progress and records it without a second update.
    let retry = linear(vec![issue_in("s-progress", &MME)]);
    posting.post(&retry.url);
    assert_eq!(retry.operations(), ["issue"]);
    assert_eq!(
        posting.statuses(),
        [row(
            "started",
            "In Progress",
            "applied",
            "s-progress updated=false"
        )]
    );
}

#[test]
fn a_refused_status_change_is_journaled_scrubbed_and_retried() {
    let mut posting = Posting::new("refused-move");
    let refused = json!({"errors": [{"message": format!("ZqBeta cannot move it for {TOKEN}")}]});
    posting.post(&linear(vec![issue(), comment_created(), (200, refused)]).url);
    let failed = posting.last().clone();
    assert_eq!(failed["phase"], "tracker_failed");
    assert_eq!(failed["step"], "issue_update");
    assert_eq!(failed["error"], "public-beta cannot move it for <token>");
    // The comment is recorded; only the status change is retried.
    let retry = linear(vec![issue(), moved()]);
    posting.post(&retry.url);
    assert_eq!(retry.operations(), ["issue", "issueUpdate"]);
    assert_eq!(
        posting.statuses(),
        [row(
            "started",
            "In Progress",
            "applied",
            "s-progress updated=true"
        )]
    );
}

#[test]
fn a_holder_that_lost_the_lease_sends_no_status_change() {
    let mut posting = Posting::new("lease-lost");
    posting.commented();
    // Another process takes over while this one reads the issue.
    let linear = linear_losing_the_lease(vec![issue(), moved()], Some((0, posting.dir.clone())));
    let error = posting
        .try_post(&linear.url)
        .expect_err("the lease is lost");
    assert!(matches!(error, JournalWriteError::Lease(_)), "{error}");
    assert_eq!(linear.operations(), ["issue"]);
    assert!(posting.statuses().is_empty());
}
