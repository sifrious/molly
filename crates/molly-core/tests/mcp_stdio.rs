//! `molly-core mcp` over real stdio: the binary serves the Molly MCP tools as newline-delimited
//! JSON-RPC, and rejects bad options with the usage text.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn package_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn run_mcp(workspace: &std::path::Path, lines: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["mcp", "--workspace"])
        .arg(workspace)
        .arg("--package-root")
        .arg(package_root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn molly-core mcp");
    let mut stdin = child.stdin.take().unwrap();
    for line in lines {
        writeln!(stdin, "{line}").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn serves_initialize_listing_and_a_read_only_tool() {
    let workspace = std::env::temp_dir().join(format!("molly-core-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&workspace).unwrap();
    let replies = run_mcp(
        &workspace,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                   "params": {"name": "molly_guide", "arguments": {"operation": "source", "id": "mary-tarpit"}}}),
        ],
    );
    let _ = std::fs::remove_dir_all(&workspace);

    assert_eq!(replies.len(), 3, "the notification gets no reply");
    assert_eq!(
        replies[0]["result"]["serverInfo"],
        json!({"name": "Molly", "version": "1.0.0"})
    );
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    let names: Vec<&str> = replies[1]["result"]["tools"]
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
    assert_eq!(replies[2]["result"]["isError"], false);
    assert_eq!(
        replies[2]["result"]["structuredContent"]["id"],
        "mary-tarpit"
    );
}

/// `molly-core seams` and `molly_seam_read` read one implementation, so one lock file gives one
/// answer. For `12.x-dev` the command listed the packs and the tool answered with an error.
#[test]
fn seams_answers_the_same_as_the_mcp_tool_for_one_lock_file() {
    let workspace = std::env::temp_dir().join(format!("molly-core-one-{}", std::process::id()));
    std::fs::create_dir_all(&workspace).unwrap();
    let folder = workspace.to_string_lossy().into_owned();
    let seams = |args: &[&str]| -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .arg("seams")
            .args(args)
            .args(["--workspace", &folder, "--json"])
            .arg("--package-root")
            .arg(package_root())
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let pack = "laravel-framework/controllers";
    for version in [
        "12.x-dev", "v12.4.1", "12.1-dev", "v10.0.0", "dev-main", "nonsense",
    ] {
        let lock = json!({"packages": [{"name": "laravel/framework", "version": version}], "packages-dev": []});
        std::fs::write(workspace.join("composer.lock"), lock.to_string()).unwrap();
        let call = |id: u64, arguments: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "molly_seam_read", "arguments": arguments}});
        let replies = run_mcp(
            &workspace,
            &[
                call(1, json!({"operation": "list", "workspace": folder})),
                call(
                    2,
                    json!({"operation": "inspect", "workspace": folder, "seam": pack}),
                ),
                call(3, json!({"operation": "coverage"})),
            ],
        );
        let answer = |index: usize| &replies[index]["result"]["structuredContent"];
        let list = seams(&["list"]);
        assert_eq!(answer(0), &list, "{version}: list");
        assert_eq!(answer(2), &seams(&["coverage"]), "{version}: coverage");
        let shown = seams(&["show", pack]);
        if shown["error"].is_object() {
            assert_eq!(answer(1)["error"], shown["error"], "{version}: inspect");
        } else {
            assert_eq!(answer(1), &shown, "{version}: inspect");
        }
        if version == "12.x-dev" {
            assert_eq!(shown["manifest"]["seam_id"], pack, "{shown}");
        }
    }
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn rejects_unknown_options_with_usage() {
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["mcp", "--nope"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Unexpected argument \"--nope\""),
        "{stderr}"
    );
    assert!(stderr.contains("molly-core mcp"), "{stderr}");
}
