use super::*;

#[test]
fn run_ids_cannot_escape_the_state_root() {
    let sources = Sources {
        state: PathBuf::from("/nonexistent-state"),
        evidence: PathBuf::from("/nonexistent-evidence"),
    };
    assert!(run_view(&sources, "../etc").is_none());
    assert!(run_view(&sources, "a/b").is_none());
    assert!(run_view(&sources, "").is_none());
}

fn scratch(label: &str) -> (Sources, PathBuf) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let root = std::env::temp_dir().join(format!(
        "molly-dash-unit-{label}-{}-{nanos}",
        std::process::id()
    ));
    let state = root.join("state");
    std::fs::create_dir_all(&state).expect("state");
    (
        Sources {
            state,
            evidence: root.join("evidence"),
        },
        root,
    )
}

fn plant_run(dir: &std::path::Path, status: &str) {
    std::fs::create_dir_all(dir).expect("run dir");
    std::fs::write(
        dir.join("run.json"),
        format!(
            "{{\"status\":\"{status}\",\"concluded\":true,\"created_at_ms\":1,\"result\":{{\"verdict\":\"PASS\",\"attempts\":1}}}}"
        ),
    )
    .expect("run.json");
}

#[test]
fn list_runs_skips_symlinks_and_matches_ids_case_sensitively() {
    let (sources, root) = scratch("case");
    plant_run(&sources.state.join("good-run"), "ok");
    plant_run(&sources.state.join("UPPER"), "folded");
    std::os::unix::fs::symlink(
        sources.state.join("good-run"),
        sources.state.join("r-symlink"),
    )
    .expect("symlink");

    let listed = list_runs(&sources);
    let ids: Vec<&str> = listed
        .iter()
        .filter_map(|run| run["run_id"].as_str())
        .collect();
    assert_eq!(ids, ["good-run"], "{ids:?}");
    assert!(run_view(&sources, "good-run").is_some());
    assert!(
        run_view(&sources, "r-symlink").is_none(),
        "a symlinked run dir must not be opened"
    );
    assert!(
        run_view(&sources, "upper").is_none(),
        "upper must not open UPPER on a case-insensitive filesystem"
    );
    assert!(run_view(&sources, "UPPER").is_none());
    let _ = std::fs::remove_dir_all(root);
}
