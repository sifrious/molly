//! What the workspace authority refuses: stale process records, requests without the right
//! token, unbounded scrollback, descendants left behind by a cancel, and two sessions in one
//! worktree.

mod workspace_support;

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use workspace_support::{
    BIN, Workspace, as_pid, group_alive, path, pid_alive, read_pid, wait_dead,
};

/// The id of a process that has ended and been reaped.
fn dead_pid() -> u64 {
    let mut child = Command::new("/usr/bin/true").spawn().expect("true");
    child.wait().expect("wait");
    u64::from(child.id())
}

#[test]
fn a_stale_authority_and_its_sessions_are_rejected_and_never_shown_as_live() {
    let mut workspace = Workspace::new("stale");
    let dead = dead_pid();
    assert!(!pid_alive(dead));
    fs::create_dir_all(&workspace.state).expect("state");
    fs::write(
        workspace.state.join("authority.json"),
        json!({"pid": dead, "instance_id": "seeded-authority", "started_at_ms": 1}).to_string(),
    )
    .expect("authority.json");
    let ghost = json!({
        "name": "ghost", "kind": "service", "state": "running", "instance_id": "seeded-instance",
        "pid": dead, "pgid": dead, "cwd": path(&workspace.root), "command": ["/bin/sh"],
        "cols": 80, "rows": 24, "started_at_ms": 1, "authority_instance_id": "seeded-authority",
    });
    fs::write(
        workspace.state.join("sessions.json"),
        json!({"authority_instance_id": "seeded-authority", "sessions": [ghost]}).to_string(),
    )
    .expect("sessions.json");

    // No authority runs: the record is rejected, not trusted.
    let stale = workspace.refused(&["status"], "stale_authority");
    assert!(
        stale["message"]
            .as_str()
            .expect("message")
            .contains(&dead.to_string())
    );
    let rejected = &workspace.events("stale_pid_rejected")[0];
    assert_eq!(
        (rejected["source"].clone(), rejected["pid"].clone()),
        (json!("client"), json!(dead))
    );
    assert_eq!(rejected["pid_running"], false);

    // A new authority marks the seeded session stale and keeps it that way.
    workspace.start_daemon();
    let status = workspace.ok(&["status"]);
    assert_ne!(status["authority"]["pid"], dead);
    let ghost = workspace.status("ghost");
    assert_eq!(ghost["state"], "stale");
    assert_eq!(ghost["live"], false);
    assert_eq!(ghost["pid"], dead);
    assert!(
        ghost["reason"]
            .as_str()
            .expect("reason")
            .contains("not running")
    );
    let sources: Vec<Value> = workspace
        .events("stale_pid_rejected")
        .iter()
        .map(|event| event["source"].clone())
        .collect();
    assert_eq!(
        sources,
        [
            json!("client"),
            json!("authority.json"),
            json!("sessions.json")
        ]
    );

    workspace.refused(
        &["input", "--name", "ghost", "--data", "x"],
        "session_stale",
    );
    workspace.refused(&["attach", "--name", "ghost"], "session_stale");
    workspace.refused(&["restart", "--name", "ghost"], "session_stale");
    workspace.refused(&["cancel", "--name", "ghost"], "session_stale");

    // A second authority for the same directory is refused while the first holds the lock.
    let second = Command::new(BIN)
        .args(["workspace", "daemon", "--state"])
        .arg(&workspace.state)
        .stdout(Stdio::null())
        .output()
        .expect("second daemon");
    assert_eq!(second.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&second.stderr).contains("authority_running"));

    // The name can be used again, by a new process under a new instance.
    let fresh = workspace.ok(&[
        "start",
        "--name",
        "ghost",
        "--kind",
        "task",
        "--cwd",
        path(&workspace.root),
        "--",
        "/bin/sh",
        "-c",
        "exec sleep 60",
    ]);
    assert_eq!(fresh["session"]["state"], "running");
    assert_ne!(fresh["session"]["instance_id"], "seeded-instance");
    assert_ne!(fresh["session"]["pid"], dead);
}

#[test]
fn requests_without_the_right_token_are_refused_journaled_and_never_reach_the_terminal() {
    let workspace = Workspace::start("auth");
    let mode = |name: &str| {
        fs::metadata(workspace.state.join(name))
            .expect(name)
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(
        fs::metadata(&workspace.state)
            .expect("state")
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(mode("auth.token"), 0o600);
    assert_eq!(mode("workspace.sock"), 0o600);
    let token = fs::read_to_string(workspace.state.join("auth.token")).expect("token");
    assert_eq!(token.trim().len(), 64);

    workspace.ok(&[
        "start",
        "--name",
        "s",
        "--cwd",
        path(&workspace.root),
        "--",
        "/bin/sh",
    ]);
    let bad = ["--token", "bad-token"];
    for args in [
        &["status"][..],
        &["attach", "--name", "s", "--snapshot"][..],
        &["input", "--name", "s", "--data", "echo \"LEAK$((40+2))\"\n"][..],
    ] {
        workspace.refused(&[args, &bad[..]].concat(), "unauthorized");
    }
    let human = workspace.cli(&["status", "--token", "bad-token"]);
    assert_eq!(human.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&human.stderr).starts_with("unauthorized:"));

    // A request with no token at all, and one that is not JSON.
    for request in [
        "{\"op\":\"status\"}\n",
        "{\"op\":\"input\",\"name\":\"s\",\"data\":\"echo \\\"LEAK$((40+2))\\\"\\n\"}\n",
        "hello\n",
    ] {
        let mut stream =
            UnixStream::connect(workspace.state.join("workspace.sock")).expect("connect");
        stream.write_all(request.as_bytes()).expect("write");
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).expect("read");
        let answer: Value = serde_json::from_str(&answer).expect("json");
        assert_eq!(answer["error"], "unauthorized", "{request}");
    }

    // The terminal saw none of the refused input.
    workspace.ok(&["input", "--name", "s", "--data", "echo \"OK$((40+2))\"\n"]);
    let text = workspace.wait_output("s", "OK42");
    assert!(
        !text.contains("LEAK42"),
        "refused input reached the terminal:\n{text}"
    );

    let refused = workspace.events("unauthorized_attach");
    let count = |reason: &str| {
        refused
            .iter()
            .filter(|event| event["reason"] == reason)
            .count()
    };
    assert_eq!(count("invalid"), 4);
    assert_eq!(count("missing"), 3);
    let ops: Vec<&str> = refused
        .iter()
        .filter_map(|event| event["op"].as_str())
        .collect();
    assert_eq!(
        ops,
        [
            "status", "attach", "input", "status", "status", "input", "unknown"
        ]
    );

    // The token never leaves auth.token, even when a session prints it, and secret-shaped
    // output is redacted. The command line holds only pieces of the GitHub-shaped token.
    workspace.ok(&[
        "start",
        "--name",
        "leaky",
        "--kind",
        "task",
        "--cwd",
        path(&workspace.root),
        "--",
        "/bin/sh",
        "-c",
        &format!(
            "cat s/auth.token; echo; printf 'gh%s_%s\\n' p {}; echo LEAKY_DONE",
            "A".repeat(36)
        ),
    ]);
    let leaky = workspace.wait_output("leaky", "LEAKY_DONE");
    let github = format!("ghp_{}", "A".repeat(36));
    assert!(
        !leaky.contains(token.trim()) && !leaky.contains(&github),
        "{leaky}"
    );
    assert!(
        leaky.contains("[redacted:MOLLY_WORKSPACE_TOKEN]"),
        "{leaky}"
    );
    assert!(leaky.contains("[redacted:github_token]"), "{leaky}");
    for file in ["journal.jsonl", "sessions.json", "authority.json"] {
        let text = fs::read_to_string(workspace.state.join(file)).expect(file);
        assert!(!text.contains(token.trim()), "{file} holds the token");
    }
}

#[test]
fn scrollback_is_bounded_and_keeps_the_newest_output() {
    let workspace = Workspace::start("ring");
    workspace.ok(&[
        "start", "--name", "loud", "--kind", "task", "--cwd", path(&workspace.root),
        "--max-scrollback-bytes", "2048", "--", "/bin/sh", "-c",
        "i=0; while [ $i -lt 1500 ]; do printf 'line-%05d\\n' $i; i=$((i+1)); done; printf 'NEWEST_%s\\n' END",
    ]);
    let done = workspace.wait_state("loud", "exited");
    assert_eq!(done["exit_code"], 0);
    let stats = &done["scrollback"];
    let number = |key: &str| stats[key].as_u64().expect(key);
    assert_eq!(number("capacity_bytes"), 2048);
    assert!(number("retained_bytes") <= 2048);
    assert!(number("total_bytes") > 16 * 1024, "{stats}");
    assert!(number("dropped_bytes") > 0);
    assert_eq!(
        number("retained_bytes") + number("dropped_bytes"),
        number("total_bytes")
    );

    let text = workspace.snapshot("loud");
    assert!(text.len() <= 2048);
    assert!(
        text.contains("NEWEST_END") && text.contains("line-01499"),
        "{text}"
    );
    assert!(
        !text.contains("line-00000"),
        "the oldest output was dropped"
    );
    assert!(
        text.starts_with("line-"),
        "a partly dropped first line is left out: {text}"
    );

    for size in ["100", "33554432"] {
        workspace.refused(
            &[
                "start",
                "--name",
                "huge",
                "--cwd",
                path(&workspace.root),
                "--max-scrollback-bytes",
                size,
                "--",
                "/bin/sh",
            ],
            "bad_request",
        );
    }
}

#[test]
fn cancel_and_signal_reap_the_leader_and_every_descendant() {
    let workspace = Workspace::start("reap");
    let dir = workspace.dir("nest");

    // A subshell that starts a sleeper: three levels of processes.
    workspace.ok(&[
        "start",
        "--name",
        "nested",
        "--kind",
        "task",
        "--cwd",
        path(&dir),
        "--",
        "/bin/sh",
        "-c",
        "( sleep 60 & echo $! > sleeper.pid; wait ) & echo $! > subshell.pid; echo NESTED_UP; wait",
    ]);
    workspace.wait_output("nested", "NESTED_UP");
    let leader = as_pid(&workspace.status("nested")["pid"]);
    let subshell = read_pid(&dir.join("subshell.pid"));
    let sleeper = read_pid(&dir.join("sleeper.pid"));
    assert!(pid_alive(leader) && pid_alive(subshell) && pid_alive(sleeper));

    let canceled = workspace.ok(&["cancel", "--name", "nested"]);
    assert_eq!(canceled["session"]["state"], "canceled");
    assert_eq!(canceled["reaped"], true);
    for pid in [leader, subshell, sleeper] {
        wait_dead(pid);
    }
    assert!(!group_alive(leader));
    let event = &workspace.events("session_canceled")[0];
    assert_eq!(event["descendants_reaped"], true);
    assert_eq!(event["survivors"], json!([]));

    // SIGTERM through `workspace signal` reaches the whole group.
    workspace.ok(&[
        "start",
        "--name",
        "signaled",
        "--kind",
        "task",
        "--cwd",
        path(&dir),
        "--",
        "/bin/sh",
        "-c",
        "sleep 60 & echo $! > signaled.pid; echo SIGNALED_UP; wait",
    ]);
    workspace.wait_output("signaled", "SIGNALED_UP");
    let child = read_pid(&dir.join("signaled.pid"));
    let sent = workspace.ok(&["signal", "--name", "signaled", "--signal", "TERM"]);
    assert_eq!(sent["signal"], "TERM");
    let ended = workspace.wait_state("signaled", "exited");
    assert_eq!(ended["exit_signal"], 15);
    wait_dead(child);

    // An interactive shell ignores SIGTERM and puts a background job in a group of its own.
    // The cancel escalates to SIGKILL and still finds the job through the session.
    workspace.ok(&[
        "start",
        "--name",
        "interactive",
        "--cwd",
        path(&dir),
        "--",
        "/bin/sh",
    ]);
    // The typed line holds `=$((7*6))`; only the shell's output holds `=42`.
    workspace.ok(&[
        "input",
        "--name",
        "interactive",
        "--data",
        "sleep 60 &\necho \"BG=$!=$((7*6))\"\n",
    ]);
    let text = workspace.wait_output("interactive", "=42");
    let background: u64 = text
        .split("BG=")
        .filter_map(|part| part.split('=').next()?.parse().ok())
        .next()
        .expect("background pid");
    assert!(pid_alive(background));
    let canceled = workspace.ok(&["cancel", "--name", "interactive"]);
    assert_eq!(canceled["escalated_to_kill"], true);
    assert_eq!(canceled["reaped"], true);
    wait_dead(background);
}

#[test]
fn a_worktree_admits_one_session_at_a_time() {
    let workspace = Workspace::start("lock");
    let tree_x = workspace.dir("tree-x");
    let tree_y = workspace.dir("tree-y");

    let a = workspace.ok(&[
        "start",
        "--name",
        "worker-a",
        "--kind",
        "task",
        "--worktree",
        path(&tree_x),
        "--",
        "/bin/sh",
        "-c",
        "echo A_UP; while [ ! -f done ]; do sleep 0.02; done; echo A_DONE",
    ]);
    let a_pid = as_pid(&a["session"]["pid"]);
    workspace.wait_output("worker-a", "A_UP");
    let lock_files: Vec<_> = fs::read_dir(workspace.state.join("worktree-locks"))
        .expect("worktree-locks")
        .flatten()
        .collect();
    assert_eq!(lock_files.len(), 1);

    // The same worktree, spelled another way, is still the same worktree.
    let same_tree = format!("{}/.", path(&tree_x));
    let refused = workspace.refused(
        &[
            "start",
            "--name",
            "worker-b",
            "--kind",
            "task",
            "--worktree",
            &same_tree,
            "--",
            "/bin/sh",
            "-c",
            "echo B_RAN",
        ],
        "worktree_locked",
    );
    assert!(
        refused["message"]
            .as_str()
            .expect("message")
            .contains("worker-a")
    );
    workspace.refused(&["status", "--name", "worker-b"], "session_not_found");
    let rejected = &workspace.events("worktree_lock_rejected")[0];
    assert_eq!(
        (rejected["session"].clone(), rejected["holder"].clone()),
        (json!("worker-b"), json!("worker-a"))
    );

    // Another worktree is free meanwhile, and worker-a is untouched.
    workspace.ok(&[
        "start",
        "--name",
        "worker-y",
        "--kind",
        "task",
        "--worktree",
        path(&tree_y),
        "--",
        "/bin/sh",
        "-c",
        "echo Y_DONE",
    ]);
    assert_eq!(workspace.wait_state("worker-y", "exited")["exit_code"], 0);
    let a_status = workspace.status("worker-a");
    assert_eq!(a_status["state"], "running");
    assert_eq!(as_pid(&a_status["pid"]), a_pid);
    assert!(pid_alive(a_pid));

    // Once worker-a ends, the worktree is free again.
    fs::write(tree_x.join("done"), "").expect("done");
    assert_eq!(workspace.wait_state("worker-a", "exited")["exit_code"], 0);
    assert!(workspace.snapshot("worker-a").contains("A_DONE"));
    workspace.ok(&[
        "start",
        "--name",
        "worker-c",
        "--kind",
        "task",
        "--worktree",
        path(&tree_x),
        "--",
        "/bin/sh",
        "-c",
        "echo C_DONE",
    ]);
    assert_eq!(workspace.wait_state("worker-c", "exited")["exit_code"], 0);
    assert!(workspace.snapshot("worker-c").contains("C_DONE"));
}
