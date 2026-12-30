//! What a process works from: the inputs as the caller gave them, the base that the first
//! process froze, and the files that the model gets to see.

use molly_redaction::{Redactor, read_workspace_env};
use molly_verify::{base_files, git, has_to_run, required, sha256_hex};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use crate::dispatch::{Boundary, Dispatch, read_consent};
use crate::durable::{self, Lease, Previous};
use crate::flow::project::{RunWorkflow, is_flow_format, load_run_workflow};
use crate::found::Found;
use crate::journal::Journal;
use crate::knowledge::{self, ThreeGraphConfig};
use crate::pack;
use crate::packages;
use crate::plan::{Inputs, Plan};
use crate::preflight::Preflight;
use crate::revision;
use crate::workflow::{LoopCaps, load_workflow_v1};
use crate::workspace::{Workspace, materialize_with_left_out, test_left_out};
use crate::{Options, RunError, Task, WorkflowError, io, load_task, retrieve, view};

/// The options with absolute roots. Git runs in other directories, and a relative root
/// would mean another place there.
///
/// # Errors
///
/// Returns [`RunError::Io`] when the current directory is gone.
pub(crate) fn absolute(options: &Options) -> Result<Options, RunError> {
    // std::path::absolute and not canonicalize, because the directory may not exist yet.
    let state_root = std::path::absolute(&options.state_root).map_err(io("state"))?;
    let evidence_root = std::path::absolute(&options.evidence_root).map_err(io("evidence"))?;
    Ok(Options {
        state_root,
        evidence_root,
        ..options.clone()
    })
}

/// Read and check the task and the workflow.
///
/// # Errors
///
/// Returns [`RunError`] when a file cannot be read or breaks a rule of its format.
pub(crate) fn read_inputs(options: &Options) -> Result<Inputs, RunError> {
    let (task, task_file) = load_task(&options.task)?;
    let workflow_file = std::fs::read(&options.workflow).map_err(io("read workflow"))?;
    // A MOLLY-FLOW file is projected onto the runner's own stages. Any other file is read as
    // workflow.v1, only together with the check that refuses what the loop cannot run yet
    // (R7 decision 12): the refusal comes before any run starts, the "nothing ran" exit 1.
    let loaded = if is_flow_format(&workflow_file) {
        load_run_workflow(&workflow_file).map_err(RunError::Workflow)?
    } else {
        RunWorkflow {
            workflow: load_workflow_v1(&workflow_file).map_err(RunError::Workflow)?,
            approvals: Vec::new(),
        }
    };
    loaded
        .workflow
        .require_supported(&LoopCaps::integrated())
        .and_then(|()| crate::steps::unwired(&loaded.workflow))
        .map_err(|refusal| RunError::Workflow(WorkflowError::Policy(refusal)))?;
    let workflow = loaded.workflow;
    crate::bounded_edit::check_mode(&task, &workflow).map_err(RunError::Task)?;
    if workflow.stage("agent.patch").is_none() {
        return Err(RunError::Workflow(WorkflowError::Policy(
            "no agent.patch stage".to_owned(),
        )));
    }
    // A stage that waits for a person's approval needs a task whose approval boundary is a
    // person. A fixture boundary approves itself, so it cannot give that approval.
    if !loaded.approvals.is_empty() {
        let human = task
            .workflow
            .as_ref()
            .is_some_and(|dispatch| dispatch.approval_boundary == Boundary::Human);
        if !human {
            return Err(RunError::Workflow(WorkflowError::Policy(format!(
                "the workflow waits for a person's approval before {}, and only a task with a human approval boundary can give it",
                loaded.approvals.join(", ")
            ))));
        }
    }
    // Consent is checked against the task before anything is made, so a refusal changes nothing.
    let consent = match &options.consent {
        Some(path) => Some(read_consent(path, &task)?),
        None => None,
    };
    Ok(Inputs {
        task,
        task_file,
        workflow,
        workflow_file,
        consent,
    })
}

/// The digest of this program. It tells two versions apart that worked on one run. Null when the
/// file is gone, because a run does not need it.
fn program_sha256() -> Option<String> {
    let Ok(path) = std::env::current_exe() else {
        return None;
    };
    let Ok(bytes) = std::fs::read(path) else {
        return None;
    };
    Some(sha256_hex(&bytes))
}

/// The journal entry of a process that took the lease, with the one it took it from.
pub(crate) fn leased(lease: &Lease, previous: &Previous) -> Value {
    let ttl_ms = lease.ttl_ms;
    match previous {
        Previous::Expired {
            holder: previous_holder,
            expired_at_ms,
            ..
        } => json!({
            "phase": "lease_recovered",
            "holder": durable::holder(),
            "program_sha256": program_sha256(),
            "ttl_ms": ttl_ms,
            "previous_holder": previous_holder,
            "expired_at_ms": expired_at_ms,
        }),
        _ => json!({
            "phase": "lease_acquired",
            "holder": durable::holder(),
            "program_sha256": program_sha256(),
            "ttl_ms": ttl_ms,
        }),
    }
}

/// Freeze what no process has frozen yet, check out the base, and choose what the model
/// gets to see.
///
/// # Errors
///
/// Returns [`RunError::Lease`] when the lease is lost, and [`RunError::Io`] when a file
/// cannot be written or Git fails.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn prepare(
    options: &Options,
    found: &Found,
    inputs: Inputs,
    epoch: u64,
    journal: &mut Journal,
) -> Result<(Plan, Workspace), RunError> {
    prepare_with_knowledge(options, None, None, found, inputs, epoch, None, journal)
}

/// The repository that the task names, beside the task file.
pub(crate) fn repository(options: &Options, task: &Task) -> PathBuf {
    match options.task.parent() {
        Some(dir) => dir.join(&task.repo),
        None => Path::new(".").join(&task.repo),
    }
}

/// What masks the secrets in a prompt: those of this process, and those in the `.env` of the
/// repository that the task names.
///
/// # Errors
///
/// Returns [`RunError::Task`] when that `.env` cannot be read, or when a file that the model may
/// change holds a secret. Its whole-file answer would put the mask in place of the value, and the
/// Tarpit stages send these files to a model as they are in `trusted`.
pub(crate) fn prompt_redactor(
    options: &Options,
    plan: &Plan,
    trusted: &Path,
) -> Result<Redactor, RunError> {
    let environment = read_workspace_env(Some(&repository(options, &plan.inputs.task))).map_err(|_| {
        RunError::Task(
            "secrets_unreadable: Molly could not read the .env file of the repository, so it cannot tell which values to hide from the model. Nothing was sent. Correct the file, then run the task again."
                .to_owned(),
        )
    })?;
    let redactor = Redactor::of_process_and(&environment);
    let hidden = crate::steps::base_files(plan, trusted)
        .into_iter()
        .find(|(_, content)| redactor.text(content) != *content);
    if let Some((file, _)) = hidden {
        return Err(RunError::Task(format!(
            "authorized_file_has_secret: {file} holds a value that Molly hides from the model, so the file that the model returns would lose it. Nothing was sent. Move the value to .env, then start a new run."
        )));
    }
    Ok(redactor)
}

/// Freeze what no process has frozen yet, with the knowledge store of the run: `knowledge` is its
/// configuration, and `knowledge_record` what an ordinary run's `started` entry says about its
/// store. Then check out the base and choose what the model gets to see.
///
/// # Errors
///
/// As [`prepare`], and as [`knowledge::freeze_or_load_evidence_pack`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_with_knowledge(
    options: &Options,
    knowledge: Option<&ThreeGraphConfig>,
    knowledge_record: Option<&Value>,
    found: &Found,
    mut inputs: Inputs,
    epoch: u64,
    lease: Option<&Lease>,
    journal: &mut Journal,
) -> Result<(Plan, Workspace), RunError> {
    freeze_inputs(
        &found.dir,
        &options.task,
        &inputs,
        knowledge_record,
        journal,
    )?;
    inputs.task.bounded_edit.keep_recorded(journal.entries());
    let fixture = repository(options, &inputs.task);
    let workspace = freeze_base(&found.dir, &fixture, &inputs.task, epoch, journal)?;
    workspace.check_out()?;
    let plan = plan_with_knowledge(
        &found.run_id,
        &found.dir,
        inputs,
        &workspace,
        knowledge,
        lease,
        journal,
    )?;
    Ok((plan, workspace))
}

/// The repository of the task: `repo`, relative to the directory of the task file.
pub(crate) fn fixture(options: &Options, task: &Task) -> PathBuf {
    match options.task.parent() {
        Some(dir) => dir.join(&task.repo),
        None => Path::new(".").join(&task.repo),
    }
}

/// What a process works from, when the base is frozen and checked out.
///
/// # Errors
///
/// Returns [`RunError::Io`] when Git cannot list the base or frozen evidence fails verification,
/// [`RunError::Lease`] if the lease is lost before committing the frozen evidence pack, or
/// [`RunError::Task`] when a `three_graph` workflow lacks knowledge store configuration or the
/// custom steps cannot be read.
fn plan_with_knowledge(
    run_id: &str,
    dir: &Path,
    inputs: Inputs,
    workspace: &Workspace,
    knowledge: Option<&ThreeGraphConfig>,
    lease: Option<&Lease>,
    journal: &mut Journal,
) -> Result<Plan, RunError> {
    let custom_steps = custom_steps(dir)?;
    let base = base_files(&workspace.trusted, &workspace.base).map_err(io("list the base"))?;
    let vendor_from_folder = packages::from_folder(&inputs.task, &base).is_some();
    let required = required(
        &inputs.task.protected,
        inputs.task.required_tests.as_deref(),
        &base,
    );
    let evidence_pack = knowledge::freeze_or_load_evidence_pack(
        dir,
        workspace,
        &base,
        &inputs,
        knowledge,
        workspace.epoch,
        lease,
        journal,
    )?;
    let (pack, dropped) = if inputs.task.bounded_edit.pinned().is_some() {
        let item = crate::bounded_edit::frozen(&inputs.task, &workspace.trusted)
            .map_err(RunError::Task)?;
        let bounded_pack = vec![item];
        let fits_context = crate::bounded_edit::prompt_excerpt(&inputs.task, &bounded_pack)
            .is_some_and(|text| {
                let private_len = inputs
                    .task
                    .bounded_edit
                    .pinned()
                    .and_then(|bounds| bounds.writer_context.as_ref())
                    .map_or(0, |context| context.render().len());
                (text.len() + private_len).div_ceil(4)
                    <= inputs.workflow.retrieval.max_context_tokens
            });
        if !fits_context {
            return Err(RunError::Task(
                "bounded_edit excerpt exceeds the workflow context limit".into(),
            ));
        }
        (bounded_pack, Vec::new())
    } else {
        match &evidence_pack {
            Some(frozen) => pack::project_from_evidence_pack(
                &workspace.candidate(),
                &workspace.trusted,
                &base,
                &inputs.task,
                &frozen.pack,
                inputs.workflow.retrieval.max_context_tokens,
            ),
            None => retrieve(
                &workspace.candidate(),
                &workspace.trusted,
                &base,
                &inputs.task,
                inputs.workflow.retrieval.max_context_tokens,
            ),
        }
    };
    Ok(Plan {
        run_id: run_id.to_owned(),
        epoch: workspace.epoch,
        inputs,
        base: workspace.base.clone(),
        pack,
        dropped,
        missing_tests: required.blockers,
        vendor_from_folder,
        evidence_pack,
        custom_steps,
        preflight: Preflight::default(),
    })
}

/// The custom steps saved beside the run folders. A file that cannot be read stops the run, because
/// a run without the person's steps looks the same as one that followed them.
fn custom_steps(dir: &Path) -> Result<Vec<crate::custom_steps::CustomStep>, RunError> {
    let Some(state) = dir.parent() else {
        return Ok(Vec::new());
    };
    crate::custom_steps::load_steps(state).map_err(|error| {
        RunError::Task(format!(
            "custom_steps_invalid: {}: {error}. Nothing was sent to a model. Correct the file or move it away, then run the same command again.",
            crate::custom_steps::store_path(state).display()
        ))
    })
}

/// Freeze the task and workflow files once, recording their digests in the journal. An ordinary
/// run also records where its knowledge store came from, or that none was found and lexical
/// retrieval was used, as `knowledge`.
///
/// The files come first, so a journal that says started has them.
fn freeze_inputs(
    dir: &Path,
    task_file: &Path,
    inputs: &Inputs,
    knowledge_record: Option<&Value>,
    journal: &mut Journal,
) -> Result<(), RunError> {
    if view::started(journal.entries()).is_some() {
        return Ok(());
    }
    std::fs::write(dir.join("task.json"), &inputs.task_file).map_err(io("write"))?;
    std::fs::write(dir.join("workflow.yaml"), &inputs.workflow_file).map_err(io("write"))?;
    let mut started = json!({
        "phase": "started",
        "task_sha256": sha256_hex(&inputs.task_file),
        "task_key": crate::budget::TaskKey::of_task_at(&inputs.task, task_file, None).to_value(),
        "workflow_sha256": sha256_hex(&inputs.workflow_file),
    });
    // Only the default format is named, so the entry of every other run stays as it was.
    if inputs.task.bounded_edit.exact() {
        started["reply_format"] = json!(crate::REPLY_FORMAT);
    }
    if let Some(dispatch) = &inputs.task.workflow {
        started["workflow_id"] = json!(dispatch.id);
        started["contract_sha256"] = json!(dispatch.contract_sha256);
    }
    if let Some(context) = inputs
        .task
        .bounded_edit
        .pinned()
        .and_then(|bounds| bounds.writer_context.as_ref())
    {
        started["private_writer_context_sha256"] = json!(context.digest());
    }
    if let Some(record) = knowledge_record {
        started["knowledge"] = record.clone();
    }
    journal.append(started)?;
    Ok(())
}

/// Refuse a `work` directory that is a symlink, so the frozen copy and the candidate
/// checkouts of a run cannot be written outside the run directory.
fn check_work_dir(dir: &Path) -> Result<(), RunError> {
    let work = dir.join("work");
    match std::fs::symlink_metadata(&work) {
        Ok(meta) if meta.file_type().is_symlink() => Err(RunError::Io(
            "work: work is a symlink; refusing to follow it".to_owned(),
        )),
        Ok(meta) if !meta.is_dir() => Err(RunError::Io("work: work is not a directory".to_owned())),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io("work")(error)),
    }
}

/// Freeze the base repository once for all processes of the run.
///
/// A crash before the base was recorded leaves a partial repository under an older
/// epoch's name, which is never used again. The journal names the revision, and the
/// directory follows from the epoch that froze it, so no absolute local path is written.
fn freeze_base(
    dir: &Path,
    fixture: &Path,
    task: &Task,
    epoch: u64,
    journal: &mut Journal,
) -> Result<Workspace, RunError> {
    check_work_dir(dir)?;
    if let Some((revision, directory)) = view::base(journal.entries()) {
        let trusted = dir.join(&directory);
        if trusted.is_dir() {
            if !has_own_repository(&trusted) {
                return Err(RunError::Io(format!(
                    "the frozen copy {directory} has no .git directory of its own, so Git could work in another repository. Start a new run."
                )));
            }
            return Ok(Workspace {
                dir: dir.to_path_buf(),
                trusted,
                origin: fixture.to_path_buf(),
                base: revision.to_owned(),
                epoch,
            });
        }
    }
    let trusted = dir.join(view::trusted_dir(epoch));
    let (base, left_out) = if let Some(revision) = &task.revision {
        if let Some(dispatch) = &task.workflow {
            check_original_source(fixture, dispatch, revision, task)?;
        }
        freeze_commit(fixture, revision, task, &trusted)?
    } else {
        let (base, left_out) = materialize_with_left_out(fixture, &trusted)?;
        check_copy(fixture, &trusted, task)?;
        (base, left_out)
    };
    // The list is written once, with the base that it describes. The frozen copy has no `.env`
    // files to read it from, and a directory that was copied can change after the copy, so a later
    // process reads the list from this entry.
    let mut frozen = json!({ "phase": "base_frozen", "base": base });
    if !left_out.is_empty() {
        frozen["left_out"] = json!(left_out);
    }
    journal.append(frozen)?;
    Ok(Workspace {
        dir: dir.to_path_buf(),
        trusted,
        origin: fixture.to_path_buf(),
        base,
        epoch,
    })
}

/// Refuse a dispatch whose verification revision changes more than protected files of the original
/// source revision. RED runs the protected tests at the verification revision against the original
/// source, so every other file has to be the same in both. Git only reads the repository here.
///
/// # Errors
///
/// Returns [`RunError::Task`] with the first file that is not protected and differs, and
/// [`RunError::Io`] when Git cannot compare the two commits.
fn check_original_source(
    fixture: &Path,
    dispatch: &Dispatch,
    revision: &str,
    task: &Task,
) -> Result<(), RunError> {
    let changed = git(
        fixture,
        &[
            "diff",
            "--no-ext-diff",
            "--no-renames",
            "--name-only",
            "-z",
            &dispatch.source_revision,
            revision,
        ],
    )
    .map_err(|error| {
        RunError::Io(format!(
            "repo {}: the source revision {} and the verification revision {revision} cannot be compared: {error}",
            fixture.display(),
            dispatch.source_revision
        ))
    })?;
    let unprotected = changed.split_terminator('\0').find(|path| {
        !task
            .protected
            .iter()
            .any(|entry| molly_verify::matches_entry(entry, path))
    });
    match unprotected {
        None => Ok(()),
        Some(path) => Err(RunError::Task(format!(
            "The verification revision {revision} changes {path}, which is not protected, against the source revision {}. RED runs the protected tests against the original source, so only protected files may differ.",
            dispatch.source_revision
        ))),
    }
}

/// Freeze the commit `revision` of the repository `fixture` in `trusted`, with the packages of
/// Composer beside it when the task needs them. Gives the id of the base, and the paths that the
/// copy left out: the `.env` files of the commit and the links of the packages of the folder.
///
/// # Errors
///
/// Returns [`RunError`] when no run can work with this commit or with the packages of the folder.
fn freeze_commit(
    fixture: &Path,
    revision: &str,
    task: &Task,
    trusted: &Path,
) -> Result<(String, Vec<String>), RunError> {
    let (base, missing) = revision::materialize(fixture, revision, trusted)?;
    check_commit(&missing, task)?;
    let mut left_out = revision::recorded(&missing);
    let files = base_files(trusted, &base).map_err(io("list the base"))?;
    if let Some(program) = packages::from_folder(task, &files) {
        left_out.extend(packages::bring(fixture, trusted, program)?);
        left_out.sort();
        left_out.dedup();
    }
    Ok((base, left_out))
}

/// Refuse a task whose `required_tests` select a test that the commit has and the copy does not.
/// `missing` is what the copy leaves out. An entry that names one file is not asked here, because
/// the verifier says that the base does not have it. `load_task` refuses an authorized file with
/// such a name.
///
/// # Errors
///
/// Returns [`RunError::Task`] with the first such test.
fn check_commit(missing: &[String], task: &Task) -> Result<(), RunError> {
    let directories: Vec<String> = task
        .required_tests
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|entry| entry.ends_with("/**"))
        .map(ToOwned::to_owned)
        .collect();
    for path in missing {
        if has_to_run(&[], Some(&directories), path) {
            return Err(left_out_test(path));
        }
    }
    Ok(())
}

/// Refuse a task that needs a file which the given repository has and the copy does not: an
/// authorized file, or a test that `required_tests` selects. This is asked before the base is
/// frozen. A process that finds the base frozen does not look at the given repository.
///
/// # Errors
///
/// Returns [`RunError::Task`] with the first such file, and [`RunError::Io`] when a directory
/// cannot be read.
fn check_copy(fixture: &Path, copy: &Path, task: &Task) -> Result<(), RunError> {
    for file in &task.authorized_files {
        if is_there(fixture, file) && !is_there(copy, file) {
            return Err(RunError::Task(format!(
                "authorized_files names {file}. The repository has this file, but the copy that a run works on does not, because it leaves out the .env files and the target directories. So the run cannot change it."
            )));
        }
    }
    if let Some(entries) = &task.required_tests {
        if let Some(file) = test_left_out(fixture, copy, entries)? {
            return Err(left_out_test(&file));
        }
    }
    Ok(())
}

/// The refusal of a task that needs this test, which the copy leaves out.
fn left_out_test(file: &str) -> RunError {
    RunError::Task(format!(
        "required_tests selects {file}. The repository has this file, but the copy that a run works on does not, because it leaves out the target directories. So nothing would run its tests. Name the test files one by one, or give the run a repository without this build output."
    ))
}

/// Whether the disk has an entry of this name below `root`. A link counts, wherever it leads.
fn is_there(root: &Path, file: &str) -> bool {
    std::fs::symlink_metadata(root.join(file)).is_ok()
}

/// Whether this copy is a repository of its own. A `.git` that is a file or a link leads to
/// another one, and without any, git takes the next one in the directories above.
fn has_own_repository(copy: &Path) -> bool {
    std::fs::symlink_metadata(copy.join(".git")).is_ok_and(|metadata| metadata.is_dir())
}

#[cfg(test)]
fn plan(run_id: &str, inputs: Inputs, workspace: &Workspace) -> Result<Plan, RunError> {
    let base = base_files(&workspace.trusted, &workspace.base).map_err(io("list the base"))?;
    let vendor_from_folder = packages::from_folder(&inputs.task, &base).is_some();
    let required = required(
        &inputs.task.protected,
        inputs.task.required_tests.as_deref(),
        &base,
    );
    let (pack, dropped) = retrieve(
        &workspace.candidate(),
        &workspace.trusted,
        &base,
        &inputs.task,
        inputs.workflow.retrieval.max_context_tokens,
    );
    Ok(Plan {
        run_id: run_id.to_owned(),
        epoch: workspace.epoch,
        inputs,
        base: workspace.base.clone(),
        pack,
        dropped,
        missing_tests: required.blockers,
        vendor_from_folder,
        evidence_pack: None,
        custom_steps: Vec::new(),
        preflight: Preflight::default(),
    })
}

#[cfg(test)]
mod tests;
