//! MME-9516: the Rust Molly MCP server against the PHP one, over the same scripted client.
//!
//! One fixture application, one request list, two servers. Every response line must be
//! byte-identical, which covers key order, `\/` escapes, `structuredContent` and error shapes.
//! The PHP side is `vendor/bin/testbench mcp:start molly`; when it cannot run here the test says
//! why and passes without comparing.

mod common;

use common::{Fixture, assert_parity, call, initialize, raw, request};
use serde_json::{Value, json};

fn fixture() -> Option<Fixture> {
    match Fixture::build() {
        Ok(fixture) => Some(fixture),
        Err(reason) => {
            eprintln!("SKIPPED php_parity_stdio: the PHP oracle is unavailable: {reason}");
            None
        }
    }
}

#[test]
fn protocol_listings_and_errors_match_php() {
    let Some(fixture) = fixture() else { return };
    let requests = vec![
        initialize(1),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        request(2, "ping", json!({})),
        request(3, "tools/list", json!({})),
        request(4, "resources/list", json!({})),
        request(5, "resources/templates/list", json!({})),
        request(6, "prompts/list", json!({})),
        request(7, "initialize", json!({"protocolVersion": "2024-11-05"})),
        request(8, "initialize", json!({"protocolVersion": "2025-03-26"})),
        request(9, "initialize", json!({})),
        request(10, "nope/method", json!({})),
        request(11, "tools/call", json!({})),
        request(12, "tools/call", json!({"name": 5})),
        request(
            16,
            "tools/call",
            json!({"name": "molly_guide", "arguments": [1]}),
        ),
        request(17, "resources/templates/list", json!({"per_page": 1})),
        request(
            18,
            "resources/templates/list",
            json!({"per_page": 1, "cursor": "eyJvZmZzZXQiOjF9"}),
        ),
        request(19, "tools/list", json!({"per_page": 0})),
        request(20, "tools/list", json!({"per_page": "2"})),
        request(21, "tools/list", json!({"cursor": 5})),
        request(22, "tools/list", json!({"cursor": "not-base64!"})),
        request(23, "tools/list", json!({"per_page": 100})),
        request(24, "resources/read", json!({})),
        request(25, "resources/read", json!({"uri": "molly://nothing"})),
        request(26, "resources/read", json!({"uri": 4})),
        request(27, "prompts/get", json!({})),
        request(28, "prompts/get", json!({"name": "other"})),
        request(29, "prompts/get", json!({"name": 3})),
        json!({"jsonrpc": "1.0", "id": 30, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": 31}),
        json!({"jsonrpc": "2.0", "id": 32, "method": "ping", "params": [1, 2]}),
        json!({"jsonrpc": "2.0", "id": null, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": 1.5, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": "abc", "method": "ping"}),
        json!({"jsonrpc": "2.0", "method": "ping"}),
        json!({"jsonrpc": "1.0", "method": "ping"}),
        json!({"jsonrpc": "2.0", "method": 5}),
        json!([1, 2]),
        json!(5),
        raw("{not json"),
        raw(""),
    ];
    let lines = assert_parity(&fixture, "protocol", &requests);
    assert!(lines.len() > 30);
}

/// The tools and methods the Rust server does not serve, which PHP does. Each fails closed.
#[test]
fn unported_tools_and_methods_fail_closed() {
    let Some(fixture) = fixture() else { return };
    let requests = vec![
        request(
            1,
            "tools/call",
            json!({"name": "molly_plan", "arguments": {}}),
        ),
        request(
            2,
            "tools/call",
            json!({"name": "molly_task", "arguments": {}}),
        ),
        request(
            3,
            "tools/call",
            json!({"name": "molly_verify", "arguments": {}}),
        ),
        request(4, "completion/complete", json!({})),
        request(5, "server/discover", json!({})),
        request(
            6,
            "ping",
            json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}}}),
        ),
    ];
    let lines = common::rust_lines(&fixture, &requests);
    let messages: Vec<String> = lines
        .iter()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["error"]["message"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(messages[0], "Tool [molly_plan] not found.");
    assert_eq!(messages[1], "Tool [molly_task] not found.");
    assert_eq!(messages[2], "Tool [molly_verify] not found.");
    assert_eq!(
        messages[3],
        "The method [completion/complete] was not found."
    );
    assert_eq!(messages[4], "The method [server/discover] was not found.");
    assert!(
        messages[5].contains("does not serve 2026-07-28 requests"),
        "{}",
        messages[5]
    );
}

#[test]
fn tools_list_serves_only_the_implemented_tools() {
    let Some(fixture) = fixture() else { return };
    let lines = common::rust_lines(&fixture, &[request(1, "tools/list", json!({}))]);
    let listed: Value = serde_json::from_str(&lines[0]).unwrap();
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "molly_guide",
            "molly_knowledge",
            "molly_connections",
            "molly_seam",
            "molly_seam_read",
            "molly_lesson"
        ]
    );
    let seam = &listed["result"]["tools"][3];
    assert_eq!(
        seam["annotations"],
        json!({"title": "Molly Seam", "destructiveHint": true})
    );
    assert!(!lines[0].contains("molly_plan"));
}

#[test]
fn guide_matches_php() {
    let Some(fixture) = fixture() else { return };
    let requests = vec![
        call(1, "molly_guide", json!({"operation": "graph"})),
        call(
            2,
            "molly_guide",
            json!({"operation": "source", "id": "mary-tarpit"}),
        ),
        call(
            3,
            "molly_guide",
            json!({"operation": "source", "id": "laravel-queues"}),
        ),
        call(
            4,
            "molly_guide",
            json!({"operation": "source", "id": "nope"}),
        ),
        call(5, "molly_guide", json!({"operation": "source"})),
        call(6, "molly_guide", json!({})),
        call(7, "molly_guide", json!({"operation": "other"})),
        call(8, "molly_guide", json!({"operation": "source", "id": 5})),
        call(
            9,
            "molly_guide",
            json!({"operation": "source", "id": "x".repeat(101)}),
        ),
        call(
            10,
            "molly_guide",
            json!({"operation": "graph", "extra": true}),
        ),
        call(11, "molly_guide", json!({"operation": ["graph"]})),
    ];
    assert_parity(&fixture, "guide", &requests);
}

#[test]
fn knowledge_matches_php() {
    let Some(fixture) = fixture() else { return };
    let long = "c".repeat(201);
    let requests = vec![
        call(1, "molly_knowledge", json!({"concept": "Queue"})),
        call(
            2,
            "molly_knowledge",
            json!({"concept": "queue", "depth": 0, "limit": 1}),
        ),
        call(
            3,
            "molly_knowledge",
            json!({"concept": "Queue", "version": "13"}),
        ),
        call(
            4,
            "molly_knowledge",
            json!({"concept": "Queue", "version": "12"}),
        ),
        call(
            5,
            "molly_knowledge",
            json!({"concept": "Window", "namespace": "nativephp", "version": "desktop-2"}),
        ),
        call(
            6,
            "molly_knowledge",
            json!({"concept": "Window", "namespace": "nativephp"}),
        ),
        call(
            7,
            "molly_knowledge",
            json!({"concept": "Window", "namespace": "nativephp", "version": "mobile-4"}),
        ),
        call(
            8,
            "molly_knowledge",
            json!({"concept": "Tarpit", "namespace": "tarpit"}),
        ),
        call(
            9,
            "molly_knowledge",
            json!({"concept": "Tarpit", "namespace": "tarpit", "version": "notes-2020-01-01"}),
        ),
        call(10, "molly_knowledge", json!({})),
        call(11, "molly_knowledge", json!({"concept": ""})),
        call(12, "molly_knowledge", json!({"concept": "   "})),
        call(13, "molly_knowledge", json!({"concept": 5})),
        call(14, "molly_knowledge", json!({"concept": long})),
        call(
            15,
            "molly_knowledge",
            json!({"concept": "Queue", "namespace": "other"}),
        ),
        call(
            16,
            "molly_knowledge",
            json!({"concept": "Queue", "version": "abc"}),
        ),
        call(
            17,
            "molly_knowledge",
            json!({"concept": "Queue", "version": "13\n"}),
        ),
        call(
            18,
            "molly_knowledge",
            json!({"concept": "Queue", "depth": 9}),
        ),
        call(
            19,
            "molly_knowledge",
            json!({"concept": "Queue", "depth": -1}),
        ),
        call(
            20,
            "molly_knowledge",
            json!({"concept": "Queue", "depth": 2.5}),
        ),
        call(
            21,
            "molly_knowledge",
            json!({"concept": "Queue", "depth": "2"}),
        ),
        call(
            22,
            "molly_knowledge",
            json!({"concept": "Queue", "depth": "x"}),
        ),
        call(
            23,
            "molly_knowledge",
            json!({"concept": "Queue", "limit": 0}),
        ),
        call(
            24,
            "molly_knowledge",
            json!({"concept": "Queue", "limit": 41}),
        ),
        call(
            25,
            "molly_knowledge",
            json!({"concept": "Queue", "limit": true}),
        ),
        call(
            26,
            "molly_knowledge",
            json!({"concept": "Queue", "relations": ["contains", "Bad", "x-y"]}),
        ),
        call(
            27,
            "molly_knowledge",
            json!({"concept": "Queue", "relations": "contains"}),
        ),
        call(
            28,
            "molly_knowledge",
            json!({"concept": "Queue", "relations": [1, "ok"]}),
        ),
        call(
            29,
            "molly_knowledge",
            json!({"concept": "Queue", "relations": (0..21).map(|n| format!("r{n}")).collect::<Vec<_>>()}),
        ),
        call(
            30,
            "molly_knowledge",
            json!({"concept": "Queue", "relations": ["calls"]}),
        ),
        call(
            31,
            "molly_knowledge",
            json!({"concept": "Queue", "depth": 9, "limit": 99, "namespace": "x", "version": "y"}),
        ),
        call(32, "molly_knowledge", json!({"concept": "Nothing"})),
    ];
    assert_parity(&fixture, "knowledge", &requests);
}

#[test]
fn knowledge_reports_a_stale_graph_like_php() {
    let Some(fixture) = fixture() else { return };
    let lock = std::fs::read(fixture.base.join("composer.lock")).unwrap();
    let hash = {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(&lock))
    };
    let manifest = json!({
        "schema_version": 1, "lock_hash": hash, "revision": "no-git",
        "units": [{
            "id": "laravel:laravel/framework", "status": "ready", "revision": "no-git",
            "lock_hash": hash, "package": "laravel/framework", "exact_version": "13.1.0",
        }],
        "packages": {"laravel/framework": "13.2.0"},
    });
    std::fs::create_dir_all(fixture.base.join(".molly/graphs")).unwrap();
    std::fs::write(
        fixture.base.join(".molly/graphs/manifest.json"),
        manifest.to_string(),
    )
    .unwrap();
    let requests = vec![call(1, "molly_knowledge", json!({"concept": "Queue"}))];
    let lines = assert_parity(&fixture, "stale", &requests);
    assert!(lines[0].contains("GRAPH_STALE"), "{}", lines[0]);

    let fresh = json!({
        "schema_version": 1, "lock_hash": hash, "revision": "no-git",
        "units": [{
            "id": "laravel:laravel/framework", "status": "ready", "revision": "no-git",
            "lock_hash": hash, "package": "laravel/framework", "exact_version": "13.2.0",
        }],
        "packages": {"laravel/framework": "13.2.0"},
    });
    std::fs::write(
        fixture.base.join(".molly/graphs/manifest.json"),
        fresh.to_string(),
    )
    .unwrap();
    let lines = assert_parity(&fixture, "fresh", &requests);
    assert!(
        lines[0].contains("\\\"status\\\":\\\"fresh\\\""),
        "{}",
        lines[0]
    );

    std::fs::write(
        fixture.base.join(".molly/graphs/manifest.json"),
        "{not json",
    )
    .unwrap();
    assert_parity(&fixture, "invalid manifest", &requests);
}

#[test]
fn connections_match_php_for_saved_links() {
    let Some(fixture) = fixture() else { return };
    let requests = vec![
        call(
            1,
            "molly_connections",
            json!({"task": "alpha", "stored": true}),
        ),
        call(
            2,
            "molly_connections",
            json!({"task": "ALPHA ", "stored": true}),
        ),
        call(
            3,
            "molly_connections",
            json!({"task": "beta", "stored": true}),
        ),
        call(
            4,
            "molly_connections",
            json!({"task": fixture.task_id.clone(), "stored": 1}),
        ),
        call(
            5,
            "molly_connections",
            json!({"task": "missing", "stored": true}),
        ),
        call(6, "molly_connections", json!({"task": "missing"})),
        call(7, "molly_connections", json!({})),
        call(8, "molly_connections", json!({"task": ""})),
        call(9, "molly_connections", json!({"task": 5})),
        call(10, "molly_connections", json!({"task": "x".repeat(101)})),
        call(
            11,
            "molly_connections",
            json!({"task": "alpha", "stored": "yes"}),
        ),
        call(
            12,
            "molly_connections",
            json!({"task": "alpha", "stored": "1"}),
        ),
    ];
    assert_parity(&fixture, "connections", &requests);
}
