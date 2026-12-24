//! `molly_lesson` with a saved finding against the PHP server. The finding comes from the seam
//! graph of a saved revision, so these cases also exercise `graph` for rejected snapshots,
//! unknown revisions and other workspaces. Every response line must be byte-identical.

mod common;

use common::revisions::{
    Attempt, Scenario, add_attempt, add_report, db, finding, plan_scenarios, sha, structured,
    write_tests,
};
use common::{Fixture, assert_parity, call};
use rusqlite::params;
use serde_json::{Value, json};

fn fixture() -> Option<Fixture> {
    match Fixture::build() {
        Ok(fixture) => Some(fixture),
        Err(reason) => {
            eprintln!("SKIPPED parity_lesson_findings: the PHP oracle is unavailable: {reason}");
            None
        }
    }
}

fn lesson(id: i64, scenario: &Scenario, key: &str) -> Value {
    call(
        id,
        "molly_lesson",
        json!({"revision": scenario.id, "finding": key, "workspace": scenario.workspace}),
    )
}

#[test]
fn findings_of_saved_revisions_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(&fixture, &["lessons", "rejected_lessons", "unwritten"]);
    let (lessons, rest) = scenarios.split_first_mut().unwrap();
    let (rejected, rest) = rest.split_first_mut().unwrap();
    let unwritten = &rest[0];
    write_tests(&fixture, std::slice::from_mut(lessons));
    write_tests(&fixture, std::slice::from_mut(rejected));
    let scoped = "routes/web.php";
    add_attempt(&fixture, lessons, Attempt::pass("harness"));
    // Seven findings, one for each Tarpit check, then findings the graph rejects or cannot code.
    let codes = ["A", "B", "C", "D", "E", "F", "G"];
    let mut findings: Vec<Value> = codes
        .iter()
        .enumerate()
        .map(|(index, code)| finding(json!(code), json!(scoped), json!(index + 1)))
        .collect();
    findings.push(finding(json!("A"), json!("app/Elsewhere.php"), json!(3)));
    findings.push(finding(json!("B"), json!(scoped), json!(0)));
    findings.push(finding(json!("Z"), json!(scoped), json!(2)));
    findings.push(finding(Value::Null, json!(scoped), json!(2)));
    findings.push(json!("text"));
    let run = add_report(
        &fixture,
        lessons,
        "completed",
        &json!({"review": {"checks": {"A": {"status": "findings", "evidence": "e"}}, "findings": findings}}),
    );
    let named = add_report(
        &fixture,
        lessons,
        "completed",
        &json!({"review": {"findings": {"first": finding(json!("C"), json!(scoped), json!(5)), "7": finding(json!("D"), json!(scoped), json!(1))}}}),
    );
    let rejected_run = add_report(
        &fixture,
        rejected,
        "completed",
        &json!({"review": {"findings": [finding(json!("E"), json!(scoped), json!(2))]}}),
    );
    db(&fixture)
        .execute(
            "update molly_seam_revisions set digest = ?1 where id = ?2",
            params![sha(b"other"), rejected.id],
        )
        .unwrap();
    let mut requests = Vec::new();
    let id = 1;
    let mut add = |request: Value| requests.push(request);
    for position in 0..12 {
        add(lesson(id, lessons, &format!("{run}:{position}")));
    }
    add(lesson(id, lessons, &format!("{named}:first")));
    add(lesson(id, lessons, &format!("{named}:7")));
    add(lesson(id, lessons, &format!("{named}:missing")));
    add(lesson(id, lessons, "no-such-finding"));
    add(lesson(id, lessons, ""));
    add(lesson(id, rejected, &format!("{rejected_run}:0")));
    add(lesson(id, rejected, "no-such-finding"));
    add(lesson(id, unwritten, "no-such-finding"));
    // A revision that was never saved, then an invalid one.
    add(call(
        id,
        "molly_lesson",
        json!({"revision": "0f0f0f0f-aaaa-4bbb-8ccc-0123456789ab", "finding": "k", "workspace": lessons.workspace}),
    ));
    // Another workspace than the revision's, one that does not exist, and a subject mixed in.
    add(call(
        id,
        "molly_lesson",
        json!({"revision": lessons.id, "finding": format!("{run}:0"), "workspace": fixture.base}),
    ));
    add(call(
        id,
        "molly_lesson",
        json!({"revision": lessons.id, "finding": format!("{run}:0"), "workspace": fixture.root.join("missing")}),
    ));
    add(call(
        id,
        "molly_lesson",
        json!({"revision": lessons.id, "finding": format!("{run}:0"), "workspace": lessons.workspace, "subject": "A"}),
    ));
    for (index, request) in requests.iter_mut().enumerate() {
        request["id"] = json!(index + 1);
    }
    let lines = assert_parity(&fixture, "lesson findings", &requests);
    let text = |index: usize| -> Value {
        let response: Value = serde_json::from_str(&lines[index]).unwrap();
        response["result"]["structuredContent"]["finding"].clone()
    };
    let accepted = text(0);
    assert_eq!(accepted["code"], "A");
    assert_eq!(accepted["reference"], "accepted");
    assert_eq!(accepted["seam"], "MME-6433");
    assert_eq!(text(7)["reference"], "rejected");
    assert_eq!(text(7)["reason"], "path_outside_revision_scope");
    assert!(lines[9].contains("FINDING_CODE_INVALID"), "{}", lines[9]);
    assert!(lines[10].contains("FINDING_CODE_INVALID"), "{}", lines[10]);
    assert!(lines[11].contains("FINDING_CODE_INVALID"), "{}", lines[11]);
    assert!(lines[14].contains("FINDING_UNKNOWN"), "{}", lines[14]);
    let rejected_snapshot = text(17);
    assert_eq!(rejected_snapshot["snapshot"], "rejected");
    assert_eq!(rejected_snapshot["reason"], "revision_files_unknown");
    assert_eq!(rejected_snapshot["seam"], Value::Null);
    assert!(lines[20].contains("REVISION_UNKNOWN"), "{}", lines[20]);
    assert!(lines[21].contains("WORKSPACE_MISMATCH"), "{}", lines[21]);
    assert!(lines[22].contains("WORKSPACE_INVALID"), "{}", lines[22]);
    let _ = structured(&lines[0]);
}
