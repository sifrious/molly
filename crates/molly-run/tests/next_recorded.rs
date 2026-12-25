//! The proof over recorded runs: for every part of a journal, `next` names the action whose
//! entry comes next.

mod recorded;

use molly_run::accounting::{attempts, summary};
use molly_run::command::Command;
use molly_run::next::{Action, next};
use molly_run::plan::Plan;
use molly_run::{entry, extract_code};
use molly_verify::sha256_hex;
use serde_json::{Value, json};

/// What `entry` records about the action before it.
fn action(entry: &Value) -> String {
    let command = Command::parse(entry);
    match (entry["phase"].as_str().unwrap_or_default(), &command) {
        ("warmup", _) => "warm".to_owned(),
        ("interrupted", Some(_)) => {
            format!("settle {} of {}", entry["inputs"], entry["lost_epoch"])
        }
        (_, Some(Command::ModelRequest { .. })) => format!("ask {}", entry["inputs"]),
        (_, Some(Command::Verify { .. })) => format!("verify {}", entry["inputs"]),
        (_, Some(Command::Conclude)) => "conclude".to_owned(),
        (_, Some(other)) => format!("{} {}", other.kind(), entry["inputs"]),
        (phase, None) => phase.to_owned(),
    }
}

fn name(action: &Action) -> String {
    match action {
        Action::Warm => "warm".to_owned(),
        Action::Settle {
            command,
            lost_epoch,
        } => format!("settle {} of {lost_epoch}", command.inputs()),
        Action::Ask { command, prompt } => {
            assert_eq!(
                command.inputs()["prompt_sha256"],
                sha256_hex(prompt.as_bytes()).as_str()
            );
            format!("ask {}", command.inputs())
        }
        Action::Apply { .. } => "apply".to_owned(),
        Action::Verify { command, .. } => format!("verify {}", command.inputs()),
        Action::Conclude(_) => "conclude".to_owned(),
        Action::Baseline { command }
        | Action::Route { command }
        | Action::Delta { command, .. } => {
            format!("{} {}", command.kind(), command.inputs())
        }
    }
}

/// The code of the last reply when nothing was verified since that reply and since the base
/// was frozen, with the diff it has.
fn unverified(before: &[Value], after: &[Value]) -> Option<(String, String)> {
    let frozen = before
        .iter()
        .rposition(|entry| entry["phase"] == "base_frozen")?;
    let replied = before
        .iter()
        .rposition(|entry| entry["phase"] == "result" && entry["command"] == "model_request")?;
    let since = &before[frozen.max(replied)..];
    let verified = |entry: &Value| entry["phase"] == "result" && entry["command"] == "verify";
    if since.iter().any(verified) {
        return None;
    }
    let code = extract_code(before[replied]["result"]["response"].as_str()?)?;
    // A repair that changed nothing has no verify entry: its diff is the one before it.
    let diff = after
        .iter()
        .chain(before.iter().rev())
        .find_map(|entry| entry["result"]["diff"].as_str())?;
    Some((code, diff.to_owned()))
}

/// What `next` says for the process `epoch`, with the diff handed in after an `Apply`.
fn decided(run: &str, plan: &Plan, before: &[Value], after: &[Value]) -> Action {
    let action = next(plan, before, None);
    let Action::Apply { code } = &action else {
        return action;
    };
    let (expected, diff) = unverified(before, after).expect("a reply with code");
    assert_eq!(*code, expected, "{run}");
    next(plan, before, Some(&diff))
}

#[test]
fn every_part_of_a_recorded_journal_leads_to_its_next_entry() {
    for run in recorded::RUNS {
        let entries = recorded::journal(run);
        for (index, entry) in entries.iter().enumerate().skip(3) {
            let (before, after) = entries.split_at(index);
            let phase = entry["phase"].as_str().expect("phase");
            // A process writes these before or around its actions.
            if phase.starts_with("lease") || phase == "base_frozen" || phase == "tracker" {
                continue;
            }
            // The result of a command belongs to its intent: the prefix ends in an intent,
            // and a process that finds it there is a later one.
            if phase == "result" {
                continue;
            }
            let plan = recorded::plan(run, entry["epoch"].as_u64().expect("epoch"));
            assert_eq!(
                name(&decided(run, &plan, before, after)),
                action(entry),
                "{run}, before entry {index}"
            );
        }
    }
}

#[test]
fn a_process_that_finds_an_open_intent_settles_or_repeats_it() {
    for run in recorded::RUNS {
        let entries = recorded::journal(run);
        for (index, open) in entries.iter().enumerate() {
            if open["phase"] != "intent" {
                continue;
            }
            let (before, after) = entries.split_at(index + 1);
            let later = open["epoch"].as_u64().expect("epoch") + 1;
            let plan = recorded::plan(run, later);
            let mut before = before.to_vec();
            if open["inputs"]["attempt"] == 1 && open["command"] == "model_request" {
                assert_eq!(next(&plan, &before, None), Action::Warm, "{run}, {index}");
                let warm = json!({"phase": "warmup", "request_ms": 1});
                before.push(entry::seal(warm, before.len(), later, 1000, ""));
            }
            let expected = match open["command"].as_str().expect("command") {
                "model_request" => format!("settle {} of {}", open["inputs"], open["epoch"]),
                _ => action(open),
            };
            if run.ends_with("failed-warm-up") && open["command"] == "conclude" {
                // Its own warm-up failed, and that says nothing about a later process.
                assert_eq!(next(&plan, &before, None), Action::Warm);
                continue;
            }
            assert_eq!(
                name(&decided(run, &plan, &before, after)),
                expected,
                "{run}, after entry {index}"
            );
        }
    }
}

#[test]
fn a_recorded_run_ends_as_its_evidence_says() {
    for run in recorded::with_evidence() {
        let entries = recorded::journal(run);
        let (before, after) = entries.split_at(entries.len() - 2);
        let Action::Conclude(end) = decided(run, &recorded::last_plan(run), before, after) else {
            panic!("{run} does not end");
        };
        let expected = recorded::conclusion(run);
        assert_eq!(end.verdict["outcome"], expected.verdict["outcome"], "{run}");
        assert_eq!(
            end.verdict["blockers"], expected.verdict["blockers"],
            "{run}"
        );
        assert_eq!(end.diff, expected.diff, "{run}");
        assert_eq!(end.verdict, expected.verdict, "{run}");
    }
}

#[test]
fn a_recorded_run_ends_with_the_summary_in_its_journal() {
    for run in recorded::RUNS {
        let entries = recorded::journal(run);
        let concluding = entries
            .iter()
            .position(|entry| entry["phase"] == "intent" && entry["command"] == "conclude");
        let (before, after) = entries.split_at(concluding.expect("a conclusion"));
        let plan = recorded::plan(run, after[0]["epoch"].as_u64().expect("epoch"));
        let Action::Conclude(end) = decided(run, &plan, before, after) else {
            panic!("{run} does not end");
        };
        let expected = &after[1]["result"];
        let wall_ms = expected["wall_ms"].as_u64().expect("wall_ms");
        let actual = summary(&attempts(&plan, before, &end), &end, wall_ms);
        assert_eq!(actual.to_string(), expected.to_string(), "{run}");
    }
}
