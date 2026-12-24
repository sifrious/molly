//! `molly_seam` and `molly_seam_read` input handling against the PHP server: Laravel validation
//! errors, the read-only guard, and the mutation operations that Rust refuses.

mod common;

use common::{Fixture, assert_parity, call, rust_lines};
use serde_json::{Value, json};

fn fixture() -> Option<Fixture> {
    match Fixture::build() {
        Ok(fixture) => Some(fixture),
        Err(reason) => {
            eprintln!("SKIPPED parity_seam_inputs: the PHP oracle is unavailable: {reason}");
            None
        }
    }
}

const UUID: &str = "0f0f0f0f-aaaa-4bbb-8ccc-0123456789ab";

/// Requests every operation, none of them valid enough to reach a mutation, so PHP refuses each
/// with a validation error that Rust must reproduce exactly.
fn invalid_requests(tool: &str) -> Vec<Value> {
    let operations = [
        "list",
        "inspect",
        "compare",
        "validate",
        "plan",
        "preview",
        "write",
        "advance",
        "status",
        "report",
        "cancel",
        "acknowledge",
        "resume",
        "graph",
        "coverage",
    ];
    let mut requests: Vec<Value> = operations
        .iter()
        .enumerate()
        .map(|(index, operation)| call(index as i64 + 1, tool, json!({"operation": operation})))
        .collect();
    let base = requests.len() as i64;
    let more = vec![
        json!({}),
        json!({"operation": "nope"}),
        json!({"operation": 5}),
        json!({"operation": ["list"]}),
        json!({"operation": "list", "workspace": "/tmp", "extra": 1}),
        json!({"operation": "list", "workspace": 5}),
        json!({"operation": "inspect", "workspace": "/tmp", "seam": "x".repeat(161)}),
        json!({"operation": "plan", "workspace": "/tmp", "seam": "a/b", "contract": "text", "plan": "nope"}),
        json!({"operation": "plan", "workspace": "/tmp", "seam": "a/b", "contract": {}, "plan": UUID, "family": ""}),
        json!({"operation": "status", "revision": "not-a-uuid"}),
        json!({"operation": "advance", "revision": UUID, "digest": "ABC", "step": "", "key": 5}),
        json!({"operation": "acknowledge", "revision": UUID, "digest": "a".repeat(64), "candidate_digest": "z", "evidence_digest": 1}),
        json!({"operation": "cancel", "revision": UUID, "actor": "robot"}),
        json!({"operation": "write", "revision": UUID, "digest": "a".repeat(63)}),
        json!({"operation": "coverage", "family": "x".repeat(101)}),
        json!({"operation": "validate", "workspace": "/tmp", "seam": "a/b", "contract": [1, 2]}),
    ];
    requests.extend(
        more.into_iter()
            .enumerate()
            .map(|(index, arguments)| call(base + index as i64 + 1, tool, arguments)),
    );
    requests
}

#[test]
fn seam_read_inputs_match_php() {
    let Some(fixture) = fixture() else { return };
    assert_parity(
        &fixture,
        "seam_read inputs",
        &invalid_requests("molly_seam_read"),
    );
}

#[test]
fn seam_inputs_match_php() {
    let Some(fixture) = fixture() else { return };
    // `list`, `coverage`, `inspect` and the other read operations need no valid workspace to fail
    // validation; the ones that pass validation are covered by the pack, run and graph suites.
    let requests: Vec<Value> = invalid_requests("molly_seam")
        .into_iter()
        .filter(|request| {
            // Without required fields every operation fails validation in both servers, except
            // `coverage`, which needs nothing and is covered by parity_seam_packs.
            request["params"]["arguments"]["operation"] != "coverage"
                || request["params"]["arguments"]
                    .as_object()
                    .is_some_and(|map| map.len() > 1)
        })
        .collect();
    assert_parity(&fixture, "seam inputs", &requests);
}

#[test]
fn seam_read_refuses_mutations_the_same_way() {
    let Some(fixture) = fixture() else { return };
    let operations = [
        "plan",
        "write",
        "advance",
        "cancel",
        "acknowledge",
        "resume",
        "other",
    ];
    let requests: Vec<Value> = operations
        .iter()
        .enumerate()
        .map(|(index, operation)| {
            call(
                index as i64 + 1,
                "molly_seam_read",
                json!({"operation": operation}),
            )
        })
        .collect();
    let lines = assert_parity(&fixture, "read-only guard", &requests);
    assert!(lines[0].contains("PLAN_STEP_NOT_ALLOWED"), "{}", lines[0]);
}

#[test]
fn valid_mutations_fail_closed_in_rust() {
    let Some(fixture) = fixture() else { return };
    let digest = "a".repeat(64);
    let requests = vec![
        call(
            1,
            "molly_seam",
            json!({"operation": "plan", "workspace": "/tmp", "seam": "a/b", "contract": {"x": 1}, "plan": UUID}),
        ),
        call(
            2,
            "molly_seam",
            json!({"operation": "write", "revision": UUID, "digest": digest}),
        ),
        call(
            3,
            "molly_seam",
            json!({"operation": "advance", "revision": UUID, "digest": digest, "step": "pre", "key": "k"}),
        ),
        call(
            4,
            "molly_seam",
            json!({"operation": "cancel", "revision": UUID}),
        ),
        call(
            5,
            "molly_seam",
            json!({"operation": "acknowledge", "revision": UUID, "digest": digest,
            "candidate_digest": digest, "evidence_digest": digest, "recipient": "agent"}),
        ),
        call(
            6,
            "molly_seam",
            json!({"operation": "resume", "revision": UUID}),
        ),
    ];
    for line in rust_lines(&fixture, &requests) {
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["result"]["isError"], true, "{line}");
        assert_eq!(
            reply["result"]["structuredContent"]["error"]["code"], "SEAM_OPERATION_UNAVAILABLE",
            "{line}"
        );
        assert_eq!(
            reply["result"]["structuredContent"]["error"]["retryable"],
            false
        );
    }
}
