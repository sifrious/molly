//! What a process does because of the processes before it: warming the model for itself,
//! and settling the requests that they lost. And the proof over recorded runs: for every
//! part of a journal, `next` names the action whose entry comes next.

mod recorded;

use molly_run::accounting::{attempts, summary};
use molly_run::command::Command;
use molly_run::next::{Action, Conclusion, next};
use molly_run::plan::Plan;
use molly_run::{entry, extract_code, view};
use molly_verify::sha256_hex;
use serde_json::{Value, json};

fn append(entries: &mut Vec<Value>, epoch: u64, body: Value) {
    let entry = entry::seal(body, entries.len(), epoch, 1000, "");
    entries.push(entry);
}

/// The first request of the run, which every process finds in the same way.
fn first_request() -> Command {
    let mut plan = recorded::plan("passed", 1);
    plan.inputs = recorded::inputs("warmup: true", "warmup: false");
    match next(&plan, &[], None) {
        Action::Ask { command, .. } => command,
        other => panic!("{other:?}"),
    }
}

fn warm() -> Value {
    json!({"phase": "warmup", "request_ms": 1})
}

#[test]
fn a_process_warms_the_model_once_before_the_first_request() {
    let plan = recorded::plan("passed", 1);
    assert_eq!(next(&plan, &[], None), Action::Warm);
    let mut entries = Vec::new();
    append(&mut entries, 1, warm());
    assert!(matches!(next(&plan, &entries, None), Action::Ask { .. }));
}

#[test]
fn a_warm_up_of_an_earlier_process_decides_nothing() {
    let second = recorded::plan("passed", 2);
    let mut failed = warm();
    failed["error"] = json!("gone");
    for earlier in [warm(), failed] {
        let mut entries = Vec::new();
        append(&mut entries, 1, earlier);
        assert_eq!(next(&second, &entries, None), Action::Warm);
    }
}

#[test]
fn the_model_is_warmed_only_when_the_first_request_is_sent() {
    let plan = recorded::plan("passed", 2);
    let mut entries = Vec::new();
    let reply = json!({"response": "```rust\nfn a() {}\n```"});
    append(&mut entries, 1, entry::result(&first_request(), &reply));
    let code = "fn a() {}\n".to_owned();
    assert_eq!(next(&plan, &entries, None), Action::Apply { code });

    let mut other = entry::result(&first_request(), &reply);
    other["inputs"]["prompt_sha256"] = json!("of another prompt");
    append(&mut entries, 1, other);
    assert_eq!(next(&plan, &entries, None), Action::Warm, "sent again");
}

fn failed_warm_up() -> (Value, Action) {
    let mut entry = warm();
    entry["error"] = json!("gone");
    let conclusion = Conclusion {
        verdict: json!({"outcome": "NOT_RUN", "blockers": ["local_model_unavailable", "warmup_failed"]}),
        diff: String::new(),
    };
    (entry, Action::Conclude(conclusion))
}

#[test]
fn a_failed_warm_up_ends_the_run_before_the_first_attempt() {
    let (entry, concluded) = failed_warm_up();
    let mut entries = Vec::new();
    append(&mut entries, 1, entry);
    assert_eq!(
        next(&recorded::plan("passed", 1), &entries, None),
        concluded
    );
}

/// A process that cannot warm the model sends nothing, but what the ones before it sent
/// still counts.
#[test]
fn lost_requests_are_settled_before_a_failed_warm_up_ends_the_run() {
    let (failed, concluded) = failed_warm_up();
    let command = first_request();
    let plan = recorded::plan("passed", 3);
    let mut entries = Vec::new();
    append(&mut entries, 1, entry::intent(&command));
    append(&mut entries, 2, entry::intent(&command));
    assert_eq!(next(&plan, &entries, None), Action::Warm, "the first thing");
    append(&mut entries, 3, failed);
    for lost_epoch in [1, 2] {
        assert_eq!(
            next(&plan, &entries, None),
            Action::Settle {
                command: command.clone(),
                lost_epoch
            }
        );
        append(&mut entries, 3, entry::interrupted(&command, lost_epoch));
    }
    assert_eq!(next(&plan, &entries, None), concluded);
}

#[test]
fn lost_requests_are_settled_one_by_one_before_the_request_is_sent_again() {
    let command = first_request();
    let mut entries = Vec::new();
    append(&mut entries, 1, entry::intent(&command));
    append(&mut entries, 2, entry::intent(&command));
    append(&mut entries, 3, warm());
    let plan = recorded::plan("passed", 3);
    for lost_epoch in [1, 2] {
        assert_eq!(
            next(&plan, &entries, None),
            Action::Settle {
                command: command.clone(),
                lost_epoch
            }
        );
        append(&mut entries, 3, entry::interrupted(&command, lost_epoch));
    }
    // Its own request is not a lost one, so the answer stays the same once that is written.
    for _ in 0..2 {
        assert!(
            matches!(next(&plan, &entries, None), Action::Ask { command: again, .. } if again == command)
        );
        append(&mut entries, 3, entry::intent(&command));
    }
}

/// The plan of a process whose prompts show `shown`. Two processes of one run can differ
/// in it: the base was frozen again, or a newer Molly words the prompt differently.
fn shows(shown: &str, epoch: u64) -> Plan {
    let mut plan = recorded::plan("passed", epoch);
    plan.inputs = recorded::inputs("warmup: true", "warmup: false");
    plan.pack[0].content = shown.to_owned();
    plan
}

/// Let a process work on the run until it concludes or has done `steps` actions. Its
/// model answers with code that names the process and the attempt, and each verdict says
/// which diff it is about. Gives the names of the actions.
fn work(
    plan: &Plan,
    entries: &mut Vec<Value>,
    outcome: &str,
    steps: usize,
) -> (Vec<String>, Option<Conclusion>) {
    let (epoch, mut names, mut applied) = (plan.epoch, Vec::new(), None::<String>);
    for _ in 0..steps {
        match next(plan, entries, applied.take().as_deref()) {
            Action::Ask { command, .. } => {
                let attempt = command.inputs()["attempt"].clone();
                names.push(format!("ask {attempt}"));
                let code = format!("```rust\nfn e{epoch}_a{attempt}() {{}}\n```");
                append(entries, epoch, entry::intent(&command));
                let reply = json!({"response": code});
                append(entries, epoch, entry::result(&command, &reply));
            }
            Action::Apply { code } => {
                names.push("apply".to_owned());
                applied = Some(format!("+{code}"));
            }
            Action::Verify { command, diff } => {
                names.push(format!("verify {}", command.inputs()["attempt"]));
                let verdict = json!({"outcome": outcome, "blockers": [], "about": diff});
                let result = json!({"diff": diff, "verdict": verdict});
                append(entries, epoch, entry::result(&command, &result));
            }
            Action::Settle {
                command,
                lost_epoch,
            } => {
                let attempt = &command.inputs()["attempt"];
                names.push(format!("settle {attempt} of {lost_epoch}"));
                append(entries, epoch, entry::interrupted(&command, lost_epoch));
            }
            Action::Conclude(conclusion) => {
                names.push("conclude".to_owned());
                return (names, Some(conclusion));
            }
            Action::Warm => panic!("this plan does not warm the model"),
        }
    }
    (names, None)
}

fn frozen(epoch: u64) -> Value {
    json!({"phase": "base_frozen", "base": format!("c{epoch}")})
}

#[test]
fn new_code_does_not_get_the_verdict_of_older_code() {
    let mut entries = Vec::new();
    work(&shows("x", 1), &mut entries, "PASS", 3);
    let second = shows("y", 2);
    let (names, _) = work(&second, &mut entries, "FAIL", 1);
    assert_eq!(names, ["ask 1"], "another prompt is another request");
    let code = "fn e2_a1() {}\n".to_owned();
    assert_eq!(next(&second, &entries, None), Action::Apply { code });
    let (names, end) = work(&second, &mut entries, "REVIEW_REQUIRED", 3);
    assert_eq!(names, ["apply", "verify 1", "conclude"]);
    let end = end.expect("concluded");
    assert_eq!(end.verdict["outcome"], "REVIEW_REQUIRED");
    assert_eq!(end.diff, "+fn e2_a1() {}\n");
}

#[test]
fn a_verdict_is_reused_only_on_the_base_that_it_is_about() {
    let mut entries = Vec::new();
    append(&mut entries, 1, frozen(1));
    work(&shows("x", 1), &mut entries, "PASS", 3);
    let before = entries.len();
    let (names, end) = work(&shows("x", 2), &mut entries, "FAIL", 9);
    assert_eq!(names, ["conclude"], "nothing is asked or verified again");
    assert_eq!(entries.len(), before);
    assert_eq!(end.expect("concluded").verdict["outcome"], "PASS");

    append(&mut entries, 3, frozen(3));
    let (names, end) = work(&shows("x", 3), &mut entries, "REVIEW_REQUIRED", 9);
    assert_eq!(names, ["apply", "verify 1", "conclude"]);
    assert_eq!(
        end.expect("concluded").verdict["outcome"],
        "REVIEW_REQUIRED"
    );
}

/// Three processes with the prompts x, y and x again. The first two die after any number
/// of actions. The third ends the run, with the verdict about the last code it was given.
#[test]
fn a_run_whose_prompt_changes_and_changes_back_concludes() {
    let deaths = (0..10).flat_map(|first| (0..10).map(move |second| (first, second)));
    for (first, second) in deaths {
        for outcome in ["PASS", "FAIL"] {
            let mut entries = Vec::new();
            work(&shows("x", 1), &mut entries, outcome, first);
            work(&shows("y", 2), &mut entries, outcome, second);
            let (names, end) = work(&shows("x", 3), &mut entries, outcome, 10);
            let label = format!("{outcome}, dead after {first} and {second}: {names:?}");
            let end = end.unwrap_or_else(|| panic!("the run does not end, {label}"));
            let last = entries
                .iter()
                .rev()
                .find(|entry| entry["phase"] == "result" && entry["command"] == "model_request");
            let reply = last.expect("a reply")["result"]["response"].as_str();
            let code = extract_code(reply.expect("text")).expect("code");
            assert_eq!(end.diff, format!("+{code}"), "{label}");
            assert_eq!(end.verdict["about"], end.diff.as_str(), "{label}");
        }
    }
}

#[test]
fn a_lost_request_is_settled_although_its_prompt_was_answered_before() {
    let mut entries = Vec::new();
    work(&shows("x", 1), &mut entries, "PASS", 1);
    work(&shows("y", 2), &mut entries, "PASS", 1);
    let Action::Ask { command, .. } = next(&shows("x", 3), &entries, None) else {
        panic!("the last reply answers another prompt");
    };
    append(&mut entries, 3, entry::intent(&command));
    let last = shows("x", 4);
    let Action::Settle { lost_epoch: 3, .. } = next(&last, &entries, None) else {
        panic!("the request of epoch 3 has no reply");
    };
    append(&mut entries, 4, entry::interrupted(&command, 3));
    assert!(matches!(next(&last, &entries, None), Action::Ask { .. }));
}

/// Let a process work on the run and kill it right after it sent its last request.
fn die_asking(plan: &Plan, entries: &mut Vec<Value>, outcome: &str, steps: usize) {
    let (names, _) = work(plan, entries, outcome, steps);
    assert!(names.last().expect("action").starts_with("ask"));
    entries.pop();
}

#[test]
fn a_lost_request_is_settled_when_the_next_process_has_another_prompt() {
    let mut entries = Vec::new();
    die_asking(&shows("x", 1), &mut entries, "PASS", 1);
    let (names, _) = work(&shows("y", 2), &mut entries, "PASS", 9);
    assert_eq!(
        names,
        ["settle 1 of 1", "ask 1", "apply", "verify 1", "conclude"]
    );
}

/// The first patch failed and the repair was lost. Then the base was frozen again, and the
/// same patch passes on it, so no second attempt is looked at any more.
#[test]
fn a_lost_repair_is_settled_before_the_first_patch_is_verified_again() {
    let mut entries = Vec::new();
    append(&mut entries, 1, frozen(1));
    die_asking(&shows("x", 1), &mut entries, "FAIL", 4);
    append(&mut entries, 2, frozen(2));
    let (names, _) = work(&shows("x", 2), &mut entries, "PASS", 9);
    assert_eq!(names, ["settle 2 of 1", "apply", "verify 1", "conclude"]);
}

/// Three processes, of which the first two die after any number of actions, also in the
/// middle of a request. The base may be frozen again and the prompt may change. Every
/// request that was sent is in the accounting once.
#[test]
fn every_request_that_was_sent_is_counted_once() {
    let deaths = (0..11).flat_map(|first| (0..12).map(move |second| (first, second)));
    let prompts = [["x", "x", "x"], ["x", "y", "x"]];
    for ((first, second), shown) in
        deaths.flat_map(|death| prompts.iter().map(move |shown| (death, shown)))
    {
        for outcomes in [["FAIL", "FAIL", "PASS"], ["FAIL", "FAIL", "FAIL"]] {
            let mut entries = Vec::new();
            for (index, steps) in [first, second, 30].into_iter().enumerate() {
                let epoch = index as u64 + 1;
                append(&mut entries, epoch, frozen(epoch));
                let plan = shows(shown[index], epoch);
                let (names, _) = work(&plan, &mut entries, outcomes[index], steps);
                if epoch < 3 && names.last().is_some_and(|name| name.starts_with("ask")) {
                    entries.pop();
                }
            }
            let label = format!("{shown:?}, {outcomes:?}, dead after {first} and {second}");
            let sent =
                |entry: &&Value| entry["phase"] == "intent" && entry["command"] == "model_request";
            assert_eq!(
                attempts(&shows("x", 3), &entries).len(),
                entries.iter().filter(sent).count(),
                "{label}"
            );
            assert_eq!(view::unanswered(&entries, 4), None, "{label}");
        }
    }
}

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
                append(&mut before, later, warm());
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
        let actual = summary(&attempts(&plan, before), &end, wall_ms);
        assert_eq!(actual.to_string(), expected.to_string(), "{run}");
    }
}
