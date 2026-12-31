//! The steps of a run from a hand-off that the original loop did not have: the Tarpit baseline
//! (lifecycle stage 8), the route (stage 9), a request to the provider the route chose
//! (stage 10) and the Tarpit delta (stage 12). Each gives the journal result of its command;
//! `next` decides from those results what comes after.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use molly_provider::{
    AttemptUsage, Availability, Provider, ProviderError, ProviderKind, Request, Tier,
};
use molly_redaction::Redactor;
use molly_tarpit::{BaselineReceipt, DirCache, Framing, Reviewer};
use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::budget::Budget;
use crate::command::Command;
use crate::model::DEFAULT_REQUEST_TIMEOUT_S;
use crate::plan::Plan;
use crate::wiring::{Wiring, allowed};
use crate::workflow::{ModelSource, Stage, Workflow};
use crate::{RunError, Task, io};

/// The largest reply a routed request asks for when the stage profile sets no cap.
pub const DEFAULT_MAX_OUTPUT_TOKENS: u32 = 16_384;

/// The hand-off and routing config of a run, as frozen in its run folder.
#[derive(Debug, Clone)]
pub struct RouteInputs {
    pub handoff: Vec<u8>,
    pub routing: Vec<u8>,
    /// The repository the run changes, for the pin check (`resolve_pin` refuses a gate folder
    /// inside it).
    pub repo: PathBuf,
}

impl RouteInputs {
    #[must_use]
    pub fn handoff_sha256(&self) -> String {
        sha256_hex(&self.handoff)
    }

    fn handoff_value(&self) -> Value {
        serde_json::from_slice(&self.handoff).unwrap_or(Value::Null)
    }
}

/// Where a step of a run reads and writes: the plan, the wiring, the frozen hand-off and
/// routing config, the run folder, the frozen base, the state root and what masks its secrets.
pub struct Step<'a> {
    pub plan: &'a Plan,
    pub wiring: &'a Wiring<'a>,
    pub route: Option<&'a RouteInputs>,
    pub run_dir: &'a Path,
    pub trusted: &'a Path,
    pub state_root: &'a Path,
    pub redactor: &'a Redactor,
}

/// Each authorized file at the base, with its bytes; a file the base does not have is empty.
pub(crate) fn base_files(plan: &Plan, trusted: &Path) -> Vec<(String, Vec<u8>)> {
    plan.inputs
        .task
        .authorized_files
        .iter()
        .map(|path| {
            let bytes = std::fs::read(trusted.join(path)).unwrap_or_default();
            (path.clone(), bytes)
        })
        .collect()
}

/// The `{path, sha256}` of each authorized file at the base, in task order.
fn file_hashes(files: &[(String, Vec<u8>)]) -> Value {
    Value::Array(
        files
            .iter()
            .map(|(path, bytes)| json!({"path": path, "sha256": sha256_hex(bytes)}))
            .collect(),
    )
}

/// The provider, tier and model a Tarpit stage reviews with. A Tarpit stage takes its model
/// from the stage (`profile.model_source: stage`, which setup requires). Under a workflow that
/// may build Ollama the review is local; otherwise it goes to the routing config's Claude
/// transport, at the tier whose model the stage names.
fn reviewer_parts(
    workflow: &Workflow,
    stage: &Stage,
    routing: Option<&[u8]>,
) -> Result<(ProviderKind, Tier, String), String> {
    let model = stage
        .model
        .clone()
        .filter(|model| !model.is_empty())
        .ok_or_else(|| format!("stage {} names no model", stage.id))?;
    if workflow.uses_ollama() {
        return Ok((ProviderKind::Ollama, Tier::Local, model));
    }
    let config: Value = routing
        .and_then(|bytes| serde_json::from_slice(bytes).ok())
        .ok_or_else(|| {
            format!(
                "stage {} reviews with a Claude model, and no routing config says its tier",
                stage.id
            )
        })?;
    let tier = ["haiku", "sonnet", "opus"]
        .into_iter()
        .find(|tier| config["models"][*tier].as_str() == Some(model.as_str()))
        .and_then(Tier::parse)
        .ok_or_else(|| {
            format!(
                "stage {}: model {model} is not a tier model of the routing config",
                stage.id
            )
        })?;
    let transport = config["transport"]["claude"]
        .as_str()
        .and_then(ProviderKind::parse)
        .unwrap_or(ProviderKind::ClaudeCode);
    Ok((transport, tier, model))
}

/// A Tarpit reviewer's settings for `stage`: the cap and timeout of its profile.
fn caps(stage: &Stage) -> (u32, Option<u32>, Duration) {
    let profile = stage.effective_profile();
    let output = profile
        .token_cap
        .map_or(DEFAULT_MAX_OUTPUT_TOKENS, |cap| cap.completion_tokens);
    let prompt = profile.token_cap.map(|cap| cap.prompt_tokens);
    let timeout = Duration::from_secs(stage.request_timeout_s.unwrap_or(DEFAULT_REQUEST_TIMEOUT_S));
    (output, prompt, timeout)
}

/// Everything a Tarpit review of one stage needs, or why it cannot be made.
struct Review {
    provider: Arc<dyn Provider>,
    tier: Tier,
    model: String,
    output: u32,
    prompt: Option<u32>,
    timeout: Duration,
}

/// Why a Tarpit review cannot be made: the message, and the `error_kind` of a provider
/// refusal (`metered_not_allowed`, `provider_refused`) that `next` turns into a named stop.
type Unmade = (String, Option<&'static str>);

fn review_for(
    plan: &Plan,
    wiring: &Wiring<'_>,
    uses: &str,
    routing: Option<&[u8]>,
) -> Result<Review, Unmade> {
    let workflow = &plan.inputs.workflow;
    let stage = workflow
        .stage(uses)
        .ok_or_else(|| (format!("the workflow has no {uses} stage"), None))?;
    let (kind, tier, model) =
        reviewer_parts(workflow, stage, routing).map_err(|error| (error, None))?;
    let refusal =
        |refused: crate::wiring::Refused| (refused.detail().to_owned(), Some(refused.kind()));
    allowed(workflow, kind, &wiring.allow_list, wiring.allow_metered).map_err(refusal)?;
    let provider = wiring.providers.get(workflow, kind).map_err(refusal)?;
    let (output, prompt, timeout) = caps(stage);
    Ok(Review {
        provider,
        tier,
        model,
        output,
        prompt,
        timeout,
    })
}

/// The cache of Tarpit reviews: under Molly's state root, which agents do not write, never in
/// a workspace (R4 decision 9).
fn cache(state_root: &Path) -> DirCache {
    DirCache::new(state_root.join(".tarpit-cache"))
}

fn baseline_receipt(
    review: &Review,
    cache: &DirCache,
    files: &[(String, Vec<u8>)],
) -> BaselineReceipt {
    let reviewer = Reviewer {
        provider: review.provider.as_ref(),
        tier: review.tier,
        model: review.model.clone(),
        framing: Framing::Chat,
        max_output_tokens: review.output,
        max_prompt_tokens: review.prompt,
        timeout: review.timeout,
        cache,
    };
    molly_tarpit::baseline(&reviewer, files)
}

/// Stage 8: review every authorized file at the base, one request per file, and write the
/// receipt `tarpit-baseline.json` in the run folder. The result quotes the receipt's SHA-256,
/// and its `route_input` is `route.json`'s `inputs.tarpit_baseline`: `missing` with no receipt
/// when any file was not reviewed, so the router refuses.
pub fn baseline(step: &Step<'_>) -> Value {
    let Step {
        plan,
        wiring,
        route,
        run_dir,
        trusted,
        state_root,
        ..
    } = *step;
    let routing = route.map(|inputs| inputs.routing.as_slice());
    let review = match review_for(plan, wiring, "tarpit.baseline", routing) {
        Ok(review) => review,
        Err((error, kind)) => {
            return json!({"status": "missing", "error": error, "error_kind": kind});
        }
    };
    let files = base_files(plan, trusted);
    let receipt = baseline_receipt(&review, &cache(state_root), &files);
    let file = "tarpit-baseline.json";
    let mut input = match receipt.write_route_input(&run_dir.join(file)) {
        Ok(input) => input,
        Err(error) => {
            return json!({"status": "missing", "error": format!("write {file}: {error}")});
        }
    };
    if let Some(route) = route {
        input["handoff_sha256"] = json!(route.handoff_sha256());
    }
    input["files"] = file_hashes(&files);
    json!({
        "status": input["status"],
        "receipt_sha256": input["receipt_sha256"],
        "file": file,
        "route_input": input,
    })
}

/// Stage 9: route attempt `attempt`. Reads the frozen hand-off and routing config, the
/// baseline result in the journal, and every earlier attempt of the task (R6's ledger), and
/// writes `route-<attempt>.json` in the run folder. A pinned tier is a person's decision only
/// when the decisions log holds it (`resolve_pin`); otherwise the route is not made.
pub fn route(step: &Step<'_>, budget: &Budget, entries: &[Value], attempt: usize) -> Value {
    let Step {
        plan,
        wiring,
        run_dir,
        trusted,
        ..
    } = *step;
    let Some(route) = step.route else {
        return json!({"error": "route_inputs_missing: no hand-off or routing config"});
    };
    let handoff = route.handoff_value();
    if !handoff["pinned_tier"].is_null() {
        if let Err(error) =
            (wiring.resolve_pin)(&handoff["pinned_tier"], &route.repo, &plan.inputs.task.id)
        {
            return json!({"error": format!("pin_unresolved: {error}")});
        }
    }
    let baseline = crate::view::receipt(entries, &Command::TarpitBaseline)
        .map(|receipt| receipt["route_input"].clone())
        .and_then(|input| serde_json::from_value::<molly_route::Baseline>(input).ok())
        .unwrap_or_else(molly_route::Baseline::missing);
    let files = base_files(plan, trusted);
    let document = match made_route(plan, route, &files, baseline, budget, entries) {
        Ok(document) => document,
        Err(error) => return json!({"error": error}),
    };
    let file = format!("route-{attempt}.json");
    let mut bytes = serde_json::to_vec_pretty(&document).unwrap_or_default();
    bytes.push(b'\n');
    if let Err(error) = std::fs::write(run_dir.join(&file), &bytes) {
        return json!({"error": format!("write {file}: {error}")});
    }
    json!({
        "file": file,
        "route_sha256": sha256_hex(&bytes),
        "decision": document["decision"],
    })
}

/// The route receipt an attempt is asked under: the last one of an attempt up to it.
#[must_use]
pub fn route_of(entries: &[Value], attempt: usize) -> Option<Value> {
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
}

/// Stage 10 for a routed attempt: ask the provider the route chose, with the model it chose.
/// A provider the workflow does not allow, a metered one the settings do not allow, a spent
/// usage window and a prompt over the cap are refused before anything is sent, with an
/// `error_kind` that `next` turns into a named stop. The result records `attempt_usage`, so
/// the attempt.v1 record names the real provider and tier.
pub fn ask(
    plan: &Plan,
    wiring: &Wiring<'_>,
    entries: &[Value],
    command: &Command,
    prompt: &str,
) -> Result<Value, RunError> {
    let Command::ModelRequest { attempt, stage, .. } = command else {
        return Err(RunError::Io(
            "a routed ask needs a model request".to_owned(),
        ));
    };
    let workflow = &plan.inputs.workflow;
    let refused =
        |kind: &str, error: String| json!({"error": error, "error_kind": kind, "request_ms": 0});
    let Some(route) = route_of(entries, *attempt) else {
        return Ok(refused(
            "provider_refused",
            "no route for this attempt".to_owned(),
        ));
    };
    let decision = &route["decision"];
    if is_tier_zero(decision) {
        return Ok(refused(
            "provider_refused",
            "tier_zero_not_wired: the route chose tier zero, a deterministic step this loop does not run".to_owned(),
        ));
    }
    let (Some(tier), Some(kind), Some(model)) = (
        decision["tier"].as_str().and_then(Tier::parse),
        decision["provider"].as_str().and_then(ProviderKind::parse),
        decision["model"].as_str(),
    ) else {
        return Ok(refused(
            "provider_refused",
            "route.json names no tier, provider or model".to_owned(),
        ));
    };
    let route_sha256 = route["route_sha256"].as_str().map(str::to_owned);
    if let Err(refusal) = allowed(workflow, kind, &wiring.allow_list, wiring.allow_metered) {
        return Ok(refused(refusal.kind(), refusal.detail().to_owned()));
    }
    let provider = match wiring.providers.get(workflow, kind) {
        Ok(provider) => provider,
        Err(refusal) => return Ok(refused(refusal.kind(), refusal.detail().to_owned())),
    };
    match provider.availability(model) {
        Availability::Ready => {}
        Availability::WindowExhausted { .. } => {
            return Ok(refused(
                "rate_limited",
                format!("the usage window of {} is spent", kind.as_str()),
            ));
        }
        Availability::MeteredNotAllowed => {
            return Ok(refused(
                "metered_not_allowed",
                "molly-settings usage.allow_metered is not true".to_owned(),
            ));
        }
        Availability::Unavailable { reason } => {
            return Ok(
                json!({"error": format!("provider unavailable: {reason}"), "request_ms": 0}),
            );
        }
    }
    let profile = if stage == "repair" {
        workflow.repair_profile()
    } else {
        workflow.patch_profile()
    };
    let patch = workflow.stage("agent.patch");
    let request = Request {
        tier,
        model: model.to_owned(),
        system: None,
        prompt: prompt.to_owned(),
        prompt_sha256: sha256_hex(prompt.as_bytes()),
        max_output_tokens: profile
            .token_cap
            .map_or(DEFAULT_MAX_OUTPUT_TOKENS, |cap| cap.completion_tokens),
        max_prompt_tokens: profile.token_cap.map(|cap| cap.prompt_tokens),
        timeout: Duration::from_secs(workflow.request_timeout_s()),
        tools: Vec::new(),
        keep_alive: patch.and_then(|stage| stage.keep_alive),
    };
    let number = u32::try_from(*attempt).unwrap_or(u32::MAX);
    Ok(match provider.ask(&request) {
        Ok(reply) => {
            let usage = AttemptUsage::answered(number, tier, kind, &reply, route_sha256);
            let mut journaled = json!({
                "response": reply.text,
                "prompt_tokens": reply.usage.input_tokens,
                "completion_tokens": reply.usage.output_tokens,
                "total_duration_ns": reply.total_duration_ns,
                "request_ms": reply.request_ms,
                "attempt_usage": usage.to_journal_json(),
            });
            // The provider stopped at the output limit of the stage. The journal says so. A
            // routed request is not sent again with more room: that limit is the workflow's.
            if reply.truncated {
                journaled["done_reason"] = json!("length");
            }
            journaled
        }
        Err(error) => {
            let usage = AttemptUsage::unanswered(number, tier, kind, model, route_sha256);
            failed_request(&error, &usage)
        }
    })
}

/// What the journal records of a request without a reply. An interrupted one says so, because the
/// provider may have worked on it: it counts as an attempt, and one that never reached a model or
/// ran out of time does not (R6 decision 21).
fn failed_request(error: &ProviderError, usage: &AttemptUsage) -> Value {
    let text = error.to_string();
    let named = |kind: &str| json!({"error": text, "error_kind": kind, "request_ms": 0});
    match error {
        ProviderError::TokenCap { .. } => named("token_cap"),
        ProviderError::RateLimited { .. } => named("rate_limited"),
        ProviderError::Interrupted => named(crate::budget::INTERRUPTED),
        // Something came back that is not a reply: an invalid output, never a pass.
        ProviderError::Invalid { .. } => json!({
            "response": "",
            "invalid": text,
            "request_ms": 0,
            "attempt_usage": usage.to_journal_json(),
        }),
        // As `accounting::provider_error_outcome`: a request the provider does not do is
        // an unavailable model, not a bad reply.
        ProviderError::Unavailable { .. }
        | ProviderError::Unsupported { .. }
        | ProviderError::Timeout { .. } => json!({"error": text, "request_ms": 0}),
    }
}

/// The task text the Tarpit delta reviews the change against.
fn delta_task(task: &Task, redactor: &Redactor) -> String {
    let text = format!("{}\n\n{}", task.title, task.description);
    String::from_utf8_lossy(&redactor.text(text.as_bytes())).into_owned()
}

/// Stage 12: review the candidate a verifier passed against the baseline. `code` is the code
/// that was applied; every authorized file the reply leaves out is at the base (R3 decision 7).
/// The baseline is made again from the review cache, and refused when it no longer says what
/// the journal recorded. The result lists new accidental findings by path, check code, line,
/// classification and severity only: their prose is a model's text and never reaches a later
/// prompt.
pub fn delta(step: &Step<'_>, entries: &[Value], code: &str, attempt: usize) -> Value {
    let Step {
        plan,
        wiring,
        route,
        run_dir,
        trusted,
        state_root,
        redactor,
    } = *step;
    let failed =
        |error: String| json!({"outcome": "review_failed", "error": error, "new_accidental": []});
    let unmade = |(error, kind): Unmade| json!({"outcome": "review_failed", "error": error, "error_kind": kind, "new_accidental": []});
    let routing = route.map(|inputs| inputs.routing.as_slice());
    let Some(recorded) = crate::view::receipt(entries, &Command::TarpitBaseline) else {
        return json!({"outcome": "missing", "error": "no Tarpit baseline", "new_accidental": []});
    };
    let base = base_files(plan, trusted);
    let baseline = match review_for(plan, wiring, "tarpit.baseline", routing) {
        Ok(review) => baseline_receipt(&review, &cache(state_root), &base),
        Err(error) => return unmade(error),
    };
    let again = baseline.route_input(recorded["receipt_sha256"].as_str());
    if again["status"] != recorded["route_input"]["status"]
        || again["accidental"] != recorded["route_input"]["accidental"]
    {
        return failed("baseline_changed: the baseline made again from the review cache is not the one this run recorded".to_owned());
    }
    // The base of the exact edits: the trusted copy, where a file that is not there has no bytes.
    let at_base = |path: &str| std::fs::read(trusted.join(path)).ok();
    let edits = match crate::reply::edits_on(
        &plan.inputs.task,
        code,
        plan.inputs.workflow.max_file_bytes(),
        &at_base,
    ) {
        Ok(edits) => edits,
        Err(blockers) => {
            return failed(format!(
                "the applied code cannot be read: {}",
                blockers.join("; ")
            ));
        }
    };
    let before: molly_tarpit::Files = base
        .iter()
        .map(|(path, bytes)| (path.clone(), Some(bytes.clone())))
        .collect();
    let after: molly_tarpit::Files = base
        .iter()
        .map(|(path, bytes)| {
            let content = edits
                .iter()
                .find(|edit| edit.path == *path)
                .map_or_else(|| bytes.clone(), |edit| edit.content.clone().into_bytes());
            (path.clone(), Some(content))
        })
        .collect();
    let review = match review_for(plan, wiring, "tarpit.delta", routing) {
        Ok(review) => review,
        Err(error) => return unmade(error),
    };
    let cache = cache(state_root);
    let reviewer = Reviewer {
        provider: review.provider.as_ref(),
        tier: review.tier,
        model: review.model.clone(),
        framing: Framing::Chat,
        max_output_tokens: review.output,
        max_prompt_tokens: review.prompt,
        timeout: review.timeout,
        cache: &cache,
    };
    let receipt = molly_tarpit::delta(
        &reviewer,
        &delta_task(&plan.inputs.task, redactor),
        &before,
        &after,
        &baseline,
        recorded["receipt_sha256"].as_str(),
    );
    let file = format!("tarpit-delta-{attempt}.json");
    let sha = match receipt.write(&run_dir.join(&file)) {
        Ok(sha) => sha,
        Err(error) => return failed(format!("write {file}: {error}")),
    };
    let new: Vec<Value> = receipt
        .new_accidental()
        .iter()
        .map(|finding| {
            json!({
                "path": finding.path,
                "code": finding.code,
                "line": finding.line,
                "classification": finding.classification,
                "severity": finding.severity,
            })
        })
        .collect();
    // Only a blocking finding fails the attempt, as PHP's ReviewChanges::passed() and the
    // docs say: a new accidental finding of severity warning is recorded, not refused.
    let outcome = if receipt.outcome() == "new_accidental_found"
        && !receipt
            .new_accidental()
            .iter()
            .any(|finding| finding.severity == "blocking")
    {
        "no_new_accidental"
    } else {
        receipt.outcome()
    };
    json!({
        "outcome": outcome,
        "receipt_sha256": sha,
        "file": file,
        "new_accidental": new,
    })
}

/// Refuse a run that would ask a provider `MOLLY_PROVIDERS` leaves out, before its first request
/// or warm-up: a Tarpit stage's reviewer, a patch stage that no route decides (always the local
/// model), and the provider the next route would choose. The route is worked out with a clean
/// baseline, because the real one needs a model; [`ask`] checks the route that is made.
///
/// # Errors
///
/// [`RunError::Task`] with `provider_not_allowed:<provider>`, the stage or route, and the model.
pub fn check_allow_list(
    plan: &Plan,
    wiring: &Wiring<'_>,
    route: Option<&RouteInputs>,
    trusted: &Path,
    budget: &Budget,
    entries: &[Value],
) -> Result<(), RunError> {
    let list = &wiring.allow_list;
    let workflow = &plan.inputs.workflow;
    let refuse = |what: &str, kind: ProviderKind, model: &str| {
        list.refusal(what, kind, model)
            .map_or(Ok(()), |refusal| Err(RunError::Task(refusal)))
    };
    let routing = route.map(|inputs| inputs.routing.as_slice());
    for stage in &workflow.stages {
        if stage.uses.starts_with("tarpit.") {
            // A reviewer that cannot be worked out is refused by the stage itself.
            if let Ok((kind, _, model)) = reviewer_parts(workflow, stage, routing) {
                refuse(&format!("stage {}", stage.id), kind, &model)?;
            }
        }
    }
    // Without a route every request goes to the local model, and so does the warm-up of a patch
    // stage that names its own model.
    let unrouted = workflow.stage("route.select").is_none();
    if unrouted || (workflow.warms_up() && !workflow.patch_model_from_route()) {
        let id = workflow
            .stage("agent.patch")
            .map_or("agent.patch", |stage| stage.id.as_str());
        refuse(
            &format!("stage {id}"),
            ProviderKind::Ollama,
            workflow.model(),
        )?;
    }
    if unrouted {
        return Ok(());
    }
    let Some(route) = route else { return Ok(()) };
    let files = base_files(plan, trusted);
    let clean = json!({
        "status": "clean",
        "receipt_sha256": sha256_hex(b""),
        "accidental": [],
        "handoff_sha256": route.handoff_sha256(),
        "files": file_hashes(&files),
    });
    // A route that cannot be made is refused by the route stage, which asks no model.
    let decision = serde_json::from_value(clean)
        .map_err(|error| error.to_string())
        .and_then(|baseline| made_route(plan, route, &files, baseline, budget, entries));
    let Ok(decision) = decision.map(|document| document["decision"].clone()) else {
        return Ok(());
    };
    match (
        decision["provider"].as_str().and_then(ProviderKind::parse),
        decision["model"].as_str(),
    ) {
        (Some(kind), Some(model)) => refuse(
            &format!(
                "the route (rule {})",
                decision["rule"].as_str().unwrap_or("?")
            ),
            kind,
            model,
        ),
        _ => Ok(()),
    }
}

/// `route.json` for the next attempt, from the frozen hand-off and routing config, `baseline`
/// and every earlier attempt of the task.
fn made_route(
    plan: &Plan,
    route: &RouteInputs,
    files: &[(String, Vec<u8>)],
    baseline: molly_route::Baseline,
    budget: &Budget,
    entries: &[Value],
) -> Result<Value, String> {
    let history = budget.attempts(&plan.run_id, entries).to_value();
    let attempts: molly_route::Attempts =
        serde_json::from_value(history).map_err(|error| format!("attempt history: {error}"))?;
    let current = files
        .iter()
        .map(|(path, bytes)| molly_route::FileHash {
            path: path.clone(),
            sha256: sha256_hex(bytes),
        })
        .collect();
    molly_route::route(&molly_route::Request {
        handoff_bytes: &route.handoff,
        config_bytes: &route.routing,
        baseline,
        attempts,
        routed_at: None,
        current_files: Some(current),
    })
    .map_err(|error| format!("route: {error}"))
}

/// Freeze the hand-off and routing config in the run folder once, and refuse a resumed run
/// given other files. `None` for a run without a hand-off.
///
/// # Errors
///
/// [`RunError::Task`] when a file cannot be read or differs from the frozen one, and when a
/// workflow that routes is run without both files.
pub fn route_inputs(
    plan: &Plan,
    wiring: &Wiring<'_>,
    task_file: &Path,
    run_dir: &Path,
) -> Result<Option<RouteInputs>, RunError> {
    let workflow = &plan.inputs.workflow;
    let routes = workflow.stage("route.select").is_some();
    let (Some(handoff), Some(routing)) = (&wiring.handoff, &wiring.routing) else {
        if routes {
            return Err(RunError::Task(
                "route_inputs_missing: the workflow has a route.select stage, so the run needs --handoff and --routing".to_owned(),
            ));
        }
        return Ok(None);
    };
    let read = |path: &Path| {
        std::fs::read(path).map_err(|error| RunError::Task(format!("{}: {error}", path.display())))
    };
    let handoff_bytes = read(handoff)?;
    let routing_bytes = read(routing)?;
    let handoff_value: Value = serde_json::from_slice(&handoff_bytes)
        .map_err(|error| RunError::Task(format!("{}: {error}", handoff.display())))?;
    // The gate compared the hand-off's task with the task file; the run checks it again, so a
    // library caller cannot route one task under another's hand-off.
    let task: Value = serde_json::from_slice(&plan.inputs.task_file).unwrap_or(Value::Null);
    if handoff_value["task"] != task {
        return Err(RunError::Task(
            "handoff_task_mismatch: the hand-off's task is not the task file".to_owned(),
        ));
    }
    for (name, bytes) in [
        ("handoff.json", &handoff_bytes),
        ("routing.json", &routing_bytes),
    ] {
        let frozen = run_dir.join(name);
        match std::fs::read(&frozen) {
            Ok(earlier) if earlier == *bytes => {}
            Ok(_) => {
                return Err(RunError::Task(format!(
                    "{name} differs from the one this run froze. Start a new run for a new hand-off or routing config."
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::write(&frozen, bytes).map_err(io("write"))?;
            }
            Err(error) => return Err(io("read")(error)),
        }
    }
    let repo = match task_file.parent() {
        Some(dir) => dir.join(&plan.inputs.task.repo),
        None => PathBuf::from(&plan.inputs.task.repo),
    };
    Ok(Some(RouteInputs {
        handoff: handoff_bytes,
        routing: routing_bytes,
        repo,
    }))
}

/// Setup's check of what a workflow asks for beyond the loop caps: a profile that names tools
/// (the loop gives a model no tools), a Tarpit stage that does not take its model from the
/// stage, a routed patch stage without a `route.select` stage, `route.select` without a
/// `tarpit.baseline` stage (the router refuses a missing baseline), and a Claude or mixed
/// workflow whose patch stage is not routed (the tier of a stage model is unknown).
///
/// # Errors
///
/// The named refusal `profile_not_wired:<stage id>` or `stage_not_wired:<reason>`.
pub fn unwired(workflow: &Workflow) -> Result<(), String> {
    for stage in &workflow.stages {
        if stage
            .profile
            .as_ref()
            .is_some_and(|profile| !profile.tools.is_empty())
        {
            return Err(format!("profile_not_wired:{} (tools)", stage.id));
        }
        if stage.uses.starts_with("tarpit.") {
            let profile = stage.effective_profile();
            if profile.model_source != ModelSource::Stage || stage.model.is_none() {
                return Err(format!(
                    "profile_not_wired:{} (a Tarpit stage takes its model from the stage)",
                    stage.id
                ));
            }
        }
    }
    let routes = workflow.stage("route.select").is_some();
    let routed = [workflow.patch_profile(), workflow.repair_profile()]
        .iter()
        .any(|profile| profile.model_source == ModelSource::Route);
    if routed && !routes {
        return Err(
            "stage_not_wired:route (a routed patch stage needs a route.select stage)".to_owned(),
        );
    }
    if routes && !routed {
        return Err(
            "stage_not_wired:route.select (the patch stage must take its model from the route)"
                .to_owned(),
        );
    }
    if routes && workflow.stage("tarpit.baseline").is_none() {
        return Err(
            "stage_not_wired:route.select (it needs a tarpit.baseline stage before it)".to_owned(),
        );
    }
    if workflow.inference() != crate::workflow::Inference::LocalOnly && !routed {
        return Err(format!(
            "inference_not_wired:{} (a Claude provider is used only through a route)",
            workflow.inference().as_str()
        ));
    }
    Ok(())
}

/// Tier zero is a deterministic step with no model: provider `none`, model `tier-zero` (common
/// 1.2, attempt.v1). No contract field carries the edit such a step makes, so the loop refuses
/// it (`docs/rust/wave2/decisions/molly-join.md`).
fn is_tier_zero(decision: &Value) -> bool {
    decision["provider"] == "none" || decision["model"] == "tier-zero"
}

#[cfg(test)]
mod tests;
