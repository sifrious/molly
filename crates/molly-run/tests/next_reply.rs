//! What a run does with a reply for a file that is not Rust, and with the mark of a file in it.

mod recorded;

use molly_run::entry;
use molly_run::next::{Action, next};
use molly_run::plan::Plan;
use serde_json::{Value, json};

/// The plan of a run that writes `file` whole (`"bounded_edit": false`), which does not warm
/// the model.
fn plan(file: &str) -> Plan {
    let mut plan = recorded::plan("passed", 1);
    plan.inputs = recorded::inputs("warmup: true", "warmup: false");
    plan.inputs.task.bounded_edit = molly_run::EditMode::WholeFile;
    plan.inputs.task.authorized_files = vec![file.to_owned()];
    plan.pack[0].path = file.to_owned();
    plan
}

/// What the run does after this reply to the first request, and the prompt of that request.
fn after(plan: &Plan, response: &str) -> (Action, String) {
    after_result(plan, &json!({"response": response, "request_ms": 3}))
}

/// What the run does after this result of the first request, and the prompt of that request.
fn after_result(plan: &Plan, result: &Value) -> (Action, String) {
    let Action::Ask { command, prompt } = next(plan, &[], None) else {
        panic!("no first request");
    };
    let bodies = [entry::intent(&command), entry::result(&command, result)];
    let entries: Vec<Value> = bodies
        .into_iter()
        .enumerate()
        .map(|(seq, body)| entry::seal(body, seq, 1, 1000, ""))
        .collect();
    (next(plan, &entries, None), prompt)
}

#[test]
fn a_repair_asks_for_the_language_of_the_first_request() {
    for (file, language) in [("src/lib.rs", "rust"), ("src/Calc.php", "php")] {
        let (action, first) = after(&plan(file), "I fixed it, trust me.");
        let Action::Ask { prompt, .. } = action else {
            panic!("{action:?} is no request");
        };
        let missing = format!("Your reply had no ```{language} code block.\n");
        assert!(prompt.contains(&missing), "{prompt}");
        assert!(!first.contains(&missing), "{first}");
        for text in [first, prompt] {
            assert!(
                text.contains(&format!(" single ```{language} code block ")),
                "{text}"
            );
        }
    }
}

#[test]
fn the_mark_of_a_file_is_not_written() {
    let reply = "```php\n<?php\n\nfunction a() {}\n\n</file>\n```";
    let (action, _) = after(&plan("src/Calc.php"), reply);
    let code = "<?php\n\nfunction a() {}\n".to_owned();
    assert_eq!(action, Action::Apply { code });
}

/// By default the reply is exact edits in a JSON block, whatever the language of the file. The
/// block reaches the apply step as it is: the mark of a file is not cut from JSON.
#[test]
fn a_task_asks_for_exact_edits_by_default_and_a_repair_asks_again() {
    for file in ["src/lib.rs", "src/Calc.php"] {
        let mut plan = plan(file);
        plan.inputs.task.bounded_edit = molly_run::EditMode::Exact;
        let (action, first) = after(&plan, "I fixed it, trust me.");
        let Action::Ask { prompt, .. } = action else {
            panic!("{action:?} is no request");
        };
        assert!(
            prompt.contains("Your reply had no ```json code block.\n"),
            "{prompt}"
        );
        for text in [&first, &prompt] {
            assert!(text.contains("\"edits\": [{\"path\""), "{text}");
            assert!(
                text.contains("Never return the whole of a file that exists."),
                "{text}"
            );
            assert!(!text.contains("complete new contents of `"), "{text}");
        }
        let edits =
            "{\"edits\": [{\"path\": \"a\", \"find\": \"b\", \"replace\": \"c\"}]}\n</file>\n";
        let (action, _) = after(&plan, &format!("```json\n{edits}```"));
        assert_eq!(
            action,
            Action::Apply {
                code: edits.to_owned()
            }
        );
    }
}

/// An answer that stayed cut off at its token limit ends the run with a blocker of its own.
/// Its text is not applied, also when the code block in it is complete, and no repair is asked.
#[test]
fn an_answer_that_stayed_cut_off_ends_the_run_with_its_own_blocker() {
    let plan = plan("src/Calc.php");
    let code = "```php\n<?php\n\nfunction a() {}\n```";
    for response in [code, "```php\n<?php\n\nfunction a(", ""] {
        let cut = json!({
            "response": response, "thinking": "First the function.", "request_ms": 3,
            "done_reason": "length", "num_predict": -1, "output_truncated": true,
        });
        let (action, _) = after_result(&plan, &cut);
        let Action::Conclude(conclusion) = action else {
            panic!("{action:?} does not end the run");
        };
        assert_eq!(
            conclusion.verdict,
            json!({"outcome": "NOT_RUN", "blockers": ["model_output_truncated"]}),
            "{response}"
        );
        assert_eq!(molly_run::next::OUTPUT_TRUNCATED, "model_output_truncated");
    }
}

/// A complete answer that came after cut ones is used as any answer is. The cut ones and the
/// thinking that the reply keeps change nothing.
#[test]
fn a_complete_answer_after_a_cut_one_is_applied() {
    let plan = plan("src/Calc.php");
    let whole = json!({
        "response": "```php\n<?php\n\nfunction a() {}\n```", "thinking": "Now all of it.",
        "request_ms": 3, "done_reason": "stop", "num_predict": 8192,
        "cut_replies": [{
            "response": "```php\n<?php\n\nfunc", "thinking": "First", "request_ms": 2,
            "done_reason": "length", "num_predict": 4096,
        }],
    });
    let (action, _) = after_result(&plan, &whole);
    let code = "<?php\n\nfunction a() {}\n".to_owned();
    assert_eq!(action, Action::Apply { code });
}

fn bounded(source: &str) -> Plan {
    let mut plan = plan("src/lib.rs");
    plan.pack[0].content = source.into();
    plan.inputs.task.bounded_edit = molly_run::EditMode::Pinned(Box::new(molly_run::BoundedEdit {
        source_sha256: molly_verify::sha256_hex(source.as_bytes()),
        first_line: 2,
        last_line: 2,
        max_output_tokens: None,
        writer_context: None,
    }));
    plan
}

fn edit(path: &str, find: &str, replace: &str) -> String {
    json!({"schema_version":"molly.tier_zero.v1","edits":[{"path":path,"find":find,"replace":replace}]}).to_string()
}

#[test]
fn bounded_reply_changes_only_the_pinned_excerpt_and_uses_the_existing_apply_action() {
    let plan = bounded("PRIVATE BEFORE\r\nfn old() {}\r\nPRIVATE AFTER\r\n");
    let (action, prompt) = after(&plan, &edit("src/lib.rs", "old", "new"));
    assert!(prompt.contains("fn old() {}"));
    assert!(prompt.contains("molly.tier_zero.v1"));
    assert!(!prompt.contains("PRIVATE"));
    assert_eq!(
        action,
        Action::Apply {
            code: "PRIVATE BEFORE\r\nfn new() {}\r\nPRIVATE AFTER\r\n".into()
        }
    );
}

#[test]
fn bounded_reply_refuses_scope_duplicate_noop_and_malformed_controls() {
    let normal = bounded("outside\nfn old() {}\nafter\n");
    let duplicate = bounded("outside\nbanana\nafter\n");
    for (plan, reply) in [
        (&normal, edit("src/other.rs", "old", "new")),
        (&normal, edit("src/lib.rs", "outside", "new")),
        (&normal, edit("src/lib.rs", "old", "old")),
        (&normal, edit("src/lib.rs", "stale", "new")),
        (
            &normal,
            format!("commentary {}", edit("src/lib.rs", "old", "new")),
        ),
        (&duplicate, edit("src/lib.rs", "ana", "a")),
    ] {
        let (action, _) = after(plan, &reply);
        assert!(!matches!(action, Action::Apply { .. }), "{action:?}");
    }
}
