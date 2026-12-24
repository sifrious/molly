//! Two workers in two worktrees run at once with separate output. Canceling one reaps its
//! process group and leaves the other to finish with all of its output.

mod workspace_support;

use std::fs;

use workspace_support::{Workspace, as_pid, group_alive, path, pid_alive, wait_dead};

const WORKER_A: &str = "echo \"A_START $(cat WHO)\"; i=0; while :; do echo \"a-tick-$i\"; i=$((i+1)); sleep 0.05; done";
/// Waits for a go file, so it is still running when the other worker is canceled.
const WORKER_B: &str = "echo \"B_START $(cat WHO)\"; while [ ! -f go ]; do sleep 0.02; done; \
                        i=0; while [ $i -lt 200 ]; do echo \"b-line-$i\"; i=$((i+1)); done; echo B_DONE";

#[test]
fn two_workers_run_side_by_side_and_one_is_canceled_without_touching_the_other() {
    let workspace = Workspace::start("par");
    let tree_a = workspace.dir("tree-a");
    let tree_b = workspace.dir("tree-b");
    fs::write(tree_a.join("WHO"), "tree-a").expect("WHO");
    fs::write(tree_b.join("WHO"), "tree-b").expect("WHO");

    let a = workspace.ok(&[
        "start",
        "--name",
        "worker-a",
        "--kind",
        "task",
        "--worktree",
        path(&tree_a),
        "--",
        "/bin/sh",
        "-c",
        WORKER_A,
    ]);
    let b = workspace.ok(&[
        "start",
        "--name",
        "worker-b",
        "--kind",
        "task",
        "--worktree",
        path(&tree_b),
        "--",
        "/bin/sh",
        "-c",
        WORKER_B,
    ]);
    let a_pid = as_pid(&a["session"]["pid"]);
    let b_pid = as_pid(&b["session"]["pid"]);
    assert_ne!(a_pid, b_pid);
    assert_eq!(
        a["session"]["cwd"],
        path(&tree_a),
        "--cwd defaults to the worktree"
    );
    assert_eq!(b["session"]["worktree"], path(&tree_b));

    workspace.wait_output("worker-a", "A_START tree-a");
    workspace.wait_output("worker-b", "B_START tree-b");
    workspace.wait_output("worker-a", "a-tick-3");

    let canceled = workspace.ok(&["cancel", "--name", "worker-a"]);
    assert_eq!(canceled["session"]["state"], "canceled");
    assert_eq!(canceled["reaped"], true);
    wait_dead(a_pid);
    assert!(!group_alive(a_pid), "worker-a's process group is empty");

    let b_status = workspace.status("worker-b");
    assert_eq!(
        b_status["state"], "running",
        "canceling worker-a left worker-b alone"
    );
    assert!(pid_alive(b_pid));

    fs::write(tree_b.join("go"), "").expect("go");
    let done = workspace.wait_state("worker-b", "exited");
    assert_eq!(done["exit_code"], 0);
    assert_eq!(done["exit_signal"], serde_json::Value::Null);
    assert_eq!(done["scrollback"]["dropped_bytes"], 0, "no output was lost");
    assert!(!group_alive(b_pid));

    let b_text = workspace.snapshot("worker-b");
    let b_lines: Vec<&str> = b_text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| line.starts_with("b-line-"))
        .collect();
    let expected: Vec<String> = (0..200).map(|i| format!("b-line-{i}")).collect();
    assert_eq!(
        b_lines, expected,
        "every line of worker-b, once and in order"
    );
    assert!(b_text.contains("B_DONE"));
    assert!(
        !b_text.contains("a-tick"),
        "worker-b's output holds nothing of worker-a"
    );
    let a_text = workspace.snapshot("worker-a");
    assert!(a_text.contains("a-tick-3") && !a_text.contains("b-line"));

    let canceled = &workspace.events("session_canceled")[0];
    assert_eq!(canceled["session"], "worker-a");
    assert_eq!(canceled["descendants_reaped"], true);
    assert_eq!(canceled["worktree_released"], true);
    let exited = &workspace.events("session_exited")[0];
    assert_eq!(exited["session"], "worker-b");
    assert_eq!(exited["exit_code"], 0);
    assert_eq!(exited["worktree_released"], true);
}
