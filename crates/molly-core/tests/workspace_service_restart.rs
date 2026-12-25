//! Supervised services: readiness, viewers that come and go, a restart that replaces the
//! process and reaps the old one with its descendants, and the dependency graph.

mod workspace_support;

use std::fs;

use workspace_support::{
    Workspace, as_pid, group_alive, parse, path, pid_alive, read_pid, wait_dead,
};

/// Starts a descendant that would outlive a careless stop, records its pid, then announces
/// readiness and waits.
const SERVICE: &str = "sleep 60 & echo $! > child.pid; echo \"SERVICE_READY $$\"; wait";

#[test]
fn a_restart_replaces_the_service_and_reaps_the_old_process_and_its_descendant() {
    let workspace = Workspace::start("svc");
    let dir = workspace.dir("svc");

    let started = workspace.ok(&[
        "start",
        "--name",
        "api",
        "--kind",
        "service",
        "--cwd",
        path(&dir),
        "--ready-pattern",
        "SERVICE_READY",
        "--ready-timeout-ms",
        "10000",
        "--",
        "/bin/sh",
        "-c",
        SERVICE,
    ]);
    let session = &started["session"];
    assert_eq!(session["state"], "ready");
    let old_pid = as_pid(&session["pid"]);
    let old_instance = session["instance_id"]
        .as_str()
        .expect("instance")
        .to_owned();
    let old_child = read_pid(&dir.join("child.pid"));
    assert!(pid_alive(old_pid) && pid_alive(old_child));

    // A viewer leaves and another comes back; the service stays ready.
    let followed = workspace.ok(&["attach", "--name", "api", "--follow-ms", "100"]);
    assert_eq!(followed["follow"]["reason"], "follow_elapsed");
    let status = workspace.status("api");
    assert_eq!(status["state"], "ready");
    assert_eq!(as_pid(&status["pid"]), old_pid);
    assert!(workspace.snapshot("api").contains("SERVICE_READY"));

    fs::remove_file(dir.join("child.pid")).expect("remove child.pid");
    let restarted = workspace.ok(&["restart", "--name", "api"]);
    let session = &restarted["session"];
    let new_pid = as_pid(&session["pid"]);
    assert_eq!(session["state"], "ready", "the new process is ready again");
    assert_ne!(new_pid, old_pid);
    assert_ne!(session["instance_id"], old_instance.as_str());
    assert_eq!(session["previous_instance_id"], old_instance.as_str());
    assert_eq!(session["restarts"], 1);
    assert_eq!(restarted["previous"]["pid"], old_pid);
    assert_eq!(restarted["previous"]["reaped"], true);

    wait_dead(old_pid);
    wait_dead(old_child);
    assert!(!group_alive(old_pid), "the old process group is empty");
    let new_child = read_pid(&dir.join("child.pid"));
    assert_ne!(new_child, old_child);
    assert!(pid_alive(new_pid) && pid_alive(new_child));

    let restart = &workspace.events("session_restarted")[0];
    assert_eq!(restart["previous"]["pid"], old_pid);
    assert_eq!(restart["previous"]["instance_id"], old_instance.as_str());
    assert_eq!(restart["pid"], new_pid);
    let ready: Vec<_> = workspace
        .events("session_ready")
        .into_iter()
        .filter(|event| event["session"] == "api")
        .collect();
    assert_eq!(ready.len(), 2, "ready once per process");
    assert_eq!(ready[1]["pid"], new_pid);
}

#[test]
fn a_dependent_waits_for_its_dependency_and_cycles_are_refused() {
    let workspace = Workspace::start("dep");
    let dir = workspace.dir("deps");

    // db is ready only once the gate file exists.
    let mut db = workspace.spawn_json(&[
        "start",
        "--name",
        "db",
        "--kind",
        "service",
        "--cwd",
        path(&dir),
        "--ready-pattern",
        "DB_READY",
        "--",
        "/bin/sh",
        "-c",
        "while [ ! -f gate ]; do sleep 0.02; done; echo DB_READY; exec sleep 60",
    ]);
    workspace.wait_state("db", "starting");
    let api = workspace.spawn_json(&[
        "start",
        "--name",
        "api",
        "--kind",
        "service",
        "--cwd",
        path(&dir),
        "--depends-on",
        "db",
        "--ready-pattern",
        "API_READY",
        "--",
        "/bin/sh",
        "-c",
        "echo API_READY; exec sleep 60",
    ]);
    workspace.wait_event(|event| event["event"] == "session_waiting" && event["session"] == "api");
    workspace.refused(&["status", "--name", "api"], "session_not_found");
    assert!(
        db.try_wait().expect("db").is_none(),
        "db's start waits for readiness"
    );

    fs::write(dir.join("gate"), "").expect("gate");
    let (code, db_started) = parse(&db.wait_with_output().expect("db"), &["start db"]);
    assert_eq!(
        (code, db_started["session"]["state"].clone()),
        (0, "ready".into())
    );
    let (code, api_started) = parse(&api.wait_with_output().expect("api"), &["start api"]);
    assert_eq!(
        (code, api_started["session"]["state"].clone()),
        (0, "ready".into())
    );

    let journal = workspace.journal();
    let at = |event: &str, session: &str| {
        journal
            .iter()
            .position(|entry| entry["event"] == event && entry["session"] == session)
            .expect("event")
    };
    assert!(
        at("session_ready", "db") < at("session_started", "api"),
        "api started only after db was ready"
    );

    let missing = workspace.refused(
        &[
            "start",
            "--name",
            "web",
            "--cwd",
            path(&dir),
            "--depends-on",
            "cache",
            "--",
            "/bin/sh",
        ],
        "dependency_missing",
    );
    assert!(
        missing["message"]
            .as_str()
            .expect("message")
            .contains("cache")
    );
    workspace.refused(
        &[
            "start",
            "--name",
            "loop",
            "--cwd",
            path(&dir),
            "--depends-on",
            "loop",
            "--",
            "/bin/sh",
        ],
        "dependency_cycle",
    );

    // A dependency that has ended fails a new dependent at once.
    workspace.ok(&["cancel", "--name", "db"]);
    let failed = workspace.refused(
        &[
            "start",
            "--name",
            "worker",
            "--cwd",
            path(&dir),
            "--depends-on",
            "db",
            "--",
            "/bin/sh",
        ],
        "dependency_failed",
    );
    assert!(
        failed["message"]
            .as_str()
            .expect("message")
            .contains("canceled")
    );

    // Starting db again on top of api, which depends on db, would close a cycle.
    let cycle = workspace.refused(
        &[
            "start",
            "--name",
            "db",
            "--kind",
            "service",
            "--cwd",
            path(&dir),
            "--depends-on",
            "api",
            "--",
            "/bin/sh",
        ],
        "dependency_cycle",
    );
    assert!(
        cycle["message"]
            .as_str()
            .expect("message")
            .contains("db -> api -> db")
    );

    // No refused start left a session or a process behind.
    for name in ["web", "loop", "worker"] {
        workspace.refused(&["status", "--name", name], "session_not_found");
    }
    assert_eq!(workspace.status("db")["state"], "canceled");
    assert_eq!(workspace.status("api")["state"], "ready");
}
