//! The fix beside the other systems and the plan, and the drafts that go out about it.

mod support;

use molly_loop::facilitator::{Action, Reason};
use molly_loop::step::Step;
use molly_loop::steps::{Location, Record};
use serde_json::{Value, json};
use support::{Example, example, fields, person};

const SYSTEM: Step = Step::SystemCheck;
const PLAN: Step = Step::PlanComparison;
const DRAFTS: Step = Step::Drafts;
const PUBLISH: Step = Step::Publish;

fn runs_in_order(run: &Example, wanted: Step) -> bool {
    let reason = Reason::InOrder;
    run.next()
        == Action::Run {
            step: wanted,
            reason,
        }
}

fn agent() -> Value {
    json!({"kind": "agent", "name": "writer"})
}

fn diff(path: &str) -> String {
    format!("diff --git a/{path} b/{path}\n-a\n+b\n")
}

/// The console command clashes, the clash is fixed, and every locked test ran again.
fn clashing() -> Example {
    let mut run = example()
        .until(PLAN)
        .set(SYSTEM, "/results/0/outcome", json!("clash"));
    let cause = run.record(SYSTEM)["results"][0]["because"].clone();
    let items = run.record(Step::Fix)["items"].as_array().unwrap().clone();
    let again = |i: &Value| json!({"story": i["story"], "test_sha256": i["test_sha256"], "runs": i["runs"]});
    let rechecks: Vec<Value> = items.iter().map(again).collect();
    let clash = json!([{"system": "console command", "cause": cause, "fix": "Read the flag once.",
        "diff": diff("src/Mcp/MollyTask.php"), "files": ["src/Mcp/MollyTask.php"]}]);
    run.set(PLAN, "/clashes", clash)
        .set(PLAN, "/rechecks", json!(rechecks))
}

fn held(run: &Example) -> Vec<String> {
    let run = run.load().unwrap();
    let (Some(Record::Publish(publish)), Some(Record::Drafts(drafts))) =
        (run.record(PUBLISH), run.record(DRAFTS))
    else {
        panic!("both records are there");
    };
    let waiting = publish.held(drafts).into_iter();
    waiting.map(|draft| draft.id.clone()).collect()
}

/// The missing fields of a run that waits for a person.
fn asked(run: &Example) -> Vec<String> {
    match run.next() {
        Action::AskPerson {
            step: PUBLISH,
            missing,
            ..
        } => fields(&missing),
        other => panic!("nobody was asked: {other:?}"),
    }
}

#[test]
fn a_planned_system_that_nobody_looked_at_is_named() {
    let mut run = example().until(SYSTEM);
    let results = run.record(SYSTEM)["results"].as_array_mut().unwrap();
    results.remove(0);
    let missing = vec!["results[console command]".to_owned()];
    assert_eq!(run.refused(), (SYSTEM, missing));
}

#[test]
fn a_system_check_of_another_fix_is_refused() {
    let run = example()
        .until(SYSTEM)
        .set(SYSTEM, "/fix", json!("0".repeat(64)));
    assert_eq!(run.refused(), (SYSTEM, vec!["fix".to_owned()]));
}

#[test]
fn what_nobody_could_tell_does_not_hold() {
    let run = example()
        .until(SYSTEM)
        .set(SYSTEM, "/results/1/outcome", json!("holds"));
    assert_eq!(run.refused().1, ["results[web pages]"]);
}

#[test]
fn a_clash_needs_a_fix_and_a_fixed_one_lets_the_run_go_on() {
    assert!(runs_in_order(&clashing(), DRAFTS));
    let run = clashing().set(PLAN, "/clashes", json!([]));
    assert_eq!(
        run.refused(),
        (PLAN, vec!["clashes[console command]".to_owned()])
    );
}

#[test]
fn a_clash_fix_stays_inside_the_plan_and_leaves_locked_tests_alone() {
    let files = |path: &str| {
        let run = clashing().set(PLAN, "/clashes/0/files", json!([path]));
        run.set(PLAN, "/clashes/0/diff", json!(diff(path)))
    };
    let outside = "clashes[console command].files[src/Other.php]";
    assert_eq!(files("src/Other.php").refused().1, [outside]);
    let missing = files("tests/Feature/DuplicateStartTest.php").refused().1;
    let edited = "clashes[console command].files".to_owned();
    assert!(missing.contains(&edited), "{missing:?}");
}

#[test]
fn every_locked_test_runs_again_unchanged_and_passes_after_a_clash_fix() {
    for (pointer, value) in [
        ("/rechecks/0/story", json!("another")),
        ("/rechecks/0/test_sha256", json!("0".repeat(64))),
        ("/rechecks/0/runs", json!({"passed": 9, "failed": 1})),
        ("/rechecks/0/runs", json!({"passed": 0, "failed": 0})),
    ] {
        let run = clashing().set(PLAN, pointer, value);
        assert_eq!(run.refused().1, ["rechecks[mcp-start]"], "{pointer}");
    }
}

#[test]
fn an_unknown_system_needs_a_next_move() {
    for open in [json!([]), json!([{"system": "web pages", "next": " "}])] {
        let run = example().until(PLAN).set(PLAN, "/open", open);
        assert_eq!(run.refused(), (PLAN, vec!["open[web pages]".to_owned()]));
    }
}

#[test]
fn a_difference_from_the_plan_needs_a_reason() {
    let differs = |reason: &str| {
        let run = example()
            .until(PLAN)
            .set(PLAN, "/resolutions/0/follows", json!(false));
        run.set(PLAN, "/resolutions/0/accepted_because", json!(reason))
    };
    assert_eq!(differs(" ").refused().1, ["resolutions[0]"]);
    assert!(runs_in_order(&differs("It is shorter."), DRAFTS));
}

#[test]
fn a_draft_is_kept_where_nothing_clears_it() {
    let folder = |path: &str| json!({"kind": "folder", "path": path});
    let repo =
        |path: &str| json!({"kind": "repository", "repository": "sample/queue", "path": path});
    let url = |url: &str| json!({"kind": "url", "url": url});
    let row = |application: &str, id: &str| json!({"kind": "record", "application": application, "id": id});
    for (place, permanent) in [
        (repo("docs/template.md"), true),
        (repo("docs/tmp.md"), true),
        (repo("docs/temporary/queue.md"), true),
        (folder("~/notes/claude/queue.md"), true),
        (folder("/srv/notes/scratching.md"), true),
        (url("https://docs.example.com/queue"), true),
        (repo("tmp/queue.md"), false),
        (repo("../queue.md"), false),
        (folder("/tmp/queue.md"), false),
        (folder("/private/TMP/queue.md"), false),
        (folder("/var/folders/ab/queue.md"), false),
        (folder("~/.claude/queue.md"), false),
        (folder("/home/sample/scratchpad/queue.md"), false),
        (folder("notes/queue.md"), false),
        (row("merry", "drafts:12"), true),
        (row("merry", " "), false),
        (row("", "drafts:12"), false),
        (url("http://docs.example.com/queue"), false),
        (url("https://localhost:8000/queue"), false),
    ] {
        let location: Location = serde_json::from_value(place.clone()).unwrap();
        assert_eq!(location.is_permanent(), permanent, "{place}");
    }
}

#[test]
fn a_draft_without_a_permanent_location_or_with_a_used_id_is_refused() {
    let lost = json!({"kind": "folder", "path": "/tmp/queue.md"});
    for location in [Value::Null, lost] {
        let run = example()
            .until(DRAFTS)
            .set(DRAFTS, "/items/0/location", location);
        assert_eq!(run.refused(), (DRAFTS, vec!["items[0].location".into()]));
    }
    let run = example()
        .until(DRAFTS)
        .set(DRAFTS, "/items/1/id", json!("agents-doc"));
    assert_eq!(run.refused().1, ["items[1].id"]);
}

#[test]
fn only_a_persons_approval_of_this_text_publishes_what_others_see() {
    let mut source = example();
    let sha256 = source.record(DRAFTS)["items"][1]["sha256"].clone();
    for approval in [
        Value::Null,
        json!({"by": agent(), "covers": sha256}),
        json!({"by": person(), "covers": "0".repeat(64)}),
    ] {
        let run = example()
            .until(PUBLISH)
            .set(PUBLISH, "/items/1/approval", approval);
        assert_eq!(asked(&run), ["items[merge-request]"]);
        assert_eq!(held(&run), ["merge-request"]);
    }
    assert!(held(&example()).is_empty());
}

#[test]
fn a_documentation_page_waits_for_a_person_only_when_others_see_it() {
    let run = example()
        .until(PUBLISH)
        .set(DRAFTS, "/items/0/seen_by_others", json!(true));
    assert_eq!(held(&run), ["agents-doc"]);
    assert_eq!(asked(&run), ["items[agents-doc]"]);
}

#[test]
fn a_receipt_for_another_text_is_refused() {
    let other = json!("0".repeat(64));
    let run = example()
        .until(PUBLISH)
        .set(PUBLISH, "/items/1/receipt/sha256", other);
    let missing = vec!["items[merge-request].receipt.sha256".to_owned()];
    assert_eq!(run.refused(), (PUBLISH, missing));
}

#[test]
fn a_draft_that_a_person_declined_needs_no_receipt() {
    let mut run = example()
        .until(PUBLISH)
        .set(PUBLISH, "/items/1/receipt", Value::Null);
    assert_eq!(run.refused().1, ["items[merge-request].receipt"]);
    let declined = run.record(PUBLISH)["items"][1]["approval"].take();
    let run = run.set(PUBLISH, "/items/1/declined", declined);
    assert!(runs_in_order(&run, Step::Monitor));
}

#[test]
fn a_draft_that_a_person_publishes_themselves_has_no_receipt() {
    let handed = |by: Value, covers: Value, receipt: bool| {
        let mut run = example().until(PUBLISH);
        run.record(PUBLISH)["items"][1]["approval"] = Value::Null;
        run.record(PUBLISH)["items"][1]["handed_to"] = json!({"by": by, "covers": covers});
        if receipt {
            run
        } else {
            run.set(PUBLISH, "/items/1/receipt", Value::Null)
        }
    };
    let sha256 = example().record(DRAFTS)["items"][1]["sha256"].clone();
    let kept = handed(person(), sha256.clone(), false);
    assert!(runs_in_order(&kept, Step::Monitor));
    let by_agent = handed(agent(), sha256.clone(), false);
    assert_eq!(held(&by_agent), ["merge-request"]);
    let another_text = handed(person(), json!("0".repeat(64)), false);
    assert_eq!(held(&another_text), ["merge-request"]);
    let sent = handed(person(), sha256, true);
    assert_eq!(sent.refused().1, ["items[merge-request].receipt"]);
}

#[test]
fn a_run_without_drafts_goes_on() {
    let mut run = example().until(PLAN);
    let about = run.sha256(PLAN);
    for (step, next) in [("drafts", PUBLISH), ("publish", Step::Monitor)] {
        run = run.entry(json!({"entry": "not_needed", "from": step, "about": about, "reason": "Nothing to tell."}));
        assert!(runs_in_order(&run, next), "{step}: {:?}", run.next());
    }
}

#[test]
fn only_a_person_declines_a_draft_and_a_declined_one_did_not_go_out() {
    let draft = |field: &str| format!("items[{field}].{}", "declined");
    for (item, name) in [(0, "agents-doc"), (1, "merge-request")] {
        let declined = |by: Value, run: Example| {
            let mut run = run;
            let sha256 = run.record(DRAFTS)["items"][item]["sha256"].clone();
            run.record(PUBLISH)["items"][item]["declined"] = json!({"by": by, "covers": sha256});
            run
        };
        let unsent = || {
            let pointer = format!("/items/{item}/receipt");
            example().until(PUBLISH).set(PUBLISH, &pointer, Value::Null)
        };
        assert_eq!(asked(&declined(agent(), unsent())), [draft(name)]);
        assert!(runs_in_order(
            &declined(support::person(), unsent()),
            Step::Monitor
        ));
        let sent = declined(support::person(), example().until(PUBLISH));
        assert_eq!(sent.refused().1, [format!("items[{name}].receipt")]);
    }
}

#[test]
fn an_address_on_this_machine_is_not_permanent() {
    for url in [
        "https://127.0.0.1/x",
        "https://LOCALHOST/x",
        "https:///x",
        "https:// ",
        "http://example.com",
    ] {
        let url = url.to_owned();
        assert!(!Location::Url { url: url.clone() }.is_permanent(), "{url}");
    }
    let path = "~/notes/../../var/x".to_owned();
    assert!(!Location::Folder { path }.is_permanent());
}
