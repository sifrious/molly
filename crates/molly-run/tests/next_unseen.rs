//! What a run does when the model cannot see the file that it has to rewrite. It would leave
//! out everything that it does not know about.

mod recorded;

use molly_run::accounting;
use molly_run::command::Command;
use molly_run::entry;
use molly_run::next::{Action, Conclusion, next};
use molly_run::plan::Plan;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

/// The plan of the process with this epoch, without the file in the pack. The model of this
/// workflow is warmed first, and the budget is 4,096 tokens.
fn plan(epoch: u64, entry: Value) -> Plan {
    let mut plan = recorded::plan("passed", epoch);
    plan.pack.remove(0);
    plan.dropped = vec![entry];
    plan
}

fn too_large(path: &str) -> Value {
    json!({"path": path, "reason": "over max_context_tokens", "tokens": 12_232})
}

/// The end of a run with this blocker and no patch.
fn not_run(blocker: &str) -> Action {
    Action::Conclude(Conclusion {
        verdict: json!({"outcome": "NOT_RUN", "blockers": [blocker]}),
        diff: String::new(),
    })
}

const TOO_LARGE: &str =
    "authorized_file_not_shown: src/lib.rs (over max_context_tokens: 12232 of 4096 tokens)";

/// The request that a version without this rule sent: it did not look at `dropped` for it.
fn first_request(plan: &Plan) -> Command {
    let mut before = plan.clone();
    before.dropped.clear();
    before.inputs = recorded::inputs("warmup: true", "warmup: false");
    match next(&before, &[], None) {
        Action::Ask { command, .. } => command,
        other => panic!("{other:?} is no request"),
    }
}

/// Append `body` the way the journal does.
fn append(entries: &mut Vec<Value>, epoch: u64, body: Value) {
    let entry = entry::seal(body, entries.len(), epoch, 1000, "");
    entries.push(entry);
}

#[test]
fn a_file_that_is_not_shown_ends_the_run_before_the_model_is_loaded() {
    assert_eq!(
        next(&plan(1, too_large("src/lib.rs")), &[], None),
        not_run(TOO_LARGE)
    );
    let no_text = json!({"path": "src/lib.rs", "reason": "not valid text"});
    assert_eq!(
        next(&plan(1, no_text), &[], None),
        not_run("authorized_file_not_shown: src/lib.rs (not valid text)")
    );
}

/// `pack.rs` says why a file is not there. Whatever it says, the model does not see the file.
#[test]
fn the_reason_decides_nothing() {
    for (entry, reason) in [
        (json!({"reason": "a new reason"}), "a new reason"),
        (
            json!({"reason": "a new reason", "tokens": 7}),
            "a new reason: 7 of 5 tokens",
        ),
        (
            json!({"reason": "over max_context_tokens"}),
            "over max_context_tokens",
        ),
    ] {
        let mut entry = entry;
        entry["path"] = json!("src/lib.rs");
        let blocker = format!("authorized_file_not_shown: src/lib.rs ({reason})");
        let mut plan = plan(1, entry);
        plan.inputs.workflow.retrieval.max_context_tokens = 5;
        assert_eq!(next(&plan, &[], None), not_run(&blocker));
    }
}

/// Every authorized file is rewritable by a multi-file reply, so one that the model does not
/// see ends the run before any request. This depends on R3's multi-file apply landing first
/// (docs/rust/wave1/decisions/r6.md, decision 17): on a base where only the first authorized
/// file is rewritten, another file could be left out.
#[test]
fn another_authorized_file_that_is_not_shown_ends_the_run_too() {
    for path in [
        "src/other.rs",
        "tests/arith.rs",
        "lib.rs",
        "src/lib.rs.txt",
        "crates/a/src/lib.rs",
    ] {
        let mut plan = plan(1, too_large(path));
        plan.inputs.task.authorized_files = vec!["src/lib.rs".to_owned(), path.to_owned()];
        let blocker = format!(
            "authorized_file_not_shown: {path} (over max_context_tokens: 12232 of 4096 tokens)"
        );
        assert_eq!(next(&plan, &[], None), not_run(&blocker), "{path}");
        // A file that is not authorized and not shown ends nothing.
        plan.inputs.task.authorized_files = vec!["src/lib.rs".to_owned()];
        assert_eq!(
            next(&plan, &[], None),
            Action::Warm,
            "{path}: not authorized"
        );
    }
}

/// An earlier version asked all the same. Its reply was written without the file.
#[test]
fn a_run_that_goes_on_ends_also_when_it_has_a_reply_or_a_verdict() {
    let plan = plan(2, too_large("src/lib.rs"));
    let command = first_request(&plan);
    let mut entries = Vec::new();
    append(&mut entries, 1, entry::intent(&command));
    let reply = json!({"response": "```rust\nfn a() {}\n```", "request_ms": 1});
    append(&mut entries, 1, entry::result(&command, &reply));
    assert_eq!(next(&plan, &entries, None), not_run(TOO_LARGE));
    for outcome in ["PASS", "FAIL"] {
        let mut entries = entries.clone();
        let verify = Command::Verify {
            attempt: 1,
            diff_sha256: sha256_hex(b"+fn a() {}"),
        };
        let result = json!({"diff": "+fn a() {}", "verdict": {"outcome": outcome, "blockers": []}});
        append(&mut entries, 1, entry::result(&verify, &result));
        assert_eq!(next(&plan, &entries, None), not_run(TOO_LARGE), "{outcome}");
    }
}

/// Every request that was sent is counted, whatever the run does next.
#[test]
fn a_lost_request_is_settled_before_the_run_ends() {
    let plan = plan(2, too_large("src/lib.rs"));
    let command = first_request(&plan);
    let mut entries = Vec::new();
    append(&mut entries, 1, entry::intent(&command));
    let settle = Action::Settle {
        command: command.clone(),
        lost_epoch: 1,
    };
    assert_eq!(next(&plan, &entries, None), settle);
    append(&mut entries, 2, entry::interrupted(&command, 1));
    let action = next(&plan, &entries, None);
    assert_eq!(action, not_run(TOO_LARGE));

    let Action::Conclude(conclusion) = action else {
        unreachable!()
    };
    let requests = accounting::attempts(&plan, &entries, &conclusion);
    let summary = accounting::summary(&requests, &conclusion, 1);
    assert_eq!(summary["model_requests"], 1, "{summary}");
}

const MISSING: &str = "required_test_missing: tests/later.rs (not in the frozen base)";

/// No patch can pass a test that is not there, so the model is not asked.
#[test]
fn a_test_that_is_missing_ends_the_run_before_the_model_is_loaded() {
    let mut missing = recorded::plan("passed", 1);
    assert_eq!(next(&missing, &[], None), Action::Warm);
    missing.missing_tests = vec![MISSING.to_owned()];
    assert_eq!(next(&missing, &[], None), not_run(MISSING));

    // Every reason is said at once, so that a person does not find them one by one.
    let mut both = plan(1, too_large("src/lib.rs"));
    both.missing_tests = vec![MISSING.to_owned(), "another reason".to_owned()];
    let blockers = json!([MISSING, "another reason", TOO_LARGE]);
    let Action::Conclude(conclusion) = next(&both, &[], None) else {
        panic!("the run goes on")
    };
    assert_eq!(
        conclusion.verdict,
        json!({"outcome": "NOT_RUN", "blockers": blockers})
    );
    assert_eq!(conclusion.diff, "");
}

/// The plan of the task with these three references, and what `dropped` says.
fn with_references(dropped: &[Value]) -> Plan {
    let mut plan = recorded::plan("passed", 1);
    let references = json!([
        {"path": "src/run.rs", "lines": "10-42"},
        {"path": "src/a.rs"},
        {"path": "tests/arith.rs", "lines": "1-2"},
    ]);
    plan.inputs.task.references = serde_json::from_value(references).expect("references");
    plan.dropped = dropped.to_vec();
    plan
}

/// The second file alone is smaller than the budget. The number is what the budget has to be.
#[test]
fn a_reference_that_is_not_shown_ends_the_run_before_the_model_is_loaded() {
    let short = json!({"path": "src/run.rs", "lines": "10-42", "reason": "the file has 30 lines"});
    let over = "over max_context_tokens";
    let large = json!({"path": "src/a.rs", "reason": over, "tokens": 500, "used": 3800});
    let range = json!({"path": "tests/arith.rs", "lines": "1-2", "reason": over, "tokens": 400, "used": 3800});
    let short_says = "reference_missing: src/run.rs:10-42 (the file has 30 lines)";
    let large_says = "reference_not_shown: src/a.rs (over max_context_tokens: 4300 of 4096 tokens)";
    let range_says =
        "reference_not_shown: tests/arith.rs:1-2 (over max_context_tokens: 4200 of 4096 tokens)";
    for (entry, says) in [
        (&short, short_says),
        (&large, large_says),
        (&range, range_says),
    ] {
        let plan = with_references(std::slice::from_ref(entry));
        assert_eq!(next(&plan, &[], None), not_run(says));
    }

    let mut plan = with_references(&[too_large("src/lib.rs"), short, large, range]);
    plan.missing_tests = vec![MISSING.to_owned()];
    let Action::Conclude(conclusion) = next(&plan, &[], None) else {
        panic!("the run goes on")
    };
    assert_eq!(
        conclusion.verdict["blockers"],
        json!([MISSING, TOO_LARGE, short_says, large_says, range_says])
    );
}

/// The whole file is a test that is left out, as without the reference to some of its lines.
#[test]
fn a_file_that_is_not_shown_whole_is_no_reference_to_its_lines() {
    for path in ["tests/arith.rs", "src/run.rs", "src/b.rs"] {
        let plan = with_references(&[too_large(path)]);
        assert_eq!(next(&plan, &[], None), Action::Warm, "{path}");
    }
}
