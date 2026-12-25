//! `molly-loop`: the records and the facilitator for a caller that is not written in Rust.
//!
//! Every command reads one JSON document from standard input and prints one. The exit code is
//! 0 for an answer, 1 for a document that was refused and 2 for a usage error.

use molly_loop::change::{Arrival, ChangeRecord, Provenance};
use molly_loop::claim::Context;
use molly_loop::entry::Entry;
use molly_loop::facilitator::{Texts, may_act, next};
use molly_loop::gaps::Gaps;
use molly_loop::run::Run;
use molly_loop::steps::{FollowUp, Limits, Monitor, Record};
use molly_loop::triage::Triage;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::io::Read;
use std::process::ExitCode;

const USAGE: &str = "Usage: molly-loop <command> < input.json

  change   an arrival                    prints its change record
  start    a change record               prints an empty run
  add      {run, entry}                  prints the run with the entry
  next     {run, texts}                  prints the next action
  triage   {change, triage, texts}       prints what the triage record lacks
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
struct Next {
    run: Run,
    #[serde(default)]
    texts: Texts,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    change: ChangeRecord,
    triage: Triage,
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

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [command] = &arguments[..] else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        return refused(&error.to_string());
    }
    match answer(command, &input) {
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Some(Err(error)) => refused(&error),
        Some(Ok(value)) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
    }
}

fn refused(error: &str) -> ExitCode {
    println!("{}", json!({"status": "refused", "error": error}));
    ExitCode::from(1)
}

fn read<T: DeserializeOwned>(input: &str) -> Result<T, String> {
    serde_json::from_str(input).map_err(|error| error.to_string())
}

fn answer(command: &str, input: &str) -> Option<Result<Value, String>> {
    Some(match command {
        "change" => read::<Arrival>(input).and_then(|arrival| {
            let record = ChangeRecord::new(arrival).map_err(|error| error.to_string())?;
            Ok(json!(record))
        }),
        "start" => read::<ChangeRecord>(input).map(|change| json!(Run::new(change))),
        "add" => read::<Add>(input).and_then(|Add { mut run, entry }| {
            run.add(entry).map_err(|error| error.to_string())?;
            Ok(json!(run))
        }),
        "next" => read::<Next>(input).map(|Next { run, texts }| {
            json!({
                "change": run.change().id(),
                "next": next(&run, &texts),
                "may_act": may_act(&run, &texts),
                "open_questions": run.open_questions(),
            })
        }),
        "triage" => read::<Check>(input).map(|check| json!({"missing": triage_gaps(&check)})),
        "digest" => read::<Record>(input).map(|record| json!({"sha256": record.sha256()})),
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

fn triage_gaps(check: &Check) -> Vec<molly_loop::gaps::Missing> {
    let mut gaps = Gaps::new(Context {
        change: &check.change,
        current: &check.texts.base,
    });
    check.triage.check("triage", &mut gaps);
    gaps.into_list()
}
