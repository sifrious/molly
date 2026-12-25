//! Opt-in Linear tracker adapter (MME-9531, MME-10103), fed from the command journal.
//!
//! Off unless [`Options::tracker`](crate::Options) is set. When on, it posts one comment
//! per journal subject: the run starting, each independent verdict, and the conclusion.
//! It also moves the issue: to `In Progress` when the run starts, and to `In Review` when
//! the run concludes with a verified PASS. It never moves an issue to `Done`.
//! Everything posted or moved is derived from journal entries, never from agent messages.
//!
//! Idempotency has two layers:
//! - A post is recorded in the journal (`tracker` entry, keyed by the subject), so a
//!   replay or recovery skips subjects already posted. A status change is recorded the
//!   same way as a `tracker_status` entry, whether it was applied or skipped.
//! - The comment id is derived from the subject's key, so if a holder is killed *between*
//!   the post and the journal record, the retry sends the same id and Linear refuses the
//!   duplicate, which this adapter treats as already posted. A status change needs no id:
//!   the retry finds the issue in the target state and records it without a request.
//!
//! A tracker failure never changes a run's verdict: it is journaled as
//! `tracker_failed` and retried by the next process that posts. The token is read from
//! the environment by the caller, never written to the journal, the evidence or a log,
//! and is removed from any error text. Linear error text in `tracker_failed` is also
//! passed through the scrub map.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use molly_redaction::{Redactor, strtr_ignore_ascii_case};
use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::bundle::document;
use crate::command::Command;
use crate::durable::Lease;
use crate::journal::{Journal, JournalWriteError};
use crate::{local_url, view};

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

/// Derive the updates from journal entries, in journal order.
/// The bodies show no secret that `redactor` knows.
#[must_use]
pub fn updates(run_id: &str, entries: &[Value], redactor: &Redactor) -> Vec<Update> {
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
    found.extend(
        entries
            .iter()
            .filter(|entry| entry["phase"] == "result")
            .filter_map(|entry| result_update(run_id, entry, redactor)),
    );

    let mut seen = HashSet::new();
    found.retain(|update| seen.insert(update.subject.clone()));
    for update in &mut found {
        update.body = String::from_utf8_lossy(&redactor.text(update.body.as_bytes())).into_owned();
    }
    found
}

/// The comment about one result in the journal, or `None` when nothing is posted about it.
fn result_update(run_id: &str, entry: &Value, redactor: &Redactor) -> Option<Update> {
    let command = Command::parse(entry)?;
    let subject = command.key(run_id);
    let result = &entry["result"];
    let (kind, body) = match command {
        Command::Verify {
            attempt,
            diff_sha256,
        } => {
            let outcome = result["verdict"]["outcome"].as_str().unwrap_or("NOT_RUN");
            (
                "verdict",
                format!(
                    "Independent verdict for attempt {attempt}: **{outcome}**.\n\n- diff sha256: `{diff_sha256}`\n- verdict sha256: `{}`\n- evidence: `<evidence>/{run_id}/verify/attempt-{attempt}/verdict.json`\n- protected tests confirmed: {}",
                    sha256_hex(&document(redactor, &result["verdict"])),
                    confirmed_tests(&result["verdict"]),
                ),
            )
        }
        Command::Conclude => (
            "concluded",
            format!(
                "Run `{run_id}` concluded: **{}** after {} attempt(s), {} failed, {}.\n\n- evidence: `<evidence>/{run_id}/` (see `bundle.sha256`)",
                result["verdict"].as_str().unwrap_or("NOT_RUN"),
                result["attempts"],
                result["failed_attempts"],
                tokens(result),
            ),
        ),
        _ => return None,
    };
    Some(Update {
        subject,
        kind,
        body,
    })
}

/// The tokens of a concluded run. A total that leaves out requests says so. A conclusion from
/// before accounting schema 2 has no `completeness` and reads as it did then.
fn tokens(result: &Value) -> String {
    let (prompt, completion) = (&result["prompt_tokens"], &result["completion_tokens"]);
    match result["accounting"]["completeness"].as_str() {
        Some("unknown") => "tokens unknown, because no request reported them".to_owned(),
        Some("partial") => {
            format!("{prompt}+{completion} tokens from the requests that reported them (partial)")
        }
        _ => format!("{prompt}+{completion} tokens"),
    }
}

/// The names of the protected tests that the verifier confirmed, or `none`.
fn confirmed_tests(verdict: &Value) -> String {
    verdict["checks"]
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
        .filter(|names| !names.is_empty())
        .unwrap_or_else(|| "none".to_owned())
}

/// Updates that do not yet have a `tracker` journal record.
#[must_use]
pub fn unposted(run_id: &str, entries: &[Value], redactor: &Redactor) -> Vec<Update> {
    updates(run_id, entries, redactor)
        .into_iter()
        .filter(|update| {
            !entries.iter().any(|entry| {
                entry["phase"] == "tracker" && entry["subject"] == update.subject.as_str()
            })
        })
        .collect()
}

/// A Linear workflow state that Molly moves an issue to. A later variant is further along,
/// and a run never moves its issue back to an earlier one. There is no `Done`: a person
/// marks an issue done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// The run started.
    InProgress,
    /// The run concluded with a verified PASS.
    InReview,
}

impl Target {
    /// The workflow state name that this target matches, ignoring ASCII case.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Target::InProgress => "In Progress",
            Target::InReview => "In Review",
        }
    }

    /// The team's workflow state for this target, or `None` when the team has none.
    ///
    /// `In Progress` is the state of that name with type `started`, else any state of that
    /// name, else the first `started` state that is not `In Review` or `Blocked`.
    /// `In Review` is the state of that name, preferring type `started`. A state of type
    /// `completed`, `canceled` or `duplicate` is never chosen, whatever its name.
    fn state(self, states: &[State]) -> Option<&State> {
        let open = || states.iter().filter(|state| !state.is_closed());
        let named = |state: &&State| state.name.eq_ignore_ascii_case(self.name());
        let started = |state: &&State| state.kind == "started";
        open()
            .find(|state| named(state) && started(state))
            .or_else(|| open().find(named))
            .or_else(|| match self {
                Target::InProgress => open().find(|state| {
                    started(state)
                        && !["In Review", "Blocked"]
                            .iter()
                            .any(|name| state.name.eq_ignore_ascii_case(name))
                }),
                Target::InReview => None,
            })
    }
}

/// One status change that the journal asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    /// The journal subject that asks for it: `started`, or the conclusion's key.
    pub subject: String,
    pub target: Target,
}

/// Derive the status changes from journal entries: `In Progress` once the run has an
/// `intent`, and `In Review` once the run has concluded with a verified `PASS`. A
/// conclusion of `FAIL`, `NOT_RUN` or any other verdict asks for nothing, so the issue
/// stays `In Progress`.
#[must_use]
pub fn transitions(run_id: &str, entries: &[Value]) -> Vec<Transition> {
    let mut found = Vec::new();
    if entries.iter().any(|entry| entry["phase"] == "intent") {
        found.push(Transition {
            subject: "started".to_owned(),
            target: Target::InProgress,
        });
    }
    if view::conclusion(entries).is_some_and(|conclusion| conclusion["verdict"] == "PASS") {
        found.push(Transition {
            subject: Command::Conclude.key(run_id),
            target: Target::InReview,
        });
    }
    found
}

/// Status changes that do not yet have a `tracker_status` journal record, the furthest
/// target first.
#[must_use]
pub fn unapplied(run_id: &str, entries: &[Value]) -> Vec<Transition> {
    let mut pending: Vec<Transition> = transitions(run_id, entries)
        .into_iter()
        .filter(|transition| status_record(entries, &transition.subject).is_none())
        .collect();
    pending.sort_by_key(|transition| Reverse(transition.target));
    pending
}

/// True when a comment or a status change has no journal record yet. A replay of a
/// concluded run takes the lease only when this is true.
#[must_use]
pub fn has_pending(run_id: &str, entries: &[Value], redactor: &Redactor) -> bool {
    !unposted(run_id, entries, redactor).is_empty() || !unapplied(run_id, entries).is_empty()
}

fn status_record<'a>(entries: &'a [Value], subject: &str) -> Option<&'a Value> {
    entries
        .iter()
        .find(|entry| entry["phase"] == "tracker_status" && entry["subject"] == subject)
}

/// A workflow state of the issue's team, as Linear returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    id: String,
    name: String,
    /// Linear's state type: `triage`, `backlog`, `unstarted`, `started`, `completed`,
    /// `canceled` or `duplicate`.
    kind: String,
}

impl State {
    fn parse(node: &Value) -> Option<Self> {
        Some(Self {
            id: node["id"].as_str()?.to_owned(),
            name: node["name"].as_str()?.to_owned(),
            kind: node["type"].as_str()?.to_owned(),
        })
    }

    /// Done, canceled or a duplicate.
    fn is_closed(&self) -> bool {
        matches!(self.kind.as_str(), "completed" | "canceled" | "duplicate")
    }
}

/// The issue as Linear returned it when this process started to post.
#[derive(Debug)]
struct Issue {
    id: String,
    state: Option<State>,
    states: Vec<State>,
}

/// What one status change does, decided from the journal and the issue alone.
#[derive(Debug, PartialEq, Eq)]
enum Step<'a> {
    /// Record the change as skipped for this reason, and send nothing.
    Skip(&'static str),
    /// The issue is in the target state already: record the change as applied, and send
    /// nothing.
    Already(&'a State),
    /// Send `issueUpdate` to move the issue to this state.
    Move(&'a State),
}

fn step<'a>(
    run_id: &str,
    entries: &[Value],
    issue: &'a Issue,
    transition: &Transition,
) -> Step<'a> {
    // A run never moves its issue back: once a further target is applied, this one is done.
    let superseded = transitions(run_id, entries).iter().any(|other| {
        other.target > transition.target
            && status_record(entries, &other.subject)
                .is_some_and(|record| record["outcome"] == "applied")
    });
    if superseded {
        return Step::Skip("superseded");
    }
    let Some(state) = transition.target.state(&issue.states) else {
        return Step::Skip("no_state");
    };
    match &issue.state {
        Some(current) if current.id == state.id => Step::Already(state),
        // A person closed the issue, and Molly does not reopen it.
        Some(current) if current.is_closed() => Step::Skip("closed"),
        _ => Step::Move(state),
    }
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

/// Post every journal subject that has no tracker record yet, in order, then apply the
/// status changes that have no record, the furthest target first. Stops at the first
/// failure. A failure is journaled as `tracker_failed` and never changes the run's
/// verdict; the next process that posts retries.
///
/// # Errors
///
/// An append failure or a lost lease is returned; request failures are journaled.
pub fn post(
    config: &TrackerConfig,
    run_id: &str,
    journal: &mut Journal,
    lease: &Lease,
) -> Result<(), JournalWriteError> {
    let pending: Vec<Update> = unposted(run_id, journal.entries(), &Redactor::of_process());
    let moves = unapplied(run_id, journal.entries());
    if pending.is_empty() && moves.is_empty() {
        return Ok(());
    }
    let scrub_error = |error: &str| apply_names(&config.names, &scrub(&config.token, error));
    lease.check()?;
    let issue = match resolve_issue(config) {
        Ok(issue) => issue,
        Err(error) => {
            journal.append(
                json!({"phase": "tracker_failed", "step": "resolve_issue", "error": scrub_error(&error)}),
            )?;
            return Ok(());
        }
    };
    for update in pending {
        lease.check()?;
        let id = comment_id(run_id, &update.subject);
        let body = apply_names(&config.names, &update.body);
        match create_comment(config, &issue.id, &id, &body) {
            Ok(()) => journal.append(
                json!({"phase": "tracker", "subject": &update.subject, "comment_id": &id}),
            )?,
            Err(error) => {
                journal.append(
                    json!({"phase": "tracker_failed", "kind": update.kind, "error": scrub_error(&error)}),
                )?;
                return Ok(());
            }
        }
    }
    for transition in moves {
        let (subject, target) = (&transition.subject, transition.target.name());
        let record = match step(run_id, journal.entries(), &issue, &transition) {
            Step::Skip(reason) => json!({
                "phase": "tracker_status", "subject": subject, "target": target,
                "outcome": "skipped", "reason": reason,
            }),
            Step::Already(state) => json!({
                "phase": "tracker_status", "subject": subject, "target": target,
                "outcome": "applied", "state_id": &state.id, "updated": false,
            }),
            Step::Move(state) => {
                lease.check()?;
                if let Err(error) = update_issue(config, &issue.id, &state.id) {
                    journal.append(json!({
                        "phase": "tracker_failed", "step": "issue_update", "target": target,
                        "error": scrub_error(&error),
                    }))?;
                    return Ok(());
                }
                json!({
                    "phase": "tracker_status", "subject": subject, "target": target,
                    "outcome": "applied", "state_id": &state.id, "updated": true,
                })
            }
        };
        journal.append(record)?;
    }
    Ok(())
}

fn resolve_issue(config: &TrackerConfig) -> Result<Issue, String> {
    let document = graphql(
        config,
        "query($id: String!) { issue(id: $id) { id state { id name type } team { states { nodes { id name type } } } } }",
        &json!({"id": config.issue}),
    )?;
    let issue = &document["data"]["issue"];
    let Some(id) = issue["id"].as_str() else {
        return Err(first_error(&document).unwrap_or_else(|| "issue not found".to_owned()));
    };
    let Some(nodes) = issue["team"]["states"]["nodes"].as_array() else {
        return Err(first_error(&document)
            .unwrap_or_else(|| "the issue's team has no workflow states".to_owned()));
    };
    Ok(Issue {
        id: id.to_owned(),
        state: State::parse(&issue["state"]),
        states: nodes.iter().filter_map(State::parse).collect(),
    })
}

fn update_issue(config: &TrackerConfig, issue: &str, state: &str) -> Result<(), String> {
    let document = graphql(
        config,
        "mutation($id: String!, $stateId: String!) { issueUpdate(id: $id, input: { stateId: $stateId }) { success } }",
        &json!({"id": issue, "stateId": state}),
    )?;
    match first_error(&document) {
        Some(message) => Err(message),
        None if document["data"]["issueUpdate"]["success"] == true => Ok(()),
        None => Err("the tracker did not accept the status change".to_owned()),
    }
}

fn create_comment(config: &TrackerConfig, issue: &str, id: &str, body: &str) -> Result<(), String> {
    let document = graphql(
        config,
        "mutation($id: String!, $issueId: String!, $body: String!) { commentCreate(input: {id: $id, issueId: $issueId, body: $body}) { success } }",
        &json!({"id": id, "issueId": issue, "body": body}),
    )?;
    // The same id twice means an earlier attempt already landed.
    let accepted = match first_error(&document) {
        None => document["data"]["commentCreate"]["success"] == true,
        Some(message) => {
            let lower = message.to_ascii_lowercase();
            lower.contains("already exist") || lower.contains("duplicate")
        }
    };
    if accepted {
        Ok(())
    } else {
        Err("the tracker did not accept the comment".to_owned())
    }
}

#[cfg(test)]
mod tests;
