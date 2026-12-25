//! What a run does next, decided from its journal: one test per decision. Nothing here
//! opens a file of the run, starts a process or asks a model. `play` performs the actions
//! in memory, with scripted replies and verdicts.

mod recorded;

use molly_run::accounting;
use molly_run::command::Command;
use molly_run::entry;
use molly_run::next::{Action, Conclusion, next};
use molly_run::plan::Plan;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

const CODE_A: &str = "```rust\nfn a() {}\n```";
const CODE_B: &str = "```rust\nfn b() {}\n```";
const CODE_C: &str = "```rust\nfn c() {}\n```";
const TALK: &str = "I fixed it, trust me.";

/// A plan with this many patches and repairs, which does not warm the model.
fn plan(patches: usize, repairs: usize) -> Plan {
    let mut plan = recorded::plan("passed", 1);
    plan.inputs = recorded::inputs("warmup: true", "warmup: false");
    for stage in &mut plan.inputs.workflow.stages {
        match stage.uses.as_str() {
            "agent.patch" => stage.max_attempts = Some(patches),
            "agent.repair" if repairs == 0 => stage.max_attempts = None,
            "agent.repair" => stage.max_attempts = Some(repairs),
            _ => {}
        }
    }
    plan
}

/// Append `body` the way the journal does.
fn append(entries: &mut Vec<Value>, epoch: u64, body: Value) {
    let entry = entry::seal(body, entries.len(), epoch, 1000, "");
    entries.push(entry);
}

/// The diff of some code, in this test.
fn diff_of(code: &str) -> String {
    if code.contains("fn same") {
        String::new()
    } else {
        format!("+{code}")
    }
}

/// How a run ended. `attempts` is the number in its summary.
struct End {
    verdict: Value,
    diff: String,
    attempts: usize,
}

fn end(plan: &Plan, entries: &[Value], conclusion: Conclusion) -> End {
    let requests = accounting::attempts(plan, entries, &conclusion);
    let summary = accounting::summary(&requests, &conclusion, 1);
    let attempts = summary["attempts"].as_u64().expect("attempts");
    End {
        verdict: conclusion.verdict,
        diff: conclusion.diff,
        attempts: usize::try_from(attempts).expect("usize"),
    }
}

/// Do what `next` says until it concludes. Attempt `n` gets the n-th reply, and the n-th
/// verification the n-th verdict. Gives the names of the actions and how the run ended.
fn play(plan: &Plan, replies: &[Value], verdicts: &[Value]) -> (Vec<String>, End) {
    let (mut entries, mut names) = (Vec::new(), Vec::new());
    let mut verdicts = verdicts.iter();
    let mut diff: Option<String> = None;
    for _ in 0..40 {
        match next(plan, &entries, diff.take().as_deref()) {
            Action::Ask { command, prompt } => {
                let Command::ModelRequest {
                    attempt,
                    stage,
                    prompt_sha256,
                    ..
                } = &command
                else {
                    panic!("{command:?} is no model request");
                };
                assert_eq!(*prompt_sha256, sha256_hex(prompt.as_bytes()));
                names.push(format!("ask {attempt} {stage}"));
                append(&mut entries, plan.epoch, entry::intent(&command));
                let reply = &replies[attempt - 1];
                append(&mut entries, plan.epoch, entry::result(&command, reply));
            }
            Action::Apply { code } => {
                names.push("apply".to_owned());
                diff = Some(diff_of(&code));
            }
            Action::Verify {
                command,
                diff: verified,
            } => {
                let Command::Verify {
                    attempt,
                    diff_sha256,
                } = &command
                else {
                    panic!("{command:?} is no verification");
                };
                assert_eq!(*diff_sha256, sha256_hex(verified.as_bytes()));
                names.push(format!("verify {attempt}"));
                let verdict = verdicts.next().expect("one more verdict");
                let result = json!({"diff": verified, "verdict": verdict});
                append(&mut entries, plan.epoch, entry::result(&command, &result));
            }
            Action::Conclude(conclusion) => return (names, end(plan, &entries, conclusion)),
            other => panic!("{other:?} after {names:?}"),
        }
    }
    panic!("the run does not end: {names:?}");
}

fn reply(text: &str) -> Value {
    json!({"response": text, "request_ms": 1})
}

fn verdict(outcome: &str) -> Value {
    json!({"outcome": outcome, "blockers": [format!("{outcome} because")]})
}

#[test]
fn code_that_passes_concludes_the_run() {
    let (names, end) = play(&plan(2, 1), &[reply(CODE_A)], &[verdict("PASS")]);
    assert_eq!(names, ["ask 1 implement", "apply", "verify 1"]);
    assert_eq!(end.verdict, verdict("PASS"));
    assert_eq!(end.attempts, 1);
    assert_eq!(end.diff, "+fn a() {}\n");
}

#[test]
fn only_a_failed_verdict_is_worth_a_repair() {
    for outcome in ["NOT_RUN", "REVIEW_REQUIRED"] {
        let (names, end) = play(&plan(2, 1), &[reply(CODE_A)], &[verdict(outcome)]);
        assert_eq!(names, ["ask 1 implement", "apply", "verify 1"], "{outcome}");
        assert_eq!(end.verdict, verdict(outcome));
        assert_eq!(end.attempts, 1);
    }
    let (names, end) = play(
        &plan(2, 1),
        &[reply(CODE_A), reply(CODE_B)],
        &[verdict("FAIL"), verdict("PASS")],
    );
    assert_eq!(
        names,
        [
            "ask 1 implement",
            "apply",
            "verify 1",
            "ask 2 repair",
            "apply",
            "verify 2"
        ]
    );
    assert_eq!(end.verdict, verdict("PASS"));
    assert_eq!(end.attempts, 2);
    assert_eq!(end.diff, "+fn b() {}\n", "the diff of the last verdict");
}

#[test]
fn the_patches_and_the_repairs_are_the_limit() {
    let replies = [reply(CODE_A), reply(CODE_B), reply(CODE_C)];
    let verdicts = [verdict("FAIL"), verdict("FAIL"), verdict("FAIL")];
    for (patches, repairs, attempts) in [(1, 0, 1), (1, 1, 2), (2, 0, 2), (2, 1, 3)] {
        let (names, end) = play(&plan(patches, repairs), &replies, &verdicts);
        let asked = names.iter().filter(|name| name.starts_with("ask")).count();
        let verified = names
            .iter()
            .filter(|name| name.starts_with("verify"))
            .count();
        assert_eq!(asked, attempts, "{patches} patches and {repairs} repairs");
        assert_eq!(
            verified, attempts,
            "verification is part of an attempt, not another attempt"
        );
        assert_eq!(end.attempts, attempts);
        assert_eq!(end.verdict, verdict("FAIL"), "nothing is added to it");
    }
}

#[test]
fn a_model_that_does_not_answer_ends_the_run() {
    let gone = json!({"error": "connection refused", "request_ms": 1});
    let (names, end) = play(&plan(2, 1), std::slice::from_ref(&gone), &[]);
    assert_eq!(names, ["ask 1 implement"]);
    assert_eq!(
        end.verdict,
        json!({"outcome": "NOT_RUN", "blockers": ["local_model_unavailable"]})
    );
    assert_eq!((end.attempts, end.diff.as_str()), (1, ""));

    let (_, end) = play(&plan(2, 1), &[reply(CODE_A), gone], &[verdict("FAIL")]);
    assert_eq!(
        end.verdict,
        json!({"outcome": "NOT_RUN", "blockers": ["local_model_unavailable"]})
    );
    assert_eq!(end.attempts, 2);
    assert_eq!(end.diff, "+fn a() {}\n", "the diff that was verified stays");
}

#[test]
fn a_reply_without_code_is_followed_by_a_repair() {
    let (names, end) = play(
        &plan(2, 1),
        &[reply(TALK), reply(CODE_A)],
        &[verdict("PASS")],
    );
    assert_eq!(
        names,
        ["ask 1 implement", "ask 2 repair", "apply", "verify 2"]
    );
    assert_eq!(end.verdict, verdict("PASS"));
    assert_eq!(end.attempts, 2);
}

#[test]
fn without_any_code_there_is_no_valid_patch() {
    let none = json!({"outcome": "NOT_RUN", "blockers": ["no_valid_patch"]});
    let talk = [reply(TALK), reply(TALK), reply(TALK)];
    for (patches, repairs, attempts) in [(1, 0, 1), (1, 1, 2)] {
        let (_, end) = play(&plan(patches, repairs), &talk, &[]);
        assert_eq!(end.verdict, none);
        assert_eq!(end.attempts, attempts);
    }
    // The third prompt would be the same as the second one.
    let (names, end) = play(&plan(2, 1), &talk, &[]);
    assert_eq!(names, ["ask 1 implement", "ask 2 repair"]);
    assert_eq!(end.verdict, none, "and not repair_no_progress");
    assert_eq!(end.attempts, 2, "a request that is not sent is no attempt");
}

#[test]
fn a_prompt_that_would_repeat_the_last_one_is_not_sent() {
    let (names, end) = play(
        &plan(4, 1),
        &[reply(CODE_A), reply(TALK), reply(TALK), reply(CODE_B)],
        &[verdict("FAIL")],
    );
    assert_eq!(
        names,
        [
            "ask 1 implement",
            "apply",
            "verify 1",
            "ask 2 repair",
            "ask 3 repair"
        ]
    );
    assert_eq!(
        end.verdict["blockers"],
        json!(["FAIL because", "repair_no_progress"])
    );
    assert_eq!(end.verdict["outcome"], "FAIL");
    assert_eq!(end.attempts, 3);
    assert_eq!(end.diff, "+fn a() {}\n");
}

#[test]
fn a_repair_that_returns_the_failed_diff_is_not_verified_again() {
    let same = [reply(CODE_A), reply(CODE_A)];
    let expected = [
        "ask 1 implement",
        "apply",
        "verify 1",
        "ask 2 repair",
        "apply",
    ];
    let (names, end) = play(&plan(2, 1), &same, &[verdict("FAIL")]);
    assert_eq!(names, expected);
    assert_eq!(
        end.verdict["blockers"],
        json!(["FAIL because", "repair_no_progress"])
    );
    assert_eq!(end.attempts, 2);
    assert_eq!(end.diff, "+fn a() {}\n");

    let (names, end) = play(&plan(2, 1), &same, &[json!({"outcome": "FAIL"})]);
    assert_eq!(names, expected);
    assert_eq!(
        end.verdict,
        json!({"outcome": "FAIL", "blockers": ["repair_no_progress"]}),
        "a verdict without blockers gets a list"
    );
}

#[test]
fn the_failed_diff_is_remembered_across_a_reply_without_code() {
    let (names, end) = play(
        &plan(2, 1),
        &[reply(CODE_A), reply(TALK), reply(CODE_A)],
        &[verdict("FAIL")],
    );
    assert_eq!(names.last().expect("action"), "apply");
    assert_eq!(
        end.verdict["blockers"],
        json!(["FAIL because", "repair_no_progress"])
    );
    assert_eq!(end.attempts, 3);
}

#[test]
fn code_that_changes_nothing_is_left_to_the_verifier() {
    let same = "```rust\nfn same() {}\n```";
    let (names, end) = play(
        &plan(2, 0),
        &[reply(same), reply(same)],
        &[
            verdict("FAIL"),
            json!({"outcome": "FAIL", "blockers": ["2"]}),
        ],
    );
    assert_eq!(
        names,
        [
            "ask 1 implement",
            "apply",
            "verify 1",
            "ask 2 repair",
            "apply",
            "verify 2"
        ],
        "two empty diffs are not a repeated patch"
    );
    assert_eq!((end.attempts, end.diff.as_str()), (2, ""));
}

/// The prompt of the first attempt, and the one of the repair after its patch failed.
fn prompts(plan: &Plan) -> [String; 2] {
    let Action::Ask { command, prompt } = next(plan, &[], None) else {
        panic!("the first action is a request");
    };
    let mut entries = Vec::new();
    append(&mut entries, 1, entry::result(&command, &reply(CODE_A)));
    let verify = Command::Verify {
        attempt: 1,
        diff_sha256: sha256_hex(b"+old"),
    };
    let result = json!({"diff": "+old", "verdict": verdict("FAIL")});
    append(&mut entries, 1, entry::result(&verify, &result));
    let Action::Ask { prompt: repair, .. } = next(plan, &entries, None) else {
        panic!("a failed verdict is followed by a request");
    };
    [prompt, repair]
}

#[test]
fn a_repair_is_told_what_went_wrong() {
    let [first, repair] = prompts(&plan(2, 1));
    assert!(!first.contains("previous attempt failed"));
    assert!(repair.contains("Blockers: [\"FAIL because\"]"), "{repair}");
    assert!(repair.contains("+old"), "{repair}");
}

/// The protected tests run on the code whether or not the model saw them. So each attempt says
/// which ones it does not show.
#[test]
fn the_model_is_told_which_protected_tests_did_not_fit() {
    let mut plan = plan(2, 1);
    for whole in prompts(&plan) {
        assert!(!whole.contains("tests/big.rs"), "{whole}");
    }
    plan.dropped = vec![json!({"path": "tests/big.rs", "reason": "too long", "tokens": 40_000})];
    for prompt in prompts(&plan) {
        assert!(prompt.contains("`tests/big.rs`"), "{prompt}");
    }
}
