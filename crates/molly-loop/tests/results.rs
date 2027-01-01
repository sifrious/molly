//! The documents of the Tarpit check and the verifier, which are not steps of the loop.
//!
//! `tests/fixtures/result-example.json` and `tests/fixtures/result-refusals.json` are shared with
//! `tests/Unit/Loop/ResultHandoffTest.php`, which checks that PHP answers the same.

use molly_loop::handoff::{
    FieldError, TarpitOutput, TarpitSeverity, VerificationOutcome, VerificationOutput, read,
};
use molly_verify::{Outcome, Request, Task, git, scratch_dir, verify};
use serde_json::{Value, json};

const EXAMPLE: &str = include_str!("fixtures/result-example.json");
const REFUSALS: &str = include_str!("fixtures/result-refusals.json");

fn example(name: &str) -> Value {
    let example: Value = serde_json::from_str(EXAMPLE).unwrap();
    example[name].clone()
}

fn errors(name: &str, document: &Value) -> Vec<FieldError> {
    match name {
        "tarpit" => read::<TarpitOutput>(document).unwrap_err(),
        _ => read::<VerificationOutput>(document).unwrap_err(),
    }
}

#[test]
fn both_examples_print_as_they_were_read() {
    let tarpit: TarpitOutput = read(&example("tarpit")).unwrap();
    assert_eq!(json!(tarpit), example("tarpit"));
    let verification: VerificationOutput = read(&example("verification")).unwrap();
    assert_eq!(json!(verification), example("verification"));
}

#[test]
fn each_shared_refusal_gives_the_listed_errors() {
    let cases: Vec<Value> = serde_json::from_str(REFUSALS).unwrap();
    for case in cases {
        let name = case["document"].as_str().unwrap();
        let mut document = example(name);
        for (pointer, value) in case["set"].as_object().unwrap() {
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            document.pointer_mut(parent).unwrap()[key] = value.clone();
        }
        assert_eq!(json!(errors(name, &document)), case["errors"], "{case}");
    }
}

#[test]
fn a_review_carries_the_severity_of_its_worst_finding() {
    let mut review = example("tarpit")["record"].clone();
    for derived in ["severity", "files"] {
        review.as_object_mut().unwrap().remove(derived);
    }
    let files = ["app/Cart.php".to_owned()];
    let severity = |review: &Value| {
        let output = TarpitOutput::from_review(review.clone(), &files).unwrap();
        assert_eq!(output.record.files, files);
        output.record.severity
    };
    assert_eq!(severity(&review), TarpitSeverity::Blocking);
    review["findings"].as_array_mut().unwrap().truncate(1);
    assert_eq!(severity(&review), TarpitSeverity::Warning);
    review["findings"] = json!([]);
    assert_eq!(severity(&review), TarpitSeverity::None);
    review["findings"] = json!([{"code": "A"}]);
    assert!(TarpitOutput::from_review(review, &files).is_err());
}

/// The verdicts of the verifier itself, so a field that it adds cannot be forgotten here.
#[test]
fn the_verifier_fills_the_document_with_each_kind_of_verdict() {
    let root = scratch_dir("result-handoff");
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("check.sh"), "test -f done.txt\n").unwrap();
    git(&repo, &["init", "-q"]).unwrap();
    git(&repo, &["add", "-A"]).unwrap();
    let who = [
        "-c",
        "user.name=Molly",
        "-c",
        "user.email=molly@example.test",
    ];
    git(&repo, &[&who[..], &["commit", "-qm", "base"]].concat()).unwrap();
    let base = git(&repo, &["rev-parse", "HEAD"])
        .unwrap()
        .trim()
        .to_owned();
    std::fs::write(repo.join("done.txt"), "done\n").unwrap();
    git(&repo, &["add", "-A"]).unwrap();
    let diff = git(&repo, &["diff", "--cached"]).unwrap();
    git(&repo, &["reset", "-q", "--hard"]).unwrap();

    for (number, (program, outcome)) in [
        ("sh", VerificationOutcome::ReviewRequired),
        ("false", VerificationOutcome::Fail),
        ("no-such-program", VerificationOutcome::NotRun),
    ]
    .into_iter()
    .enumerate()
    {
        let task: Task = serde_json::from_value(json!({
            "id": "result-handoff",
            "authorized_files": ["done.txt"],
            "protected": [],
            "verification": [{"cmd": [program, "check.sh"], "timeout_s": 20}],
        }))
        .unwrap();
        let request = Request {
            repo: &repo,
            frozen_base: &base,
            candidate_base: &base,
            diff: diff.as_bytes(),
            task: &task,
            scratch: &root.join(format!("scratch-{number}")),
            tools: &molly_verify::NO_TOOLS,
        };
        let verdict = verify(&request);
        let output = VerificationOutput::from_verdict(&verdict, &request).unwrap();
        assert_eq!(json!(output)["record"], verdict.to_json(&request));
        // A machine without a sandbox runs nothing, and that is a verdict too.
        if verdict.outcome != Outcome::NotRun {
            assert_eq!(output.record.outcome, outcome, "{verdict:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}
