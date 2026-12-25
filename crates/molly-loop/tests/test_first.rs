//! The failing tests come first, the fix turns them, and each record says what it lacks.

mod support;

use molly_loop::change::{Arrival, ChangeRecord, Source};
use molly_loop::facilitator::{Action, Reason};
use molly_loop::step::Step;
use molly_loop::steps::Removed;
use serde_json::{Value, json};
use support::{Example, example, person};

/// The example up to this step, with one value of its record changed.
fn with(step: Step, pointer: &str, value: Value) -> Example {
    example().until(step).set(step, pointer, value)
}

fn assert_refused(run: &Example, step: Step, fields: &[&str]) {
    let fields = fields.iter().map(|field| (*field).to_owned()).collect();
    assert_eq!(run.refused(), (step, fields));
}

fn assert_goes_to(run: &Example, step: Step) {
    let reason = Reason::InOrder;
    assert_eq!(run.next(), Action::Run { step, reason });
}

fn runs(passed: u32, failed: u32) -> Value {
    json!({"passed": passed, "failed": failed})
}

fn absence(control_found: bool, call: &str) -> Value {
    json!({
        "behavior": "an agent cancels a queued task and reads cancelled: true",
        "commit": "e35ce5a7a047287522e1e9b5f8183a76360fe64a",
        "searches": [{"kind": "text", "tool": "rg", "query": "cancel", "scope": "src",
            "results": 0, "control": {"looked_for": "StartSavedTask", "found": control_found}}],
        "call": call
    })
}

#[test]
fn a_control_that_does_not_always_pass_shows_nothing() {
    for control in [runs(9, 1), runs(0, 0)] {
        let run = with(Step::Evidence, "/control", control);
        assert_refused(&run, Step::Evidence, &["control"]);
    }
}

#[test]
fn a_flaky_reproduction_counts_and_one_that_never_failed_does_not() {
    let flaky = with(Step::Evidence, "/reproduction/runs", runs(7, 3));
    assert_goes_to(&flaky, Step::Statement);
    let passing = with(Step::Evidence, "/reproduction/runs", runs(10, 0));
    assert_refused(&passing, Step::Evidence, &["reproduction.runs"]);
}

#[test]
fn missing_functionality_needs_a_record_that_shows_the_absence() {
    let case = |shown: Value| {
        with(Step::Evidence, "/absence", shown).set(
            Step::Hypothesis,
            "/absence",
            absence(true, "missing_behavior"),
        )
    };
    assert_goes_to(&case(absence(true, "missing_behavior")), Step::Statement);
    for shown in [
        Value::Null,
        absence(false, "missing_behavior"),
        absence(true, "bootstrap_error"),
        absence(true, "worked"),
    ] {
        let (step, missing) = case(shown.clone()).refused();
        assert_eq!(step, Step::Evidence);
        assert!(
            missing.iter().all(|m| m == "absence"),
            "{shown}: {missing:?}"
        );
    }
}

#[test]
fn a_test_that_fails_for_another_reason_than_stated_is_refused() {
    let other = json!("Class QueueTask not found.");
    let run = with(Step::Evidence, "/reproduction/output", other.clone());
    assert_refused(&run, Step::Evidence, &["reproduction.output"]);
    let run = with(Step::Inventory, "/items/0/test/output", other);
    assert_refused(&run, Step::Inventory, &["items[mcp-start].test.output"]);
}

#[test]
fn every_story_has_exactly_one_item_and_every_item_a_story() {
    let mut run = example().until(Step::Inventory);
    let items = run.record(Step::Inventory)["items"].clone();
    let (first, second) = (&items[0], &items[1]);
    let run = with(Step::Inventory, "/items", json!([first]));
    assert_refused(&run, Step::Inventory, &["items[terminal-queue]"]);
    let run = with(Step::Inventory, "/items", json!([first, second, first]));
    assert_refused(&run, Step::Inventory, &["items[mcp-start]"]);
    let mut unknown = first.clone();
    unknown["story"] = json!("web-start");
    let run = with(Step::Inventory, "/items", json!([first, second, unknown]));
    assert_refused(&run, Step::Inventory, &["items[web-start]"]);
}

#[test]
fn a_story_on_a_screen_needs_a_screenshot() {
    let on_screen = |kind: &str| {
        with(
            Step::Inventory,
            "/items/0/captures/0/capture/kind",
            json!(kind),
        )
        .set(Step::Statement, "/stories/0/on_screen", json!(true))
    };
    let fields = ["items[mcp-start].captures"];
    assert_refused(&on_screen("output"), Step::Inventory, &fields);
    assert_goes_to(&on_screen("screenshot"), Step::Fix);
}

#[test]
fn a_capture_that_nobody_confirmed_or_checked_is_refused() {
    for (pointer, value, field) in [
        ("confirmed_by", Value::Null, "confirmed_by"),
        (
            "capture/checked_for_secrets",
            json!(false),
            "checked_for_secrets",
        ),
    ] {
        let pointer = format!("/items/0/captures/0/{pointer}");
        let run = with(Step::Inventory, &pointer, value);
        let field = format!("items[mcp-start].captures[0].{field}");
        assert_refused(&run, Step::Inventory, &[&field]);
    }
}

#[test]
fn a_story_that_already_works_has_a_test_that_always_passes() {
    let run = with(Step::Inventory, "/items/1/test/runs", runs(9, 1));
    let fields = ["items[terminal-queue].test.runs"];
    assert_refused(&run, Step::Inventory, &fields);
}

#[test]
fn a_reproduced_problem_leaves_at_least_one_failing_story() {
    let run = example().until(Step::Inventory);
    assert_goes_to(&run, Step::Fix);
    let run = run
        .set(Step::Inventory, "/items/0/already_works", json!(true))
        .set(Step::Inventory, "/items/0/test/runs", runs(10, 0));
    assert_refused(&run, Step::Inventory, &["items"]);
}

#[test]
fn a_fix_lists_each_story_once_and_no_other() {
    for (story, runs) in [("mcp-start", runs(0, 10)), ("web-start", runs(10, 0))] {
        let mut run = example().until(Step::Fix);
        let items = run.record(Step::Fix)["items"].as_array_mut().unwrap();
        let mut extra = items[0].clone();
        extra["story"] = json!(story);
        extra["runs"] = runs;
        items.push(extra);
        assert_refused(&run, Step::Fix, &[&format!("items[{story}]")]);
    }
}

#[test]
fn a_diff_changes_exactly_the_listed_files() {
    let hidden = "diff --git a/src/Mcp/MollyTask.php b/src/Mcp/MollyTask.php\n\
        diff --git a/tests/Feature/DuplicateStartTest.php b/tests/Feature/DuplicateStartTest.php\n";
    for diff in [hidden, "+ a line without a header", ""] {
        let run = with(Step::Fix, "/diff", json!(diff));
        assert!(run.refused().1.contains(&"diff".to_owned()), "{diff}");
    }
}

#[test]
fn the_fix_runs_the_locked_tests_at_least_as_often_and_keeps_the_control() {
    for (pointer, value, field) in [
        (
            "/items/0/test_sha256",
            json!("0".repeat(64)),
            "items[mcp-start].test_sha256",
        ),
        ("/items/0/runs", runs(9, 0), "items[mcp-start].runs"),
        ("/items/0/runs", runs(10, 1), "items[mcp-start].runs"),
        ("/items/1/runs", runs(9, 1), "items[terminal-queue].runs"),
        ("/control", runs(9, 1), "control"),
    ] {
        assert_refused(&with(Step::Fix, pointer, value), Step::Fix, &[field]);
    }
    let more = with(Step::Fix, "/items/0/runs", runs(11, 0));
    assert_goes_to(&more, Step::SystemCheck);
}

#[test]
fn the_fix_runs_every_story_again() {
    let mut run = example().until(Step::Fix);
    let first = run.record(Step::Fix)["items"][0].clone();
    let run = run.set(Step::Fix, "/items", json!([first]));
    assert_refused(&run, Step::Fix, &["items[terminal-queue]"]);
}

#[test]
fn the_fix_stays_in_the_plan_and_leaves_the_locked_tests_alone() {
    let moved = |path: &str| {
        let diff = format!("diff --git a/{path} b/{path}\n");
        with(Step::Fix, "/files", json!([path])).set(Step::Fix, "/diff", json!(diff))
    };
    let run = moved("src/Mcp/Other.php");
    assert_refused(&run, Step::Fix, &["files[src/Mcp/Other.php]"]);
    let locked = "tests/Feature/DuplicateStartTest.php";
    let run = moved(locked);
    let outside = format!("files[{locked}]");
    assert_refused(&run, Step::Fix, &[&outside, "items[mcp-start].test"]);
}

#[test]
fn each_capture_from_before_has_a_checked_one_beside_it() {
    let beside = "items[mcp-start].after[second-start]";
    let run = with(Step::Fix, "/items/0/after", json!([]));
    assert_refused(&run, Step::Fix, &[beside]);
    for (key, value) in [("case", "first-start"), ("kind", "screenshot")] {
        let run = with(Step::Fix, &format!("/items/0/after/0/{key}"), json!(value));
        assert_refused(&run, Step::Fix, &[beside]);
    }
    let unchecked = "/items/0/after/0/checked_for_secrets";
    let run = with(Step::Fix, unchecked, json!(false));
    let field = "items[mcp-start].after[0].checked_for_secrets";
    assert_refused(&run, Step::Fix, &[field]);
}

#[test]
fn a_protected_removal_needs_a_persons_approval_of_exactly_that_removal() {
    let mut run = with(Step::Fix, "/removed/0/protected", json!(true));
    let removed = run.record(Step::Fix)["removed"][0].clone();
    let removed: Removed = serde_json::from_value(removed).unwrap();
    let covers = removed.sha256();
    let approved = |by: Value| {
        with(Step::Fix, "/removed/0/protected", json!(true)).set(
            Step::Fix,
            "/removed/0/approval",
            json!({"by": by, "covers": covers}),
        )
    };
    assert_goes_to(&approved(person()), Step::SystemCheck);
    let agent = approved(json!({"kind": "agent", "name": "writer"}));
    let what = json!("the whole reply");
    let changed = approved(person()).set(Step::Fix, "/removed/0/what", what);
    for refused in [run, agent, changed] {
        assert!(matches!(refused.next(), Action::AskPerson { .. }));
        assert_refused(&refused, Step::Fix, &["removed[0].approval"]);
    }
}

/// The example as a review of another person's change. Claims quote the signal by change id.
fn review() -> Example {
    let mut run = example().until(Step::Fix);
    let old: ChangeRecord = serde_json::from_value(run.run["change"].clone()).unwrap();
    let source = Source::Review;
    let arrival = Arrival {
        source,
        ..old.arrival().clone()
    };
    let new = ChangeRecord::new(arrival).unwrap();
    let entries = run.run["entries"].to_string().replace(old.id(), new.id());
    run.run["entries"] = serde_json::from_str(&entries).unwrap();
    run.run["change"] = serde_json::to_value(&new).unwrap();
    run
}

#[test]
fn a_review_of_another_persons_change_only_proposes() {
    assert_refused(&review(), Step::Fix, &["delivery"]);
    let proposal = review().set(Step::Fix, "/delivery", json!("proposal"));
    assert_goes_to(&proposal, Step::SystemCheck);
}
