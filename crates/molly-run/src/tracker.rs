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
//! A tracker failure never changes a run's verdict: it is journaled as
//! `tracker_failed` and retried by the next process that posts. The token is read from
//! the environment by the caller, never written to state, receipts, evidence or logs,
//! and is removed from any error text. Linear error text in `tracker_failed` is also
//! passed through the scrub map.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use molly_redaction::strtr_ignore_ascii_case;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::command::Command;
use crate::durable::Lease;
use crate::local_url;
use crate::old_journal::{Journal, JournalWriteError};
use crate::old_store::Checkpoints;

/// Where and how to post. `Debug` hides the token.
#[derive(Clone)]
pub struct TrackerConfig {
    /// Linear's GraphQL endpoint. https, or http on loopback (for tests).
    pub url: String,
    /// The issue to comment on, such as `MME-9531`.
    pub issue: String,
    pub token: String,
    /// Private-codename substitutions from the Linear scrub map. Hidden in `Debug`.
    pub(crate) names: Vec<(Vec<u8>, String)>,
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

impl TrackerConfig {
    /// Build a config. The caller has already checked the URL and loaded the map.
    #[must_use]
    pub fn new(url: String, issue: String, token: String, names: Vec<(Vec<u8>, String)>) -> Self {
        Self {
            url,
            issue,
            token,
            names,
        }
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
        let Some(command) = Command::parse(entry) else {
            continue;
        };
        let subject = command.key(run_id);
        match command {
            Command::Verify {
                attempt,
                diff_sha256,
            } => {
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
                found.push(Update {
                    subject,
                    kind: "verdict",
                    body: format!(
                        "Independent verdict for attempt {attempt}: **{outcome}**.\n\n- diff sha256: `{diff_sha256}`\n- verdict sha256: `{}`\n- evidence: `<evidence>/{run_id}/verify/attempt-{attempt}/verdict.json`\n- protected tests confirmed: {}",
                        verdict_digest(&result["verdict"]),
                        if confirmed.is_empty() { "none".to_owned() } else { confirmed },
                    ),
                });
            }
            Command::Conclude => {
                let result = &entry["result"];
                found.push(Update {
                    subject,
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

/// Updates that do not yet have a `tracker` journal record.
#[must_use]
pub fn unposted(run_id: &str, entries: &[Value]) -> Vec<Update> {
    updates(run_id, entries)
        .into_iter()
        .filter(|update| {
            !entries.iter().any(|entry| {
                entry["phase"] == "tracker" && entry["subject"] == update.subject.as_str()
            })
        })
        .collect()
}

/// Why `--tracker-url` was refused, if it was.
#[must_use]
pub fn tracker_url_error(url: &str) -> Option<String> {
    local_url::check_https_or_loopback_http(url)
        .err()
        .map(|error| error.to_string())
}

/// The loaded Linear scrub map. `Debug` hides the keys.
pub struct ScrubMap {
    /// Private name → public substitute pairs, in file order (later keys win).
    pub names: Vec<(Vec<u8>, String)>,
    /// True when no map file was present or the object was empty.
    pub missing: bool,
}

impl std::fmt::Debug for ScrubMap {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScrubMap")
            .field("names", &format_args!("{} entries", self.names.len()))
            .field("missing", &self.missing)
            .finish()
    }
}

/// Load the Linear scrub map (private name → public substitute).
///
/// `MOLLY_SCRUB_MAP` overrides the default `~/.config/molly/linear-scrub.json`.
/// A missing default file, or an empty object, is an empty map (`missing` is true).
/// A default path that exists but is not a readable regular file (a directory or a
/// dangling symlink) is an error, the same as an explicit path that cannot be read.
/// A named path that cannot be read, or a file that is not a JSON object of strings,
/// is an error so a bad map cannot leak.
pub fn load_codename_map() -> Result<ScrubMap, String> {
    load_codename_map_at(
        std::env::var_os("MOLLY_SCRUB_MAP").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

fn load_codename_map_at(
    explicit: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Result<ScrubMap, String> {
    let (path, required) = match explicit {
        Some(path) => (path, true),
        None => {
            let Some(home) = home else {
                return Ok(ScrubMap {
                    names: Vec::new(),
                    missing: true,
                });
            };
            (home.join(".config/molly/linear-scrub.json"), false)
        }
    };
    match inspect_scrub_map_path(&path, required)? {
        None => Ok(ScrubMap {
            names: Vec::new(),
            missing: true,
        }),
        Some(path) => {
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("cannot read scrub map {}: {error}", path.display()))?;
            let names = parse_codename_map(&text)?;
            let missing = names.is_empty();
            Ok(ScrubMap { names, missing })
        }
    }
}

fn inspect_scrub_map_path(path: &Path, required: bool) -> Result<Option<PathBuf>, String> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !required => Ok(None),
        Err(error) => Err(format!("cannot read scrub map {}: {error}", path.display())),
        Ok(meta) => {
            let regular = if meta.is_symlink() {
                std::fs::metadata(path)
                    .map(|target| target.is_file())
                    .unwrap_or(false)
            } else {
                meta.is_file()
            };
            if regular {
                Ok(Some(path.to_path_buf()))
            } else {
                Err(format!(
                    "cannot read scrub map {}: not a readable file",
                    path.display()
                ))
            }
        }
    }
}

fn parse_codename_map(text: &str) -> Result<Vec<(Vec<u8>, String)>, String> {
    let value: Value = serde_json::from_str(text).map_err(|error| format!("scrub map: {error}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "scrub map must be a JSON object of string substitutes".to_owned())?;
    let mut names = Vec::with_capacity(object.len());
    for (key, value) in object {
        if key.is_empty() {
            return Err("scrub map keys must not be empty".to_owned());
        }
        let substitute = value
            .as_str()
            .ok_or_else(|| "scrub map must be a JSON object of string substitutes".to_owned())?;
        names.push((key.as_bytes().to_vec(), substitute.to_owned()));
    }
    Ok(names)
}

fn apply_names(names: &[(Vec<u8>, String)], text: &str) -> String {
    if names.is_empty() {
        return text.to_owned();
    }
    String::from_utf8(strtr_ignore_ascii_case(text.as_bytes(), names))
        .unwrap_or_else(|error| String::from_utf8_lossy(&error.into_bytes()).into_owned())
}

fn scrub(token: &str, text: impl std::fmt::Display) -> String {
    text.to_string().replace(token, "<token>")
}

fn graphql(config: &TrackerConfig, query: &str, variables: &Value) -> Result<Value, String> {
    if let Some(error) = tracker_url_error(&config.url) {
        return Err(error.to_string());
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
    if config.names.is_empty() {
        note(
            log,
            "tracker.warn",
            json!({"reason": "no scrub map (empty or missing)"}),
        );
    }
    let fail = |log: &mut Checkpoints, mut data: Value| {
        let scrubbed = apply_names(
            &config.names,
            &scrub(&config.token, data["error"].as_str().unwrap_or_default()),
        );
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
        let body = apply_names(&config.names, &update.body);
        let outcome = graphql(
            config,
            "mutation($id: String!, $issueId: String!, $body: String!) { commentCreate(input: {id: $id, issueId: $issueId, body: $body}) { success } }",
            &json!({"id": id, "issueId": issue, "body": body}),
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

/// Post every journal subject that has no tracker record yet, in order, stopping at
/// the first failure. A failure is journaled as `tracker_failed` and never changes the
/// run's verdict; the next process that posts retries.
///
/// # Errors
///
/// An append failure or a lost lease is returned; request failures are journaled.
pub fn post(
    config: &TrackerConfig,
    run_id: &str,
    journal: &mut crate::journal::Journal,
    lease: &Lease,
) -> Result<(), crate::journal::JournalWriteError> {
    let pending: Vec<Update> = unposted(run_id, journal.entries());
    if pending.is_empty() {
        return Ok(());
    }
    lease.check()?;
    let issue = match resolve_issue(config) {
        Ok(id) => id,
        Err(error) => {
            let error = apply_names(&config.names, &scrub(&config.token, &error));
            journal.append(
                json!({"phase": "tracker_failed", "step": "resolve_issue", "error": error}),
            )?;
            return Ok(());
        }
    };
    for update in pending {
        lease.check()?;
        let id = comment_id(run_id, &update.subject);
        let body = apply_names(&config.names, &update.body);
        match create_comment(config, &issue, &id, &body) {
            Ok(()) => journal.append(
                json!({"phase": "tracker", "subject": &update.subject, "comment_id": &id}),
            )?,
            Err(error) => {
                let error = apply_names(&config.names, &scrub(&config.token, &error));
                journal.append(
                    json!({"phase": "tracker_failed", "kind": update.kind, "error": error}),
                )?;
                return Ok(());
            }
        }
    }
    Ok(())
}

fn resolve_issue(config: &TrackerConfig) -> Result<String, String> {
    match graphql(
        config,
        "query($id: String!) { issue(id: $id) { id } }",
        &json!({"id": config.issue}),
    ) {
        Ok(document) => match document["data"]["issue"]["id"].as_str() {
            Some(id) => Ok(id.to_owned()),
            None => Err(first_error(&document).unwrap_or_else(|| "issue not found".to_owned())),
        },
        Err(error) => Err(error),
    }
}

fn create_comment(config: &TrackerConfig, issue: &str, id: &str, body: &str) -> Result<(), String> {
    match graphql(
        config,
        "mutation($id: String!, $issueId: String!, $body: String!) { commentCreate(input: {id: $id, issueId: $issueId, body: $body}) { success } }",
        &json!({"id": id, "issueId": issue, "body": body}),
    ) {
        Ok(document) => match first_error(&document) {
            None => {
                if document["data"]["commentCreate"]["success"] == true {
                    Ok(())
                } else {
                    Err("the tracker did not accept the comment".to_owned())
                }
            }
            Some(message) => {
                let lower = message.to_ascii_lowercase();
                if lower.contains("already exist") || lower.contains("duplicate") {
                    Ok(())
                } else {
                    Err("the tracker did not accept the comment".to_owned())
                }
            }
        },
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
