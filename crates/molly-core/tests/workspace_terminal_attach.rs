//! A named terminal on a real pseudo-terminal keeps its working directory, window size and
//! output while viewers attach, detach and disappear.
//!
//! Each command prints a marker the shell computes, such as `PWD[$(pwd)]`, so the echo of the
//! typed line never matches the marker.

mod workspace_support;

use serde_json::json;
use workspace_support::{Workspace, as_pid, path, pid_alive};

#[test]
fn a_terminal_keeps_its_directory_size_and_output_across_resize_and_detach() {
    let workspace = Workspace::start("term");
    let home = workspace.dir("home");

    let started = workspace.ok(&[
        "start",
        "--name",
        "shell",
        "--kind",
        "terminal",
        "--cwd",
        path(&home),
        "--cols",
        "80",
        "--rows",
        "24",
        "--",
        "/bin/sh",
    ]);
    let session = &started["session"];
    assert_eq!(session["state"], "running");
    assert_eq!(session["kind"], "terminal");
    let pid = as_pid(&session["pid"]);
    assert_eq!(
        session["pgid"], session["pid"],
        "the shell leads its own group"
    );
    let instance = session["instance_id"].clone();

    workspace.ok(&[
        "input",
        "--name",
        "shell",
        "--data",
        "echo \"PWD[$(pwd)]\"\n",
    ]);
    workspace.wait_output("shell", &format!("PWD[{}]", home.display()));
    workspace.ok(&[
        "input",
        "--name",
        "shell",
        "--data",
        "echo \"SIZE[$(stty size)]\"\n",
    ]);
    workspace.wait_output("shell", "SIZE[24 80]");

    let resized = workspace.ok(&["resize", "--name", "shell", "--cols", "111", "--rows", "37"]);
    assert_eq!(resized["window"], json!({"cols": 111, "rows": 37}));
    workspace.ok(&[
        "input",
        "--name",
        "shell",
        "--data",
        "echo \"SIZE[$(stty size)]\"\n",
    ]);
    workspace.wait_output("shell", "SIZE[37 111]");

    // A viewer follows the output for a while, then detaches.
    let followed = workspace.ok(&["attach", "--name", "shell", "--follow-ms", "200"]);
    assert_eq!(followed["follow"]["reason"], "follow_elapsed");
    assert_eq!(followed["session"]["state"], "running");

    // A viewer that is killed while it follows does not take the session with it.
    let mut viewer = workspace.spawn_json(&["attach", "--name", "shell", "--follow-ms", "60000"]);
    let attached = workspace
        .wait_event(|event| event["event"] == "client_attached" && event["follow_ms"] == 60000);
    viewer.kill().expect("kill the viewer");
    viewer.wait().expect("reap the viewer");
    workspace.wait_event(|event| {
        event["event"] == "client_detached"
            && event["client"] == attached["client"]
            && event["reason"] == "peer_closed"
    });

    let status = workspace.status("shell");
    assert_eq!(status["state"], "running");
    assert_eq!(status["live"], true);
    assert_eq!(as_pid(&status["pid"]), pid);
    assert_eq!(status["instance_id"], instance);
    assert_eq!(status["window"], json!({"cols": 111, "rows": 37}));
    assert!(pid_alive(pid), "detaching stopped the shell");

    // The same shell still answers, in the same directory.
    workspace.ok(&[
        "input",
        "--name",
        "shell",
        "--data",
        "echo \"AGAIN[$(pwd)]\"\n",
    ]);
    workspace.wait_output("shell", &format!("AGAIN[{}]", home.display()));

    // A new viewer sees all of it, within the bound.
    let reattached = workspace.ok(&["attach", "--name", "shell", "--snapshot"]);
    let text = reattached["scrollback"]["text"].as_str().expect("text");
    for marker in [
        format!("PWD[{}]", home.display()),
        "SIZE[24 80]".to_owned(),
        "SIZE[37 111]".to_owned(),
        format!("AGAIN[{}]", home.display()),
    ] {
        assert!(text.contains(&marker), "{marker} is missing from:\n{text}");
    }
    let scrollback = &reattached["scrollback"];
    assert_eq!(scrollback["capacity_bytes"], 65536);
    assert_eq!(scrollback["dropped_bytes"], 0);
    assert!(scrollback["retained_bytes"].as_u64() <= scrollback["capacity_bytes"].as_u64());
    assert_eq!(scrollback["retained_bytes"], scrollback["total_bytes"]);

    let resizes = workspace.events("session_resized");
    assert_eq!(resizes.len(), 1);
    assert_eq!(
        (resizes[0]["cols"].clone(), resizes[0]["rows"].clone()),
        (json!(111), json!(37))
    );
    assert!(
        workspace.events("client_detached").len() >= 3,
        "every viewer's departure is journaled"
    );
}
