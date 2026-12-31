//! The loop of a run: ask [`next`] what to do, do it, and write it to the journal.

use std::path::Path;
use std::time::Instant;

use molly_provider::ollama::NumPredict;
use molly_redaction::Redactor;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::accounting::{attempts, summary};
use crate::atomic::{Gate, gate, guard, shell, workflow};
use crate::budget::{Budget, Limits, TaskKey};
use crate::bundle::{bundle, bundle_with, paused};
use crate::command::Command;
use crate::durable::{Lease, elapsed_ms, now_ms};
use crate::found::find;
use crate::journal::Journal;
use crate::knowledge::{self, StoreResolution, ThreeGraphConfig};
use crate::next::{Action, Conclusion, next_with};
use crate::plan::Plan;
use crate::replay::{replay, summary_from};
use crate::reply::{FileEdit, edits_on, wants_files};
use crate::steps;
use crate::wiring::Wiring;
use crate::workflow::{Profile, Workflow};
use crate::workspace::{Applied, Workspace};
use crate::{
    Options, RunError, Summary, Task, check_local_model_url, entry, io, model, preflight, runid,
    setup, tracker, view,
};

/// Run a task end to end, durably. A run with an existing state directory resumes:
/// work that has a receipt is reused, an expired lease is reclaimed, and a run that
/// already concluded returns its result without doing anything.
///
/// A single dispatch (a task with a `workflow` section) that reaches its human boundary without
/// consent stops there with the verdict `AWAITING_APPROVAL` and is not concluded: the same run
/// id with `--consent` resumes it after its frozen contract.
///
/// # Errors
///
/// Returns [`RunError`] when the task, workflow or workspace cannot be set up, or
/// [`RunError::Lease`] when another live process holds the run or this process loses
/// its lease. Model and verification problems are not errors; they end in a verdict.
pub fn run(options: &Options) -> Result<Summary, RunError> {
    run_with_knowledge(options, None)
}

/// Run a task end to end with optional native three-graph knowledge retrieval (MME-9525).
///
/// When `knowledge` is `None`, behaves identically to [`run`] unless the resumed journal
/// already contains a committed `evidence_pack_frozen` entry (in which case the frozen pack
/// is loaded and verified fail-closed without querying any external store).
///
/// # Errors
///
/// Returns [`RunError`] when setup, lease acquisition/renewal, or frozen pack verification fails.
pub fn run_with_knowledge(
    options: &Options,
    knowledge: Option<&ThreeGraphConfig>,
) -> Result<Summary, RunError> {
    run_wired(options, knowledge, &Wiring::local())
}

/// Run a task end to end from a hand-off: [`run_with_knowledge`] with the hand-off, routing
/// config, providers and pin check of `wiring`. A workflow with `route.select`,
/// `tarpit.baseline` or `tarpit.delta` stages runs them (lifecycle stages 8, 9 and 12); a
/// routed attempt asks the provider its `route.json` chose.
///
/// # Errors
///
/// As [`run`], and [`RunError::Task`] when a routed workflow has no hand-off or routing config,
/// or a resumed run is given other ones than it froze.
pub fn run_wired(
    options: &Options,
    knowledge: Option<&ThreeGraphConfig>,
    wiring: &Wiring<'_>,
) -> Result<Summary, RunError> {
    run_with(options, Knowledge::Given(knowledge), wiring, None)
}

/// Run an ordinary request: [`run_wired`] with the knowledge store that `molly-core run` resolved
/// ([`knowledge::resolve_store`]) instead of a configuration.
///
/// With a store, the run compiles and freezes the evidence pack of every graph of the workspace
/// (framework, application, work and each registered graph) before any model request, and the
/// prompt lists the reusable structures that the graphs hold. A workflow that asks for graph
/// retrieval ends `NOT_RUN` without a model request when a graph is missing, stale or invalid.
/// Without a store, such a workflow is refused before anything is written, and a lexical one runs
/// with lexical retrieval and records that no store was found on its `started` entry. A resumed
/// or replayed run uses its frozen pack, whatever the store holds now.
///
/// # Errors
///
/// As [`run_wired`], and [`RunError::Task`] (`knowledge_store_missing`) for a new run whose
/// workflow asks for graph retrieval without a store.
pub fn run_resolved(
    options: &Options,
    store: &StoreResolution,
    wiring: &Wiring<'_>,
) -> Result<Summary, RunError> {
    run_with(options, Knowledge::Resolved(store), wiring, None)
}

/// Start the bounded writer only after the caller's ordered private gate sealed Step 3.
pub fn run_private_writer(
    options: &Options,
    wiring: &Wiring<'_>,
    context: &crate::private_step3::WriterContext,
) -> Result<Summary, RunError> {
    run_with(options, Knowledge::Given(None), wiring, Some(context))
}

/// What a run knows about its knowledge store.
#[derive(Clone, Copy)]
enum Knowledge<'a> {
    /// The caller's configuration, or none: [`run_with_knowledge`] and [`run_wired`].
    Given(Option<&'a ThreeGraphConfig>),
    /// The store that `molly-core run` resolved: [`run_resolved`].
    Resolved(&'a StoreResolution),
}

fn run_with(
    options: &Options,
    knowledge: Knowledge<'_>,
    wiring: &Wiring<'_>,
    private_context: Option<&crate::private_step3::WriterContext>,
) -> Result<Summary, RunError> {
    let started = Instant::now();
    let options = &setup::absolute(options)?;
    check_local_model_url(&options.ollama_url)?;
    let mut inputs = setup::read_inputs(options)?;
    let validated_context = wiring
        .loop_gate
        .map(|gate| gate.private_writer_context(&inputs.task, &inputs.task_file))
        .transpose()?
        .flatten();
    if private_context.is_some()
        && private_context.map(crate::private_step3::WriterContext::digest)
            != validated_context
                .as_ref()
                .map(crate::private_step3::WriterContext::digest)
    {
        return Err(RunError::Task(
            "private_step3_context_not_bound_to_protocol".into(),
        ));
    }
    let private_context = validated_context.as_ref();
    if let Some(context) = private_context {
        context.bind(&mut inputs.task, &inputs.task_file)?;
    }
    let workflow_id = inputs
        .task
        .workflow
        .as_ref()
        .map(|dispatch| dispatch.id.clone());
    // An ordinary run decides about its store before anything is made: a new run whose workflow
    // asks for graph retrieval without a store is refused here.
    let knowledge = if private_context.is_some() {
        Knowledge::Given(None)
    } else {
        knowledge
    };
    let (config, knowledge_record) = match knowledge {
        Knowledge::Given(config) => (config.cloned(), None),
        Knowledge::Resolved(resolution) => {
            // A run is new when its journal has no recorded entries yet, whatever names it: a
            // fresh --run-id or a task with a workflow section is a new run too.
            let new_run =
                !crate::found::has_recorded_entries(options, inputs.task.workflow.as_ref())?;
            let (config, record) = knowledge::ordinary(
                resolution,
                &setup::repository(options, &inputs.task),
                &inputs.workflow,
                new_run,
            )?;
            (config, Some(record))
        }
    };
    let found = find(options, &inputs.task.id, inputs.task.workflow.as_ref())?;
    if let Some(started) = view::started(&found.entries) {
        let frozen = started["private_writer_context_sha256"].as_str();
        if frozen != private_context.map(crate::private_step3::WriterContext::digest) {
            return Err(RunError::Task(
                "private_step3_context_changed_on_resume".into(),
            ));
        }
    }

    // A resumed ordinary run keeps the retrieval it started with: a run that began without a
    // store, or before Molly recorded one, does not switch to graph evidence halfway.
    let config = match view::started(&found.entries) {
        Some(started)
            if knowledge_record.is_some()
                && view::evidence_pack(&found.entries).is_none()
                && started["knowledge"]["store"] != "found" =>
        {
            None
        }
        _ => config,
    };
    if let Some(gate) = wiring.loop_gate {
        gate.same_run(&found.entries, &inputs)?;
    } else {
        crate::loop_gate::LoopGate::require_bound_input(&found.entries)?;
    }
    if let Some(conclusion) = view::conclusion(&found.entries) {
        return replay(
            options,
            &found.run_id,
            &found.dir,
            &found.entries,
            &conclusion,
        )
        .map(|summary| Summary {
            workflow_id,
            ..summary
        });
    }
    found.check_resumable(&inputs)?;
    // The verifier and the copy of a killed process are left behind in the temp directory. The
    // sweep takes only the ones of processes that are gone, so this run leaves the live ones alone.
    molly_verify::remove_stale_scratch();
    let (lease, previous) = Lease::acquire(&found.dir, &found.run_id, options.lease_ttl_ms)?;
    let mut journal = Journal::open(&found.dir, &found.run_id, &lease)?;
    journal.append(setup::leased(&lease, &previous))?;
    // Recheck the journal under the lease rather than trusting the pre-lease read.
    let private_check = match wiring.loop_gate {
        Some(gate) => gate
            .same_run(journal.entries(), &inputs)
            .and_then(|()| gate.bind_private_start(&mut journal)),
        None => crate::loop_gate::LoopGate::require_bound_input(journal.entries()),
    };
    if let Err(error) = private_check {
        let _ = lease.release();
        return Err(error);
    }

    let prepared = setup::prepare_with_knowledge(
        options,
        config.as_ref(),
        knowledge_record.as_ref(),
        &found,
        inputs,
        lease.epoch,
        Some(&lease),
        &mut journal,
    )
    .and_then(|(plan, workspace)| {
        let redactor = setup::prompt_redactor(options, &plan, &workspace.trusted)?;
        Ok((plan, workspace, redactor))
    });
    let (mut plan, workspace, redactor) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = lease.release();
            return Err(error);
        }
    };
    // Before anything is asked: can this machine run the commands of the task? A failed check
    // ends the run in `next` with `NOT_RUN`, and no model request is sent (MME-9774).
    let fixture = setup::fixture(options, &plan.inputs.task);
    plan.preflight = preflight::check(options, &found.dir, &fixture, &plan, &workspace.trusted);
    if let Some(gate) = wiring.loop_gate {
        if let Err(error) = gate.bind(&plan.inputs.task, &workspace, &mut journal) {
            let _ = lease.release();
            return Err(error);
        }
    }
    preflight::resolve_private_php_database(&mut plan, &workspace.trusted, || {
        workspace.red(options)
    });
    let atomic = crate::atomic::applies(&plan);
    let dispatched = plan.inputs.task.workflow.is_some();
    let mut waiting = false;
    // One live run per task (R6 decision 24): the ledger is read once, so a second run of the
    // same task started now would not see this one's attempts. It waits for this lease like
    // a second process on one run does (exit 4).
    let key = TaskKey::of_task_at(&plan.inputs.task, &options.task, None);
    if let Some(index) = &wiring.ledger_index {
        if let Err(error) = bind_state(index, &key, &options.state_root) {
            let _ = lease.release();
            return Err(error);
        }
    }
    let task_lease = match task_lease(options, &key, &plan.run_id) {
        Ok(task_lease) => task_lease,
        Err(error) => {
            let _ = lease.release();
            return Err(error);
        }
    };
    let route_inputs = match steps::route_inputs(&plan, wiring, &options.task, &found.dir) {
        Ok(route_inputs) => route_inputs,
        Err(error) => {
            let _ = lease.release();
            let _ = task_lease.release();
            return Err(error);
        }
    };
    let limits = plan.inputs.workflow.budget_limits();
    let budget = Budget::of_task(&options.state_root, &key, &plan.run_id).with_limits(Limits {
        attempts_per_task: limits.attempts_per_task,
        attempts_per_fingerprint: limits.attempts_per_fingerprint,
    });
    if let Err(error) = steps::check_allow_list(
        &plan,
        wiring,
        route_inputs.as_ref(),
        &workspace.trusted,
        &budget,
        journal.entries(),
    ) {
        let _ = lease.release();
        let _ = task_lease.release();
        return Err(error);
    }
    let mut applied: Option<Candidate> = None;
    let mut model_checked = false;
    // Whether the stage model is a reasoning model, asked once when the first request needs it.
    let mut reasoning: Option<Option<bool>> = None;
    while view::conclusion(journal.entries()).is_none() {
        lease.check()?;
        task_lease.check()?;
        let mut candidate: Option<Candidate> = None;
        let mut decide = |journal: &Journal| {
            candidate = applied.take();
            next_with(
                &plan,
                journal.entries(),
                candidate.as_ref().map(|candidate| candidate.diff.as_str()),
                &budget,
            )
        };
        let action = if atomic {
            match gate(&plan, journal.entries()) {
                Gate::Open => guard(&plan, journal.entries(), decide(&journal)),
                Gate::Refuse(conclusion) => Action::Conclude(conclusion),
                Gate::Await => {
                    wait_for_consent(options, &plan, &mut journal)?;
                    waiting = true;
                    break;
                }
                step => {
                    shell::step(options, &plan, &workspace, &mut journal, step)?;
                    continue;
                }
            }
        } else {
            decide(&journal)
        };
        // The model is checked once in each process, right before it is first needed, so that a
        // run waiting at its human boundary is not ended by a model that it does not ask yet.
        // Routed requests (tier: Some(_)) go through steps::ask and its configured provider,
        // not the local Ollama URL.
        let uses_ollama = matches!(
            &action,
            Action::Warm
                | Action::Ask {
                    command: Command::ModelRequest { tier: None, .. },
                    ..
                }
        );
        if !model_checked && uses_ollama {
            model_checked = true;
            let check = preflight::model(&options.ollama_url, plan.inputs.workflow.model());
            let failed = !check.failures.is_empty();
            plan.preflight.add(check);
            if failed {
                // `next` decides again, and ends the run without a request.
                continue;
            }
        }
        // Built in each pass, after the model check, so that the check can add to the plan.
        let step = || steps::Step {
            plan: &plan,
            wiring,
            route: route_inputs.as_ref(),
            run_dir: &found.dir,
            trusted: &workspace.trusted,
            state_root: &options.state_root,
            redactor: &redactor,
        };
        match action {
            Action::Warm => {
                journal.append(model::warm(&options.ollama_url, &plan.inputs.workflow))?;
            }
            Action::Settle {
                command,
                lost_epoch,
            } => {
                journal.append(entry::interrupted(&command, lost_epoch))?;
            }
            Action::Ask { command, prompt } => {
                // A routed request goes to the provider that its route chose. Any other goes to
                // the local Ollama, whose version says how to read its prompt counters.
                let routed = matches!(command, Command::ModelRequest { tier: Some(_), .. });
                let bounded_tokens = plan
                    .inputs
                    .task
                    .bounded_edit
                    .pinned()
                    .filter(|_| !routed)
                    .map(|bounds| u32::from(bounds.output_tokens()));
                let mut request = if routed {
                    model::request(&prompt)
                } else {
                    model::local_request(&options.ollama_url, &prompt)
                };
                if let Some(cap) = bounded_tokens {
                    request["requested_generation"] = model::bounded_generation_request(cap);
                }
                journal.append(entry::request_intent(&command, request))?;
                // A dispatch brackets the request: an open one is a model effect nobody can rule out.
                let request_id = dispatched.then(|| workflow::request_id(&command, plan.epoch));
                if let Some(id) = &request_id {
                    journal.append(workflow::model_request(id, &command))?;
                }
                // The command keeps the digest of the prompt as composed, so a restart finds it again.
                let prompt =
                    String::from_utf8_lossy(&redactor.text(prompt.as_bytes())).into_owned();
                record_prompt(&found.dir, &command, &prompt);
                post(options, &plan, &mut journal, &lease)?;
                let mut reply = if routed {
                    steps::ask(&plan, wiring, journal.entries(), &command, &prompt)?
                } else {
                    // A pinned bounded edit starts from its own limit. Any other request
                    // starts from what the variable or the model gives. The model's entry in
                    // Ollama's list is read once in a process.
                    let room = match bounded_tokens {
                        Some(cap) => NumPredict::Limit(cap),
                        None => model::first_room(*reasoning.get_or_insert_with(|| {
                            model::reasoning(&options.ollama_url, plan.inputs.workflow.model())
                        })),
                    };
                    // A cut answer is written down before the prompt is sent again, so a
                    // process that dies during the retry still leaves it.
                    let mut cut = |reply: &Value| record_model_reply(&found.dir, &command, reply);
                    model::ask(
                        &options.ollama_url,
                        &plan.inputs.workflow,
                        &prompt,
                        bounded_tokens.is_some(),
                        room,
                        &mut cut,
                    )
                };
                if plan.inputs.task.bounded_edit.pinned().is_some() && !reply["error"].is_string() {
                    let response = reply["response"].as_str().unwrap_or_default();
                    reply["bounded_edit_valid"] = json!(
                        crate::bounded_edit::expand(&plan.inputs.task, &plan.pack, response)
                            .is_ok()
                    );
                }
                record_model_reply(&found.dir, &command, &reply);
                journal.append(entry::result(&command, &reply))?;
                if let Some(id) = &request_id {
                    journal.append(workflow::model_response(id))?;
                }
            }
            Action::Apply { code } if atomic => {
                applied = Some(Candidate {
                    diff: shell::apply(&plan, &workspace, &mut journal, &code)?,
                    ..Candidate::default()
                });
            }
            Action::Baseline { command } => {
                journal.append(entry::intent(&command))?;
                let result = steps::baseline(&step());
                journal.append(entry::result(&command, &result))?;
            }
            Action::Route { command } => {
                journal.append(entry::intent(&command))?;
                let Command::Route { attempt } = command else {
                    return Err(RunError::Io("a route needs a route command".to_owned()));
                };
                let result = steps::route(&step(), &budget, journal.entries(), attempt);
                journal.append(entry::result(&command, &result))?;
            }
            Action::Delta { command, code } => {
                journal.append(entry::intent(&command))?;
                let Command::TarpitDelta { attempt, .. } = command else {
                    return Err(RunError::Io("a delta needs a delta command".to_owned()));
                };
                let result = steps::delta(&step(), journal.entries(), &code, attempt);
                journal.append(entry::result(&command, &result))?;
            }
            Action::Apply { code } => {
                let profile = writing_profile(&plan.inputs.workflow, journal.entries());
                applied = Some(apply(
                    &workspace,
                    &plan.inputs.task,
                    &profile,
                    plan.inputs.workflow.max_file_bytes(),
                    &code,
                )?);
            }
            Action::Verify { command, diff } if atomic => {
                shell::verify(options, &plan, &workspace, &mut journal, &command, &diff)?;
                post(options, &plan, &mut journal, &lease)?;
            }
            Action::Verify { command, diff } => {
                journal.append(entry::intent(&command))?;
                // A candidate that was refused is never written, so there is nothing to verify:
                // its verdict is a FAIL with the reasons, and the next attempt hears them.
                let (verdict, files) = match candidate {
                    Some(Candidate {
                        refused: Some(blockers),
                        files,
                        ..
                    }) if diff.is_empty() => (refused_verdict(&blockers), files),
                    candidate => (
                        workspace.verify(options, &command, &diff)?,
                        candidate
                            .map(|candidate| candidate.files)
                            .unwrap_or_default(),
                    ),
                };
                let mut result = json!({"diff": diff, "verdict": verdict});
                // A run of one file keeps the journal it always had: the diff names the file.
                if wants_files(&plan.inputs.task) && !files.is_empty() {
                    result["files"] = Value::Array(files);
                }
                journal.append(entry::result(&command, &result))?;
                post(options, &plan, &mut journal, &lease)?;
            }
            Action::Conclude(conclusion) => {
                let redactor = Redactor::of_process();
                if dispatched {
                    // GREEN and the receipt are journaled before the conclusion, with the digests
                    // of the bytes that the bundle writes. Neither depends on the times, so this
                    // pass writes nothing.
                    let files = bundle(&plan, journal.entries(), &conclusion, 0, 0, &redactor);
                    for entry in workflow::closing(journal.entries(), &conclusion, &files) {
                        journal.append(entry)?;
                    }
                }
                journal.append(entry::intent(&Command::Conclude))?;
                let wall_ms = elapsed_ms(started);
                let evidence = runid::create_contained(
                    &options.evidence_root,
                    &plan.run_id,
                    !found.entries.is_empty(),
                )?;
                // The bundle has to be complete before the journal says that the run is
                // concluded.
                for (path, bytes) in bundle_with(
                    &plan,
                    journal.entries(),
                    &conclusion,
                    wall_ms,
                    now_ms(),
                    &redactor,
                    stage_files(&found.dir, journal.entries()),
                ) {
                    write(&evidence.join(path), &bytes)?;
                }
                let requests = attempts(&plan, journal.entries(), &conclusion);
                let summary_value = summary(&requests, &conclusion, wall_ms);
                journal.append(entry::result(&Command::Conclude, &summary_value))?;
                post(options, &plan, &mut journal, &lease)?;
            }
        }
    }
    lease.release()?;
    task_lease.release()?;
    workspace.remove();
    let conclusion = if waiting {
        // The counts are of the requests journaled so far: none, because the model is not asked
        // before consent.
        let pending = Conclusion {
            verdict: json!({"outcome": "AWAITING_APPROVAL"}),
            diff: String::new(),
        };
        let requests = attempts(&plan, journal.entries(), &pending);
        let mut waiting = summary(&requests, &pending, elapsed_ms(started));
        waiting["epoch"] = json!(plan.epoch);
        waiting["resumed"] = json!(plan.epoch > 1);
        waiting
    } else {
        view::conclusion(journal.entries()).unwrap_or_default()
    };
    let mut summary = summary_from(
        &plan.run_id,
        &found.dir,
        &conclusion,
        &options.evidence_root,
        false,
    );
    summary.workflow_id = workflow_id;
    summary.warnings = budget.warnings();
    Ok(summary)
}

/// Stop at the human boundary: say so in the journal once for this process, and write the
/// evidence that a waiting run has, with the RED record and the frozen contract. The model is not
/// asked, and nothing is implemented.
fn wait_for_consent(options: &Options, plan: &Plan, journal: &mut Journal) -> Result<(), RunError> {
    let dispatch = plan
        .inputs
        .task
        .workflow
        .as_ref()
        .ok_or_else(|| RunError::Task("only a workflow waits for consent".to_owned()))?;
    if !workflow::awaited_in(journal.entries(), plan.epoch) {
        let frozen_sha256 = workflow::frozen(journal.entries())
            .and_then(|entry| entry["record_sha256"].as_str())
            .unwrap_or_default()
            .to_owned();
        journal.append(workflow::awaiting_entry(dispatch, &frozen_sha256))?;
    }
    let evidence = runid::create_contained(&options.evidence_root, &plan.run_id, true)?;
    for (path, bytes) in paused(plan, journal.entries(), &Redactor::of_process()) {
        write(&evidence.join(path), &bytes)?;
    }
    Ok(())
}

/// The files the route and Tarpit steps wrote in the run folder (`route-<n>.json`,
/// `tarpit-baseline.json`, `tarpit-delta-<n>.json`), by the name their journal result gives,
/// for the evidence bundle. A name that is not a plain file name is left out.
fn stage_files(dir: &Path, entries: &[Value]) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in entries {
        if entry["phase"].as_str() != Some("result")
            || !matches!(
                Command::parse(entry),
                Some(Command::Route { .. } | Command::TarpitBaseline | Command::TarpitDelta { .. })
            )
        {
            continue;
        }
        let Some(name) = entry["result"]["file"].as_str() else {
            continue;
        };
        let plain = !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.'))
            && !name.starts_with('.');
        if !plain || files.iter().any(|(known, _)| known == name) {
            continue;
        }
        if let Ok(bytes) = std::fs::read(dir.join(name)) {
            files.push((name.to_owned(), bytes));
        }
    }
    files
}

/// What the apply step made of a reply, for the verify step that follows it.
#[derive(Debug, Default)]
struct Candidate {
    /// The diff against the base; empty when the candidate was refused.
    diff: String,
    /// Why nothing was written, when nothing was.
    refused: Option<Vec<String>>,
    /// Each file that the reply named, for the journal.
    files: Vec<Value>,
}

/// The lease that keeps a second run of the same task from starting while this one is live.
/// It lives under the state root in a folder named after the task key's digest, which
/// `budget::Prior::from_state` skips: it has no journal.
fn task_lease(options: &crate::Options, key: &TaskKey, run_id: &str) -> Result<Lease, RunError> {
    let dir = options.state_root.join(".task-leases").join(key.digest());
    std::fs::create_dir_all(&dir).map_err(io("mkdir task lease"))?;
    let (lease, _) = Lease::acquire_for_task(&dir, run_id, options.lease_ttl_ms)?;
    Ok(lease)
}

/// Bind the task to one state root: the first run of `key` writes `<index>/<digest>.json` with
/// the state root's real path, and a later run with another state root is refused, so a fresh
/// `--state` cannot give a task a fresh budget. Nothing is changed when the binding holds.
///
/// # Errors
///
/// [`RunError::Task`] (`ledger_bound`) when the task is bound to another state root, and
/// [`RunError::Io`] when the binding cannot be read or written.
pub(crate) fn bind_state(index: &Path, key: &TaskKey, state_root: &Path) -> Result<(), RunError> {
    std::fs::create_dir_all(state_root).map_err(io("mkdir state root"))?;
    let state = std::fs::canonicalize(state_root).map_err(io("state root"))?;
    let file = index.join(format!("{}.json", key.digest()));
    let bound = |text: &[u8]| -> Result<(), RunError> {
        let binding: Value = serde_json::from_slice(text)
            .map_err(|error| RunError::Io(format!("{}: {error}", file.display())))?;
        let held = binding["state_root"].as_str().unwrap_or_default();
        if held == state.to_string_lossy() {
            Ok(())
        } else {
            Err(RunError::Task(format!(
                "ledger_bound: task {} in {} keeps its attempts in {held}, so its budget is counted there. Run it with --state {held}. {} binds it; a person who wants a fresh budget gives the task a new id.",
                key.id,
                key.repo,
                file.display()
            )))
        }
    };
    match std::fs::read(&file) {
        Ok(text) => return bound(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io("ledger binding")(error)),
    }
    std::fs::create_dir_all(index).map_err(io("mkdir ledger index"))?;
    let binding = json!({"task_key": key.to_value(), "state_root": state.to_string_lossy()});
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)
        .and_then(|mut handle| {
            std::io::Write::write_all(&mut handle, binding.to_string().as_bytes())
        });
    match written {
        Ok(()) => Ok(()),
        // Another run bound it first.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            bound(&std::fs::read(&file).map_err(io("ledger binding"))?)
        }
        Err(error) => Err(io("ledger binding")(error)),
    }
}

/// The profile of the stage whose reply is being applied: the last model request says which
/// (`implement` is the patch stage, `repair` the repair stage).
pub(crate) fn writing_profile(workflow: &Workflow, entries: &[Value]) -> Profile {
    let stage = entries
        .iter()
        .rev()
        .filter(|entry| entry["phase"] == "intent")
        .find_map(|entry| match Command::parse(entry) {
            Some(Command::ModelRequest { stage, .. }) => Some(stage),
            _ => None,
        });
    match stage.as_deref() {
        Some("repair") => workflow.repair_profile(),
        _ => workflow.patch_profile(),
    }
}

/// Read the files out of `code`, and write them to the candidate when every one may be written
/// ([`checked_edits`]). The workspace then refuses links and other spellings on the disk (R3).
fn apply(
    workspace: &Workspace,
    task: &Task,
    profile: &Profile,
    max_file_bytes: usize,
    code: &str,
) -> Result<Candidate, RunError> {
    let base = |path: &str| workspace.at_base(path).ok().flatten();
    let named = match checked_edits(task, profile, max_file_bytes, code, &base) {
        Ok(named) => named,
        Err(refused) => {
            return Ok(Candidate {
                diff: String::new(),
                refused: Some(refused.blockers),
                files: refused.files,
            });
        }
    };
    let files: Vec<Value> = named.iter().map(file_record).collect();
    Ok(match workspace.apply(task, &named)? {
        Applied::Diff(diff) => Candidate {
            diff,
            refused: None,
            files,
        },
        Applied::Refused(blockers) => Candidate {
            diff: String::new(),
            refused: Some(blockers),
            files,
        },
    })
}

/// A reply that may not be written: why, and the files it named when it could be read.
#[derive(Debug)]
pub(crate) struct RefusedReply {
    pub blockers: Vec<String>,
    pub files: Vec<Value>,
}

/// The files of a reply, when every one may be written: each is at most `max_file_bytes`, its
/// path is in the task's scope, and the stage profile may write it (R7 `Profile::may_write`, the
/// intersection of its `write_paths` and the authorized files). The loop and an atomic task both
/// apply a reply through this check, so neither writes what the other refuses. `base` gives a
/// file as the base of the run has it, for the exact edits of a reply (`reply::edits_on`).
///
/// # Errors
///
/// [`RefusedReply`] with a blocker for each reason. Nothing is written.
pub(crate) fn checked_edits(
    task: &Task,
    profile: &Profile,
    max_file_bytes: usize,
    code: &str,
    base: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Vec<FileEdit>, RefusedReply> {
    let named = edits_on(task, code, max_file_bytes, base).map_err(|blockers| RefusedReply {
        blockers,
        files: Vec::new(),
    })?;
    // R3's scope refusals first, so a reply hears the most exact reason (protected_path,
    // path_escape); the stage profile is checked on what is left.
    let mut blockers = crate::workspace::scope::refusals(task, &named);
    if blockers.is_empty() {
        blockers = named
            .iter()
            .filter(|edit| !profile.may_write(&edit.path, &task.authorized_files))
            .map(|edit| {
                format!(
                    "not_writable: {}",
                    crate::workspace::scope::shown(&edit.path)
                )
            })
            .collect();
    }
    if blockers.is_empty() {
        Ok(named)
    } else {
        Err(RefusedReply {
            blockers,
            files: named.iter().map(file_record).collect(),
        })
    }
}

/// What the journal says about one file of a reply: its path, and the digest and size of what
/// the reply has for it. The contents are in the reply already, and the change in the diff.
pub(crate) fn file_record(edit: &FileEdit) -> Value {
    json!({
        "path": edit.path,
        "sha256": sha256_hex(edit.content.as_bytes()),
        "bytes": edit.content.len(),
    })
}

/// The verdict of a candidate that the run refused to write. It is a FAIL, never a PASS: only the
/// verifier passes a candidate.
fn refused_verdict(blockers: &[String]) -> Value {
    let mut all = vec![Value::from("candidate_refused")];
    all.extend(blockers.iter().cloned().map(Value::from));
    json!({"outcome": "FAIL", "blockers": all, "refused_by": "molly-run"})
}

fn post(
    options: &Options,
    plan: &Plan,
    journal: &mut Journal,
    lease: &Lease,
) -> Result<(), RunError> {
    if let Some(config) = &options.tracker {
        tracker::post(config, &plan.run_id, journal, lease)?;
    }
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), RunError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io("mkdir"))?;
    }
    std::fs::write(path, bytes).map_err(io("write"))
}

/// Write down the prompt as it was sent, with its secrets already masked.
fn record_prompt(dir: &Path, command: &Command, prompt: &str) {
    use std::io::Write as _;
    let Command::ModelRequest {
        attempt,
        stage,
        prompt_sha256,
        ..
    } = command
    else {
        return;
    };
    let line = json!({
        "attempt": attempt,
        "stage": stage,
        "prompt_sha256": prompt_sha256,
        "prompt": prompt,
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("prompts.jsonl"))
    {
        let _ = writeln!(file, "{line}");
    }
}

fn record_model_reply(dir: &Path, command: &Command, reply: &serde_json::Value) {
    use std::io::Write as _;
    let Command::ModelRequest {
        attempt,
        stage,
        prompt_sha256,
        ..
    } = command
    else {
        return;
    };
    let redactor = Redactor::of_process();
    let response = reply["response"]
        .as_str()
        .map(|s| String::from_utf8_lossy(&redactor.text(s.as_bytes())).into_owned());
    let error = reply["error"]
        .as_str()
        .map(|s| String::from_utf8_lossy(&redactor.text(s.as_bytes())).into_owned());
    // The thinking of the model is redacted as its response is.
    let thinking = reply["thinking"]
        .as_str()
        .map(|s| String::from_utf8_lossy(&redactor.text(s.as_bytes())).into_owned());
    if response.as_deref().unwrap_or("").is_empty()
        && error.as_deref().unwrap_or("").is_empty()
        && thinking.is_none()
    {
        return;
    }
    let mut line = json!({
        "attempt": attempt,
        "stage": stage,
        "prompt_sha256": prompt_sha256,
        "response": response,
        "error": error,
    });
    // A reply without thinking, and one that was not cut, keeps the line it always had.
    if let Some(thinking) = thinking {
        line["thinking"] = json!(thinking);
    }
    if reply["done_reason"] == "length" {
        line["done_reason"] = json!("length");
        line["num_predict"] = reply["num_predict"].clone();
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("prompts.jsonl"))
    {
        let _ = writeln!(file, "{line}");
    }
}

#[cfg(test)]
mod binding_tests {
    use super::{RunError, TaskKey, bind_state};

    #[test]
    fn a_task_is_bound_to_the_first_state_root_it_ran_in() {
        let root = std::env::temp_dir().join(format!("molly-bind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let key = TaskKey {
            id: "task".to_owned(),
            repo: "/repo".to_owned(),
            revision: None,
            handoff_id: None,
            given_repo: "repo".to_owned(),
        };
        let index = root.join("home/task-ledgers");
        assert!(bind_state(&index, &key, &root.join("a")).is_ok());
        assert!(
            bind_state(&index, &key, &root.join("a")).is_ok(),
            "the same root again"
        );
        match bind_state(&index, &key, &root.join("b")) {
            Err(RunError::Task(message)) => {
                assert!(message.starts_with("ledger_bound:"), "{message}");
                assert!(message.contains("--state"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        let other = TaskKey {
            id: "another".to_owned(),
            ..key
        };
        assert!(bind_state(&index, &other, &root.join("b")).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
