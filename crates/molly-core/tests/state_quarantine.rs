//! A folder in the state root that cannot say which task it belongs to stops no task: the run
//! names it in a warning, and `molly-core state quarantine` moves it aside.

mod support;

use std::process::Command;

use support::{FIXED, Reply, Run, fake_ollama};

/// The reviewer's probe: a crafted folder, with no task.json and one journal line that names a
/// model request, stopped every task.
#[test]
fn a_crafted_state_folder_is_a_warning_and_is_quarantined_with_one_command() {
    let model = fake_ollama(vec![Reply::Answer(FIXED), Reply::Answer(FIXED)]);
    let run = Run::new("quarantine", &model.url);
    let state = run.root.join("state");
    let crafted = state.join("crafted");
    std::fs::create_dir_all(&crafted).expect("folder");
    std::fs::write(
        crafted.join("journal.jsonl"),
        "{\"phase\":\"intent\",\"command\":\"model_request\" not json\n",
    )
    .expect("journal");

    let (code, document) = run.once();
    assert_eq!(code, 0, "{document}");
    assert_eq!(document["verdict"], "PASS", "{document}");
    assert!(document.get("stop").is_none(), "{document}");
    let warnings = document["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 1, "{document}");
    assert_eq!(warnings[0]["code"], "state_folder_unidentified");
    assert_eq!(warnings[0]["folder"], crafted.to_string_lossy().as_ref());
    assert!(
        warnings[0]["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("molly-core state quarantine"),
        "{document}"
    );

    let quarantine = |folder: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .args(["state", "quarantine"])
            .arg(folder)
            .arg("--state")
            .arg(&state)
            .output()
            .expect("molly-core")
    };
    // Nothing but a real folder directly in the state root is moved: not a link to one, not a
    // folder deeper down, not Molly's own hidden folders, not anything outside.
    std::os::unix::fs::symlink(&crafted, state.join("link")).expect("link");
    for refused in [
        state.join("link"),
        state.join("quarantine/work"),
        state.join(".task-leases"),
        run.root.join("evidence"),
    ] {
        let output = quarantine(&refused);
        assert_ne!(output.status.code(), Some(0), "{}", refused.display());
    }
    assert!(
        state.join("quarantine/work").is_dir(),
        "nothing deeper moved"
    );
    std::fs::remove_file(state.join("link")).expect("unlink");

    // The reviewer's probe: a counted run of a task is not moved, and neither is a folder a
    // live lease holds, the run's own lease or a task lease naming it.
    let output = quarantine(&state.join("quarantine"));
    assert_ne!(output.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("state_folder_counted"),
        "{output:?}"
    );
    assert!(
        state.join("quarantine/journal.jsonl").is_file(),
        "the counted run stays"
    );
    let ttl = 600_000;
    let (lease, _) =
        molly_run::durable::Lease::acquire(&crafted, "crafted", ttl).expect("run lease");
    let output = quarantine(&crafted);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("state_folder_in_use"),
        "{output:?}"
    );
    lease.release().expect("release");
    let task_lease = state.join(".task-leases/some-task");
    std::fs::create_dir_all(&task_lease).expect("task lease folder");
    let (lease, _) = molly_run::durable::Lease::acquire_for_task(&task_lease, "crafted", ttl)
        .expect("task lease");
    let output = quarantine(&crafted);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("state_folder_in_use"),
        "{output:?}"
    );
    lease.release().expect("release");
    assert!(crafted.join("journal.jsonl").is_file());

    let output = quarantine(&crafted);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(!crafted.exists());
    assert!(state.join(".quarantine/crafted/journal.jsonl").is_file());

    // The next run reads no quarantined folder.
    let next = Run {
        run_id: "quarantine-2",
        ..Run::new("quarantine-2", &model.url)
    };
    let next = Run {
        root: run.root.clone(),
        ..next
    };
    let (code, document) = next.once();
    assert_eq!(code, 0, "{document}");
    assert!(document.get("warnings").is_none(), "{document}");
    let _ = std::fs::remove_dir_all(&run.root);
}
