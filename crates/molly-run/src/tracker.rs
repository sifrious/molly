//! Opt-in Linear tracker adapter (MME-9531), fed from the command journal.
//!
//! Off unless [`Options::tracker`](crate::Options) is set. When on, it posts one comment
//! per journal subject: the run starting, each independent verdict, and the conclusion.
//! Everything posted is derived from journal entries, never from agent messages.
//!
//! Idempotency has two layers:
//! - A post is recorded in the journal (`tracker` entry, keyed by the subject), so a
//!   replay or recovery skips subjects already posted.
//! - The comment id is derived from the subject's key, so if a holder is killed *between*
//!   the post and the journal record, the retry sends the same id and Linear refuses the
//!   duplicate, which this adapter treats as already posted.
//!
//! A tracker failure never changes a run's verdict: it is checkpointed as
//! `tracker.failed` and retried on the next replay. The token is read from the
//! environment by the caller, never written to state, receipts, evidence or logs, and is
//! removed from any error text.

use std::collections::HashSet;
use std::time::Duration;

use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::durable::{Checkpoints, Lease};
use crate::journal::{Journal, JournalWriteError};
use crate::local_url;

/// Where and how to post. `Debug` hides the token.
#[derive(Clone)]
pub struct TrackerConfig {
    /// Linear's GraphQL endpoint. https, or http on loopback (for tests).
    pub url: String,
    /// The issue to comment on, such as `MME-9531`.
    pub issue: String,
    pub token: String,
}

impl std::fmt::Debug for TrackerConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TrackerConfig")
            .field("url", &self.url)
            .field("issue", &self.issue)
            .field("token", &"<hidden>")
            .finish()
    }
}

/// One thing to post, derived from the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// The journal subject: `started`, or a result entry's key.
    pub subject: String,
    pub kind: &'static str,
    pub body: String,
}

/// A UUID-shaped comment id that is the same for the same run and subject.
#[must_use]
pub fn comment_id(run_id: &str, subject: &str) -> String {
    let hash = sha256_hex(format!("{run_id}|tracker|{subject}").as_bytes());
    let h = |from: usize, to: usize| hash.get(from..to).unwrap_or("0");
    let variant =
        ['8', '9', 'a', 'b'][usize::from(u8::from_str_radix(h(16, 17), 16).unwrap_or(0)) % 4];
    format!(
        "{}-{}-4{}-{variant}{}-{}",
        h(0, 8),
        h(8, 12),
        h(13, 16),
        h(17, 20),
        h(20, 32)
    )
}

fn verdict_digest(verdict: &Value) -> String {
    // The same bytes the evidence bundle writes for `verdict.json`.
    sha256_hex(&serde_json::to_vec_pretty(verdict).unwrap_or_default())
}

/// Derive the updates from journal entries, in journal order.
#[must_use]
pub fn updates(run_id: &str, entries: &[Value]) -> Vec<Update> {
    let mut found = Vec::new();
    if let Some(first) = entries.iter().find(|entry| entry["phase"] == "intent") {
        found.push(Update {
            subject: "started".to_owned(),
            kind: "started",
            body: format!(
                "Molly run `{run_id}` started (epoch {}). First journaled step: `{}`.",
                first["epoch"],
                first["command"].as_str().unwrap_or("?")
            ),
        });
    }
    for entry in entries.iter().filter(|entry| entry["phase"] == "result") {
        let key = entry["key"].as_str().unwrap_or_default().to_owned();
        match entry["command"].as_str() {
            Some("verify") => {
                let result = &entry["result"];
                let outcome = result["verdict"]["outcome"].as_str().unwrap_or("NOT_RUN");
                let confirmed = result["verdict"]["checks"]
                    .as_array()
                    .and_then(|checks| checks.iter().find(|check| check["check"] == "commands"))
                    .and_then(|check| check["detail"]["protected_tests_confirmed"].as_array())
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                let attempt = &entry["inputs"]["attempt"];
                found.push(Update {
                    subject: key,
                    kind: "verdict",
                    body: format!(
                        "Independent verdict for attempt {attempt}: **{outcome}**.\n\n- diff sha256: `{}`\n- verdict sha256: `{}`\n- evidence: `<evidence>/{run_id}/verify/attempt-{attempt}/verdict.json`\n- protected tests confirmed: {}",
                        result["diff_sha256"].as_str().unwrap_or("?"),
                        verdict_digest(&result["verdict"]),
                        if confirmed.is_empty() { "none".to_owned() } else { confirmed },
                    ),
                });
            }
            Some("conclude") => {
                let result = &entry["result"];
                found.push(Update {
                    subject: key,
                    kind: "concluded",
                    body: format!(
                        "Run `{run_id}` concluded: **{}** after {} attempt(s), {} failed, {}+{} tokens.\n\n- evidence: `<evidence>/{run_id}/` (see `bundle.sha256`)",
                        result["verdict"].as_str().unwrap_or("NOT_RUN"),
                        result["attempts"],
                        result["failed_attempts"],
                        result["prompt_tokens"],
                        result["completion_tokens"],
                    ),
                });
            }
            _ => {}
        }
    }

    let mut seen = HashSet::new();
    found.retain(|update| seen.insert(update.subject.clone()));
    found
}

fn allowed_url(url: &str) -> bool {
    local_url::is_https_or_loopback_http(url)
}

fn scrub(token: &str, text: impl std::fmt::Display) -> String {
    text.to_string().replace(token, "<token>")
}

fn graphql(config: &TrackerConfig, query: &str, variables: &Value) -> Result<Value, String> {
    if !allowed_url(&config.url) {
        return Err("tracker url must be https (or http on loopback)".to_owned());
    }
    let agent = ureq::AgentBuilder::new().redirects(0).build();
    let response = agent
        .post(&config.url)
        .set("Authorization", &config.token)
        .timeout(Duration::from_secs(15))
        .send_json(json!({"query": query, "variables": variables}))
        .map_err(|error| scrub(&config.token, error))?;
    let document: Value = response
        .into_json()
        .map_err(|error| scrub(&config.token, error))?;

    Ok(document)
}

fn first_error(document: &Value) -> Option<String> {
    document["errors"]
        .as_array()
        .and_then(|errors| errors.first())
        .map(|error| error["message"].as_str().unwrap_or("error").to_owned())
}

/// Post every journal subject that has no tracker record yet. Stops at the first
/// failure. Returns how many comments were posted.
///
/// A failure is checkpointed and never returned as an error: the run's verdict does not
/// depend on the tracker.
pub fn sync(
    config: &TrackerConfig,
    run_id: &str,
    journal: &mut Journal,
    log: &mut Checkpoints,
    lease: &Lease,
) -> Result<usize, JournalWriteError> {
    let pending: Vec<Update> = updates(run_id, &journal.entries())
        .into_iter()
        .filter(|update| !journal.tracker_posted(&update.subject))
        .collect();
    if pending.is_empty() {
        return Ok(0);
    }
    let note = |log: &mut Checkpoints, event: &str, data: Value| {
        let _ = log.append(event, &data);
    };
    let fail = |log: &mut Checkpoints, mut data: Value| {
        let scrubbed = scrub(&config.token, data["error"].as_str().unwrap_or_default());
        data["error"] = json!(scrubbed);
        note(log, "tracker.failed", data);
    };

    lease.check().map_err(JournalWriteError::Lease)?;
    let issue = match graphql(
        config,
        "query($id: String!) { issue(id: $id) { id } }",
        &json!({"id": config.issue}),
    ) {
        Ok(document) => match document["data"]["issue"]["id"].as_str() {
            Some(id) => id.to_owned(),
            None => {
                let why = first_error(&document).unwrap_or_else(|| "issue not found".to_owned());
                fail(
                    log,
                    json!({"step": "resolve_issue", "error": scrub(&config.token, why)}),
                );
                return Ok(0);
            }
        },
        Err(error) => {
            fail(log, json!({"step": "resolve_issue", "error": error}));
            return Ok(0);
        }
    };

    let mut posted = 0;
    for update in pending {
        lease.check().map_err(JournalWriteError::Lease)?;
        let id = comment_id(run_id, &update.subject);
        let outcome = graphql(
            config,
            "mutation($id: String!, $issueId: String!, $body: String!) { commentCreate(input: {id: $id, issueId: $issueId, body: $body}) { success } }",
            &json!({"id": id, "issueId": issue, "body": update.body}),
        );
        let done = match outcome {
            Ok(document) => match first_error(&document) {
                None => document["data"]["commentCreate"]["success"] == true,
                Some(message) => {
                    // The same id twice means an earlier attempt already landed.
                    let lower = message.to_ascii_lowercase();
                    lower.contains("already exist") || lower.contains("duplicate")
                }
            },
            Err(error) => {
                fail(log, json!({"kind": update.kind, "error": error}));
                return Ok(posted);
            }
        };
        if !done {
            fail(
                log,
                json!({"kind": update.kind, "error": "the tracker did not accept the comment"}),
            );
            return Ok(posted);
        }
        journal.record_tracker(&update.subject, &id)?;
        note(
            log,
            "tracker.posted",
            json!({"kind": update.kind, "comment_id": id}),
        );
        posted += 1;
    }

    Ok(posted)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(allowed_url("https://api.linear.app/graphql"));
        assert!(allowed_url("http://127.0.0.1:9/graphql"));
        assert!(allowed_url("http://localhost:9/graphql"));
        assert!(allowed_url("http://[::1]:9/graphql"));
        assert!(allowed_url("http://127.0.0.2/graphql"));
        assert!(!allowed_url("http://api.linear.app/graphql"));
        assert!(!allowed_url("http://evil.example/graphql"));
        assert!(!allowed_url("file:///etc/passwd"));
        // userinfo: the host is the LAN address, not localhost
        assert!(!allowed_url("http://localhost:1@10.0.0.45:9/graphql"));
        assert!(!allowed_url("http://127.0.0.1:1@10.0.0.45:9/graphql"));
        assert!(!allowed_url(
            "https://user:lin_api_SECRET@api.linear.app/graphql"
        ));
        // suffix / sibling names
        assert!(!allowed_url("http://localhost./graphql"));
        assert!(!allowed_url("http://localhost.evil.com/graphql"));
        assert!(!allowed_url("http://127.0.0.1.evil.com/graphql"));
        // percent-encoded hosts
        assert!(!allowed_url("http://localhost%2eevil.com/graphql"));
        assert!(!allowed_url("http://127.0.0.1%2eevil.com/graphql"));
        assert!(!allowed_url("http://%6cocalhost/graphql"));
        assert!(!allowed_url("http://::1/graphql"));
    }

    #[test]
    fn updates_are_deduped_by_subject() {
        let entries = vec![
            json!({"phase": "intent", "epoch": 1, "command": "model_request", "key": "k1"}),
            json!({"phase": "result", "command": "verify", "key": "same", "inputs": {"attempt": 1}, "result": {"diff_sha256": "aa", "verdict": {"outcome": "FAIL", "checks": []}}}),
            json!({"phase": "result", "command": "verify", "key": "same", "inputs": {"attempt": 1}, "result": {"diff_sha256": "bb", "verdict": {"outcome": "PASS", "checks": []}}}),
        ];
        let found = updates("run-a", &entries);
        assert_eq!(
            found
                .iter()
                .map(|update| update.subject.as_str())
                .collect::<Vec<_>>(),
            vec!["started", "same"]
        );
        assert!(found[1].body.contains("**FAIL**"));
    }

    #[test]
    fn debug_never_shows_the_token() {
        let config = TrackerConfig {
            url: "https://x".to_owned(),
            issue: "MME-1".to_owned(),
            token: "lin_api_SECRET".to_owned(),
        };
        assert!(!format!("{config:?}").contains("SECRET"));
    }

    #[test]
    fn updates_come_from_journal_entries_in_order() {
        let entries = vec![
            json!({"phase": "intent", "epoch": 1, "command": "model_request", "key": "k1"}),
            json!({"phase": "result", "command": "verify", "key": "k2", "inputs": {"attempt": 1}, "result": {"diff_sha256": "dd", "verdict": {"outcome": "PASS", "checks": [{"check": "commands", "detail": {"protected_tests_confirmed": ["t_one"]}}]}}}),
            json!({"phase": "result", "command": "conclude", "key": "k3", "result": {"verdict": "FAIL", "attempts": 1, "failed_attempts": 1, "prompt_tokens": 3, "completion_tokens": 4}}),
        ];
        let found = updates("run-a", &entries);
        assert_eq!(
            found.iter().map(|update| update.kind).collect::<Vec<_>>(),
            vec!["started", "verdict", "concluded"]
        );
        assert!(found[1].body.contains("**PASS**") && found[1].body.contains("`dd`"));
        assert!(found[1].body.contains("t_one"));
        assert!(!found.iter().any(|update| update.body.contains("/Users/")));
    }
}
