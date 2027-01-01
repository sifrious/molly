//! The commands of the loop for a caller that is not written in Rust.
//!
//! Every command reads one JSON document and prints one. `molly-loop` and `molly-core loop`
//! both answer with [`answer`], so the two programs cannot differ.

use crate::change::{Arrival, ChangeRecord, Provenance};
use crate::claim::Context;
use crate::entry::Entry;
use crate::facilitator::{Texts, may_act, missing, next};
use crate::gaps::{Gaps, Missing};
use crate::handoff::{Refusal, read_document, read_record};
use crate::run::Run;
use crate::steps::{FollowUp, Limits, Monitor, Record};
use crate::triage_form::TriageForm;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The commands, one to a line, for a usage text.
pub const COMMANDS: &str = "  change   an arrival                    prints its change record
  start    a change record               prints an empty run
  add      {run, entry}                  prints the run with the entry
  check    {run, record, texts}          prints whether the record is complete, and what comes next
  next     {run, texts}                  prints the next action
  triage   {change, triage, texts}       prints what the triage record lacks, in either form
  digest   a step record                 prints the digest that messages cite
  flags    a monitor record              prints what a person should look at
  open     {parent, follow_up, open, provenance, limits}   prints the runs to open";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    run: Run,
    entry: Entry,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckRecord {
    run: Run,
    record: Record,
    #[serde(default)]
    texts: Texts,
}

/// A run with the texts that it cites, as `next` reads it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunWithTexts {
    pub run: Run,
    #[serde(default)]
    pub texts: Texts,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckTriage {
    change: ChangeRecord,
    triage: TriageForm,
    #[serde(default)]
    texts: Texts,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    parent: ChangeRecord,
    follow_up: FollowUp,
    #[serde(default)]
    open: Vec<ChangeRecord>,
    provenance: Provenance,
    #[serde(default)]
    limits: Limits,
}

/// What a caller prints for a document that was refused. `fields` is there only when the step
/// records have wrong fields.
#[must_use]
pub fn refused(refusal: &Refusal) -> Value {
    let mut document = json!({"status": "refused", "error": refusal.error});
    if !refusal.fields.is_empty() {
        document["fields"] = json!(refusal.fields);
    }
    document
}

/// Answers one command, or `None` when there is no such command.
///
/// # Errors
/// Why the document was refused.
#[must_use]
pub fn answer(command: &str, input: &str) -> Option<Result<Value, Refusal>> {
    Some(match command {
        "change" => read::<Arrival>(input).and_then(|arrival| {
            let record = ChangeRecord::new(arrival).map_err(|error| error.to_string())?;
            Ok(json!(record))
        }),
        "start" => read::<ChangeRecord>(input).map(|change| json!(Run::new(change))),
        "add" => read_document::<Add>(input.as_bytes()).and_then(|Add { mut run, entry }| {
            run.add(entry).map_err(|error| error.to_string())?;
            Ok(json!(run))
        }),
        "check" => read_document::<CheckRecord>(input.as_bytes()).and_then(check),
        "next" => read_document::<RunWithTexts>(input.as_bytes())
            .map(|RunWithTexts { run, texts }| decision(&run, &texts)),
        "triage" => read::<CheckTriage>(input).map(|check| json!({"missing": triage_gaps(&check)})),
        "digest" => {
            read_record::<Record>(input.as_bytes()).map(|record| json!({"sha256": record.sha256()}))
        }
        "flags" => read::<Monitor>(input).map(|monitor| json!({"flags": monitor.flags()})),
        "open" => read::<Open>(input).and_then(|o| {
            let runs = o
                .follow_up
                .open_runs(&o.parent, &o.open, o.limits, &o.provenance);
            Ok(json!({"runs": runs.map_err(|error| error.to_string())?}))
        }),
        _ => return None,
    })
}

fn read<T: DeserializeOwned>(input: &str) -> Result<T, Refusal> {
    serde_json::from_str(input).map_err(|error| error.to_string().into())
}

/// What `next` prints: the next action, whether the run may act, and the open questions.
#[must_use]
pub fn decision(run: &Run, texts: &Texts) -> Value {
    json!({
        "change": run.change().id(),
        "next": next(run, texts),
        "may_act": may_act(run, texts),
        "open_questions": run.open_questions(),
    })
}

/// Hands the record over in a copy of the run, and says what the run would do then.
fn check(input: CheckRecord) -> Result<Value, Refusal> {
    let CheckRecord {
        mut run,
        record,
        texts,
    } = input;
    let (step, sha256) = (record.step(), record.sha256());
    run.add(Entry::Handoff { record })
        .map_err(|error| error.to_string())?;
    let missing = missing(&run, &texts, step);
    let mut answer = decision(&run, &texts);
    answer["step"] = json!(step);
    answer["sha256"] = json!(sha256);
    answer["accepted"] = json!(missing.is_empty());
    answer["missing"] = json!(missing);
    Ok(answer)
}

fn triage_gaps(check: &CheckTriage) -> Vec<Missing> {
    let mut gaps = Gaps::new(Context {
        change: &check.change,
        current: &check.texts.base,
    });
    check.triage.check("triage", &mut gaps);
    gaps.into_list()
}
