//! What a run does next, decided from its journal.
//!
//! [`next`] gets everything it rests on as an argument. It opens no file, reads no clock
//! and knows nothing about the lease, so a process that takes over a run decides exactly
//! what the process before it would have decided.

use crate::budget::{self, Budget, Fingerprint};
use crate::command::Command;
use crate::feedback;
use crate::plan::Plan;
use crate::prompt::{new_contents, no_code_block, prompt_with_evidence_and_steps};
use crate::reply::Reply;
use crate::view;
use crate::workflow::{Stage, Workflow};
use molly_verify::sha256_hex;
use serde_json::{Value, json};
use std::ops::ControlFlow;

/// The blocker of a run whose model answer was cut off at its token limit (`done_reason:
/// "length"`) after every retry with more room. The run ends `NOT_RUN`.
pub const OUTPUT_TRUNCATED: &str = "model_output_truncated";

/// The one thing to do now.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Load the model before the first request.
    Warm,
    /// Record that an earlier process sent this request and was killed before the reply.
    Settle { command: Command, lost_epoch: u64 },
    /// Send the prompt to the model.
    Ask { command: Command, prompt: String },
    /// Write the model's code and work out the diff.
    Apply { code: String },
    /// Have the diff verified.
    Verify { command: Command, diff: String },
    /// Review every authorized file at the base with Tarpit before the first attempt.
    Baseline { command: Command },
    /// Route the attempt: write `route-<attempt>.json` from the hand-off, the routing config,
    /// the baseline and the attempt history.
    Route { command: Command },
    /// Review the change of a candidate the verifier passed against the baseline. `code` is
    /// the code that was applied.
    Delta { command: Command, code: String },
    /// End the run.
    Conclude(Conclusion),
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Conclusion {
    pub verdict: Value,
    /// The diff that was verified last, empty when none was.
    pub diff: String,
}

/// What the attempts so far leave for the next one.
#[derive(Debug, Default)]
struct Past {
    /// What the next prompt says went wrong (`None` before the first attempt).
    feedback: Option<String>,
    /// The digest of the last prompt that was answered.
    prompt_sha256: Option<String>,
    /// The last verdict (`None` while no attempt held code).
    verdict: Option<Value>,
    /// The diff that this verdict is about.
    diff: String,
    /// The fingerprint of every verdict of this run that failed, oldest first.
    failures: Vec<Fingerprint>,
    /// The last failure was the Tarpit delta's, so the delta stage's `retry_to` decides.
    delta_failed: bool,
}

/// The next action of the run, with no budget beyond the workflow's own attempt limit.
/// `diff` is the diff of the code that was just applied, the one thing the journal does
/// not hold yet.
#[must_use]
pub fn next(plan: &Plan, entries: &[Value], diff: Option<&str>) -> Action {
    next_with(plan, entries, diff, &Budget::unbounded())
}

/// The next action of the run under a [`Budget`]. A request that the budget refuses is
/// never sent: the run concludes `NOT_RUN` with a [`budget::Stop`] (exit code 5), and a
/// model that was not asked is not warmed up either.
#[must_use]
pub fn next_with(plan: &Plan, entries: &[Value], diff: Option<&str>, budget: &Budget) -> Action {
    // A warm-up belongs to a process, so what an earlier one recorded decides nothing.
    let warmup = view::warmup(entries, plan.epoch);
    if warmup.is_none() && warms_up(plan, entries) && budget.refuse(0, &[]).is_none() {
        return Action::Warm;
    }
    // A lost request counts whatever the run does next, so this comes before every end of it.
    if let Some((command, lost_epoch)) = view::unanswered(entries, plan.epoch) {
        return Action::Settle {
            command,
            lost_epoch,
        };
    }
    let reasons = hopeless(plan);
    if !reasons.is_empty() {
        let blockers: Vec<&str> = reasons.iter().map(String::as_str).collect();
        let mut action = not_run(&blockers, String::new());
        if let Action::Conclude(conclusion) = &mut action {
            if plan.preflight.failed() {
                conclusion.verdict["preflight"] = plan.preflight.to_json();
            }
        }
        return action;
    }
    if let Some(warmup) = &warmup {
        if warmup.get("error").and_then(Value::as_str).is_some() {
            return not_run(&["local_model_unavailable", "warmup_failed"], String::new());
        }
    }
    if let Some(action) = baseline_gate(plan, entries, budget.refuse(0, &[]).is_some()) {
        return action;
    }
    let limit = plan.inputs.workflow.max_attempts();
    let mut past = Past::default();
    for attempt in 1..=limit {
        match after(plan, entries, diff, attempt, past, budget) {
            ControlFlow::Break(action) => return action,
            ControlFlow::Continue(updated) => past = updated,
        }
    }
    past.conclude()
}

/// One attempt is replayed; the first gap in the journal is the answer.
fn after(
    plan: &Plan,
    entries: &[Value],
    diff: Option<&str>,
    attempt: usize,
    past: Past,
    budget: &Budget,
) -> ControlFlow<Action, Past> {
    let workflow = &plan.inputs.workflow;
    let stage = stage_of(workflow, attempt);
    // A stage that waits for a failed verification does not run before there is one.
    if !stage.is_none_or(|stage| runs(stage, &past)) {
        return ControlFlow::Break(past.conclude());
    }
    let target = retry_target(workflow, stage, &past);
    let retry = retry_of(target);
    // The attempt is routed again when the stage that failed, the stage that runs it or the
    // Tarpit delta that refused it names the `route.select` stage in `retry_to`.
    let failed_stage = attempt
        .checked_sub(1)
        .filter(|before| *before > 0)
        .and_then(|before| stage_of(workflow, before));
    let reroute = target == Some("route.select")
        || own_target(workflow, stage) == Some("route.select")
        || own_target(workflow, failed_stage) == Some("route.select");
    let tier = match routed(plan, entries, attempt, reroute) {
        Routing::Off => None,
        Routing::Tier(tier) => Some(tier),
        Routing::Needed(command) => {
            // A spent budget stops the run before it is routed: the route would only refuse.
            if let Some(stop) = budget.refuse(attempt - 1, &past.failures) {
                return ControlFlow::Break(past.stopped(&stop));
            }
            return ControlFlow::Break(Action::Route { command });
        }
        Routing::Stop(stop) => return ControlFlow::Break(past.stopped(&stop)),
    };
    let (command, prompt) = request(plan, attempt, past.feedback.as_deref(), retry, tier);
    let prompt_sha256 = sha256_hex(prompt.as_bytes());
    if feedback::no_progress(past.prompt_sha256.as_deref(), &prompt_sha256) {
        return ControlFlow::Break(past.no_progress());
    }
    let Some(receipt) = view::reply(entries, &command) else {
        if let Some(stop) = budget.refuse(attempt - 1, &past.failures) {
            return ControlFlow::Break(past.stopped(&stop));
        }
        return ControlFlow::Break(Action::Ask { command, prompt });
    };
    let past = Past {
        prompt_sha256: Some(prompt_sha256),
        ..past
    };
    // The provider refused the request before sending it: a named stop, never a model failure.
    if let Some(stop) = provider_stop(&receipt) {
        return ControlFlow::Break(past.stopped(&stop));
    }
    // The answer was cut off at its token limit and nothing was left to raise: its text is in
    // the journal and is not read as code, whatever it holds.
    if receipt["output_truncated"] == true {
        return ControlFlow::Break(not_run(&[OUTPUT_TRUNCATED], past.diff));
    }
    // A verdict counts for the code and the base that it is about.
    let reply = if plan.inputs.task.bounded_edit.pinned().is_some() && !receipt["error"].is_string()
    {
        match crate::bounded_edit::expand(
            &plan.inputs.task,
            &plan.pack,
            receipt["response"].as_str().unwrap_or_default(),
        ) {
            Ok(code) => Reply::Code(code),
            Err(reason) => {
                return ControlFlow::Continue(Past {
                    feedback: Some(format!(
                        "Bounded edit refused: {reason}. Return one JSON edit against the pinned excerpt."
                    )),
                    delta_failed: false,
                    ..past
                });
            }
        }
    } else {
        Reply::of(&receipt)
    };
    match reply {
        Reply::Unavailable => ControlFlow::Break(not_run(&["local_model_unavailable"], past.diff)),
        Reply::NoCode => ControlFlow::Continue(Past {
            feedback: Some(no_code_block(&plan.inputs.task)),
            delta_failed: false,
            ..past
        }),
        Reply::Code(code) => {
            let code = if plan.inputs.task.bounded_edit.pinned().is_some() {
                code
            } else {
                new_contents(&plan.inputs.task, &plan.pack, code)
            };
            let since_base = view::since_base(entries);
            match view::judged(since_base, attempt) {
                Some(verified) => past.judged(plan, since_base, attempt, &code, &verified),
                None => ControlFlow::Break(past.unverified(attempt, code, diff)),
            }
        }
    }
}

/// Where control goes after a failure, from the `retry_to` of the stage of the attempt.
/// [`hopeless`] has refused a `retry_to` to any other kind of stage before a request.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Retry {
    /// Back to verification: the new code is applied and verified. This is also what no
    /// `retry_to` means.
    Verify,
    /// Back to the patch stage: the attempt is a fresh `implement` request that carries
    /// the feedback.
    Patch,
}

/// The route of an attempt.
enum Routing {
    /// The workflow has no `route.select` stage: the stage model answers.
    Off,
    /// The route chose this tier.
    Tier(String),
    /// The attempt has to be routed first.
    Needed(Command),
    /// The route refused, or could not be made: the run stops (exit 5).
    Stop(budget::Stop),
}

/// The route an attempt is asked under. The first attempt is routed, and so is every attempt
/// whose `retry_to` names the `route.select` stage (escalation); any other attempt keeps the
/// route of the attempt before it.
fn routed(plan: &Plan, entries: &[Value], attempt: usize, reroute: bool) -> Routing {
    if plan.inputs.workflow.stage("route.select").is_none() {
        return Routing::Off;
    }
    let fresh = attempt == 1 || reroute;
    let receipt = if fresh {
        view::receipt(entries, &Command::Route { attempt })
    } else {
        entries
            .iter()
            .rev()
            .find(|entry| {
                entry["phase"].as_str() == Some("result")
                    && matches!(
                        Command::parse(entry),
                        Some(Command::Route { attempt: routed }) if routed <= attempt
                    )
            })
            .map(|entry| entry["result"].clone())
    };
    match receipt {
        None => Routing::Needed(Command::Route { attempt }),
        Some(receipt) => route_outcome(&receipt),
    }
}

/// What a route receipt means for the attempt: its tier, or the stop of a refusal.
fn route_outcome(receipt: &Value) -> Routing {
    let stop = |reason: budget::Reason, detail: String| {
        Routing::Stop(budget::Stop {
            reason,
            detail,
            fingerprint: None,
        })
    };
    if let Some(error) = receipt["error"].as_str() {
        return stop(budget::Reason::RouteRefused, error.to_owned());
    }
    let decision = &receipt["decision"];
    match (decision["status"].as_str(), decision["tier"].as_str()) {
        (Some("routed"), Some(tier)) => Routing::Tier(tier.to_owned()),
        _ => {
            let code = decision["code"].as_str().unwrap_or("route_refused");
            let reason = match code {
                "escalation_exhausted" => budget::Reason::EscalationExhausted,
                "budget_exhausted" => budget::Reason::TaskAttemptsExhausted,
                _ => budget::Reason::RouteRefused,
            };
            let missing = decision["missing"]
                .as_array()
                .map(|missing| {
                    let paths: Vec<&str> = missing.iter().filter_map(Value::as_str).collect();
                    format!(" Missing: {}.", paths.join(", "))
                })
                .unwrap_or_default();
            stop(
                reason,
                format!(
                    "route.json refused ({code}, rule {}): {}{missing} No request was sent.",
                    decision["rule"].as_str().unwrap_or("?"),
                    decision["reason"].as_str().unwrap_or_default()
                ),
            )
        }
    }
}

/// The stop a request's receipt names when the provider layer refused it before sending:
/// a prompt over the token cap, a spent usage window, a metered provider the settings do not
/// allow, or a provider the workflow does not allow.
fn provider_stop(receipt: &Value) -> Option<budget::Stop> {
    let reason = match receipt["error_kind"].as_str()? {
        "token_cap" => budget::Reason::TokenCapReached,
        "rate_limited" => budget::Reason::UsageWindowExhausted,
        "metered_not_allowed" => budget::Reason::MeteredNotAllowed,
        "provider_refused" => budget::Reason::RouteRefused,
        _ => return None,
    };
    Some(budget::Stop {
        reason,
        detail: format!(
            "{} No request was sent.",
            receipt["error"].as_str().unwrap_or_default()
        ),
        fingerprint: None,
    })
}

/// Before the first attempt of a workflow with a `tarpit.baseline` stage: review the base, or
/// stop when the review did not complete. With a `route.select` stage the router refuses a
/// missing baseline itself and says why in `route.json`. Nothing is reviewed once the budget
/// is spent (`spent`): the attempt that follows stops anyway.
fn baseline_gate(plan: &Plan, entries: &[Value], spent: bool) -> Option<Action> {
    plan.inputs.workflow.stage("tarpit.baseline")?;
    if spent {
        return None;
    }
    let Some(receipt) = view::receipt(entries, &Command::TarpitBaseline) else {
        return Some(Action::Baseline {
            command: Command::TarpitBaseline,
        });
    };
    // A reviewer the settings or the workflow do not allow is a named stop, not a missing
    // baseline.
    if let Some(stop) = provider_stop(&receipt) {
        return Some(Action::Conclude(Conclusion {
            verdict: stop.to_verdict(),
            diff: String::new(),
        }));
    }
    let status = receipt["status"].as_str().unwrap_or("missing");
    if matches!(status, "clean" | "accidental_found")
        || plan.inputs.workflow.stage("route.select").is_some()
    {
        return None;
    }
    let blocker = format!("tarpit_baseline:{status}");
    Some(not_run(&[blocker.as_str()], String::new()))
}

/// The type of the stage that `retry_to` names for the next attempt: the delta stage's after a
/// Tarpit failure, else the attempt's own stage's.
fn retry_target<'a>(workflow: &'a Workflow, stage: Option<&Stage>, past: &Past) -> Option<&'a str> {
    let id = if past.delta_failed {
        workflow
            .stage("tarpit.delta")
            .and_then(|stage| stage.retry_to.clone())
    } else {
        stage.and_then(|stage| stage.retry_to.clone())
    };
    id.and_then(|id| workflow.stage_by_id(&id))
        .map(|target| target.uses.as_str())
}

/// The type of the stage that `stage`'s own `retry_to` names.
fn own_target<'a>(workflow: &'a Workflow, stage: Option<&Stage>) -> Option<&'a str> {
    stage
        .and_then(|stage| stage.retry_to.as_deref())
        .and_then(|id| workflow.stage_by_id(id))
        .map(|target| target.uses.as_str())
}

/// The stage that an attempt belongs to: the patch attempts come first, then the repairs.
fn stage_of(workflow: &Workflow, attempt: usize) -> Option<&Stage> {
    let patches = workflow
        .stage("agent.patch")
        .and_then(|stage| stage.max_attempts)
        .unwrap_or(1);
    if attempt <= patches {
        workflow.stage("agent.patch")
    } else {
        workflow.stage("agent.repair")
    }
}

/// Does the `when` of the stage hold? No `when` always holds. `verification.failed` holds
/// once an attempt of this run did not end in a pass: its verification failed, or its reply
/// had no code to verify. `verification.passed` never holds here, because a pass ends the
/// run. `none` never holds, and a condition that is not known does not hold. The values are
/// `workflow::WHEN_VALUES`, the one list the loader and this loop share.
fn runs(stage: &Stage, past: &Past) -> bool {
    match stage.when.as_deref().map(str::trim) {
        None | Some("always") => true,
        Some("verification.failed") => past.feedback.is_some(),
        Some(_) => false,
    }
}

fn retry_of(target: Option<&str>) -> Retry {
    match target {
        Some("agent.patch") => Retry::Patch,
        _ => Retry::Verify,
    }
}

/// The request of an attempt, and the prompt that it sends.
fn request(
    plan: &Plan,
    attempt: usize,
    feedback: Option<&str>,
    retry: Retry,
    tier: Option<String>,
) -> (Command, String) {
    let is_repair = feedback.is_some();
    let matched_steps = crate::custom_steps::resolve_steps(
        &plan.custom_steps,
        &plan.inputs.task.repo,
        &plan.inputs.task.id,
        &plan.inputs.task.authorized_files,
        Some(is_repair),
    );
    // Verification logs can quote source beyond the pinned excerpt. Keep that text local.
    let prompt_feedback = if plan.inputs.task.bounded_edit.pinned().is_some() {
        feedback.map(|_| "The previous attempt did not pass. Recheck the task and exact bounded edit format.")
    } else {
        feedback
    };
    let prompt = prompt_with_evidence_and_steps(
        &plan.inputs.task,
        &plan.pack,
        &plan.dropped,
        plan.evidence_pack.as_ref().map(|frozen| &frozen.pack),
        prompt_feedback,
        &matched_steps,
    );
    let stage = if feedback.is_none() || retry == Retry::Patch {
        "implement"
    } else {
        "repair"
    };
    let command = Command::ModelRequest {
        attempt,
        stage: stage.to_string(),
        prompt_sha256: sha256_hex(prompt.as_bytes()),
        tier,
    };
    (command, prompt)
}

/// A process loads the model before it sends the first request of the run, and not for
/// anything else.
fn warms_up(plan: &Plan, entries: &[Value]) -> bool {
    // A routed patch stage does not know its model before the route: nothing to warm up.
    if !plan.inputs.workflow.warms_up()
        || plan.inputs.workflow.patch_model_from_route()
        || !hopeless(plan).is_empty()
    {
        return false;
    }
    let (command, _) = request(plan, 1, None, Retry::Verify, None);
    view::reply(entries, &command).is_none()
}

/// The blockers of a workflow whose `when` or `retry_to` this loop cannot follow. They are
/// found before any request, so a run never spends one to find out.
fn unfollowable(workflow: &Workflow) -> Vec<String> {
    let mut blockers = Vec::new();
    for stage in &workflow.stages {
        if let Some(when) = stage.when.as_deref() {
            if !crate::workflow::WHEN_VALUES.contains(&when.trim()) {
                blockers.push(format!("when_unknown: {when}"));
            }
        }
        let target = stage
            .retry_to
            .as_deref()
            .and_then(|id| workflow.stage_by_id(id));
        if let Some(target) = target {
            if !matches!(
                target.uses.as_str(),
                "verification.independent" | "agent.patch" | "route.select"
            ) {
                blockers.push(format!("retry_to_unsupported: {}", target.uses));
            }
        }
    }
    blockers
}

/// Why no patch can pass, whatever the model writes. Empty when the model can be asked. A check
/// of the preflight that failed comes first: the machine cannot run the commands of the task.
pub(crate) fn hopeless(plan: &Plan) -> Vec<String> {
    let mut blockers = plan.preflight.blockers();
    blockers.extend(plan.missing_tests.iter().cloned());
    blockers.extend(unfollowable(&plan.inputs.workflow));
    if let Some(frozen) = &plan.evidence_pack {
        for blocker in &frozen.pack.blockers {
            let referent = blocker
                .referent
                .as_deref()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default();
            blockers.push(format!(
                "evidence_blocker:{}:{}{referent}: {}",
                blocker.namespace.as_str(),
                blocker.code,
                blocker.message
            ));
        }
    }
    blockers.extend(not_shown(plan));
    blockers.extend(references_not_shown(plan));
    blockers
}

/// The blockers of a run whose model does not see a file that it may rewrite: one for
/// every authorized file that was left out. With one file the blocker is what it always was.
fn not_shown(plan: &Plan) -> Vec<String> {
    plan.inputs
        .task
        .authorized_files
        .iter()
        .filter_map(|file| {
            let entry = plan
                .dropped
                .iter()
                .find(|entry| entry["path"].as_str() == Some(file.as_str()))?;
            let reason = why(plan, entry);
            Some(format!("authorized_file_not_shown: {file} ({reason})"))
        })
        .collect()
}

/// Why the model does not get a file. With a size, the number is what the budget has to be so that
/// the model gets it.
fn why(plan: &Plan, entry: &Value) -> String {
    let reason = entry["reason"].as_str().unwrap_or_default();
    let mut size = String::new();
    if let Some(tokens) = entry["tokens"].as_u64() {
        let used = entry["used"].as_u64().unwrap_or_default();
        let budget = plan.inputs.workflow.retrieval.max_context_tokens;
        let total = used.saturating_add(tokens);
        size = format!(": {total} of {budget} tokens");
    }
    format!("{reason}{size}")
}

/// The blockers for the references of the task that the model does not see: the base cannot give
/// the text, or the text does not fit.
fn references_not_shown(plan: &Plan) -> Vec<String> {
    let mut blockers = Vec::new();
    for reference in &plan.inputs.task.references {
        let lines = reference.lines.map(|lines| lines.to_string());
        let entry = plan.dropped.iter().find(|entry| {
            entry["path"].as_str() == Some(reference.path.as_str())
                && entry["lines"].as_str() == lines.as_deref()
        });
        let Some(entry) = entry else { continue };
        let reason = why(plan, entry);
        let blocker = if entry["tokens"].as_u64().is_some() {
            format!("reference_not_shown: {reference} ({reason})")
        } else {
            format!("reference_missing: {reference} ({reason})")
        };
        blockers.push(blocker);
    }
    blockers
}

fn not_run(blockers: &[&str], diff: String) -> Action {
    Action::Conclude(Conclusion {
        verdict: json!({"outcome": "NOT_RUN", "blockers": blockers}),
        diff,
    })
}

impl Past {
    /// A diff that matches the last failed patch is not verified twice.
    fn unverified(self, attempt: usize, code: String, diff: Option<&str>) -> Action {
        match diff {
            None => Action::Apply { code },
            Some(diff) if !diff.is_empty() && diff == self.diff => self.no_progress(),
            Some(diff) => Action::Verify {
                command: Command::Verify {
                    attempt,
                    diff_sha256: sha256_hex(diff.as_bytes()),
                },
                diff: diff.to_string(),
            },
        }
    }

    /// Only a failure is worth a repair; anything else ends the run. A candidate the verifier
    /// passed is reviewed by the Tarpit delta first when the workflow has that stage.
    fn judged(
        self,
        plan: &Plan,
        entries: &[Value],
        attempt: usize,
        code: &str,
        verified: &Value,
    ) -> ControlFlow<Action, Self> {
        let verdict = verified["verdict"].clone();
        let diff = match &verified["diff"] {
            Value::String(diff) => diff.clone(),
            _ => String::new(),
        };
        if verdict["outcome"] == "PASS" && plan.inputs.workflow.stage("tarpit.delta").is_some() {
            let command = Command::TarpitDelta {
                attempt,
                diff_sha256: sha256_hex(diff.as_bytes()),
            };
            match view::receipt(entries, &command) {
                None => {
                    return ControlFlow::Break(Action::Delta {
                        command,
                        code: code.to_owned(),
                    });
                }
                Some(receipt) => {
                    if let Some(stop) = provider_stop(&receipt) {
                        return ControlFlow::Break(self.stopped(&stop));
                    }
                }
            }
        }
        if verdict["outcome"] != "FAIL" {
            return ControlFlow::Break(Action::Conclude(Conclusion { verdict, diff }));
        }
        let mut failures = self.failures;
        failures.extend(budget::of_verdict(&verdict));
        let delta_failed = verdict["refused_by"] == "tarpit";
        ControlFlow::Continue(Past {
            delta_failed,
            feedback: Some(feedback::repair_feedback(&verdict, &diff)),
            verdict: Some(verdict),
            diff,
            failures,
            ..self
        })
    }

    /// The budget refused the next request, so the run ends without sending it.
    fn stopped(self, stop: &budget::Stop) -> Action {
        Action::Conclude(Conclusion {
            verdict: stop.to_verdict(),
            diff: self.diff,
        })
    }

    /// A limit with no verdict means no valid patch was ever produced.
    fn conclude(self) -> Action {
        match self.verdict {
            Some(verdict) => Action::Conclude(Conclusion {
                verdict,
                diff: self.diff,
            }),
            None => not_run(&["no_valid_patch"], self.diff),
        }
    }

    /// A repair that repeats itself cannot succeed, so the last verdict stands.
    fn no_progress(mut self) -> Action {
        if let Some(verdict) = &mut self.verdict {
            if let Some(Value::Array(blockers)) = verdict.get_mut("blockers") {
                blockers.push(json!("repair_no_progress"));
            } else if verdict.is_object() {
                verdict["blockers"] = json!(["repair_no_progress"]);
            }
        }
        self.conclude()
    }
}
