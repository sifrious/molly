//! What a run does with a reply for a file that is not Rust, and with the mark of a file in it.

mod recorded;

use molly_run::entry;
use molly_run::next::{Action, next};
use molly_run::plan::Plan;
use serde_json::{Value, json};

/// The plan of a run that writes `file`, which does not warm the model.
fn plan(file: &str) -> Plan {
    let mut plan = recorded::plan("passed", 1);
    plan.inputs = recorded::inputs("warmup: true", "warmup: false");
    plan.inputs.task.authorized_files = vec![file.to_owned()];
    plan.pack[0].path = file.to_owned();
    plan
}

/// What the run does after this reply to the first request, and the prompt of that request.
fn after(plan: &Plan, response: &str) -> (Action, String) {
    let Action::Ask { command, prompt } = next(plan, &[], None) else {
        panic!("no first request");
    };
    let bodies = [
        entry::intent(&command),
        entry::result(&command, &json!({"response": response, "request_ms": 3})),
    ];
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
