//! The standalone coverage suite (MME-9517): two clean, independent runs of each of the three
//! versioned fixtures in `molly-run/fixtures/standalone`, six in all, through the whole atomic
//! task with the real verifier, and the report that compares them.
//!
//! The model is a scripted server on a loopback address, so the suite runs offline and gives the
//! same diff each time. A live local Ollama runs the fixtures too when `MOLLY_LIVE_OLLAMA_URL`
//! and `MOLLY_LIVE_MODEL` are set; the report says that it was skipped otherwise. A retry of a
//! finished run and a negative control are in the report and are not counted as successes.
//!
//! The report is written to `<CARGO_TARGET_TMPDIR>/standalone-coverage/report.json`.

mod support;

use std::collections::BTreeSet;
use std::path::PathBuf;

use molly_run::standalone_suite::{
    CLEAN_RUNS, Fixture, Suite, Transport, count, fixtures, report, transport_status,
};
use serde_json::Value;
use support::standalone::{answer, root};
use support::{DEFAULT_LEASE_TTL_MS, fake_ollama};

fn suite(name: &str) -> Suite {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("suite root");
    Suite {
        verifier: PathBuf::from(env!("CARGO_BIN_EXE_molly-core")),
        root,
        lease_ttl_ms: DEFAULT_LEASE_TTL_MS,
    }
}

/// A scripted model that sends the fixture's reference reply to every request.
fn scripted(fixture: &Fixture) -> Transport {
    let model = fake_ollama(vec![answer(fixture.reply().expect("reply"))]);
    Transport::Mock { url: model.url }
}

/// The clean runs of every fixture over one transport, each fixture in its own thread.
fn clean_runs(
    suite: &Suite,
    fixtures: &[Fixture],
    transport: impl Fn(&Fixture) -> Transport + Sync,
) -> Vec<Value> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = fixtures
            .iter()
            .flat_map(|fixture| {
                let transport = transport(fixture);
                (0..CLEAN_RUNS).map(move |index| (fixture, transport.clone(), index))
            })
            .map(|(fixture, transport, index)| {
                scope.spawn(move || suite.run(fixture, &transport, index).expect("the run"))
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("the run thread"))
            .collect()
    })
}

fn assert_clean_pass(record: &Value) {
    let label = &record["run_id"];
    assert_eq!(record["kind"], "clean", "{label}");
    assert_eq!(record["clean"], true, "{label}: {record}");
    assert_eq!(record["matches_expected"], true, "{label}: {record}");
    assert_eq!(record["actual"]["verdict"], "PASS", "{label}");
    assert_eq!(
        record["actual"]["blockers"],
        serde_json::json!([]),
        "{label}"
    );
    assert_eq!(record["identity"]["one_run_id"], true, "{label}");
    assert_eq!(
        record["identity"]["lifecycle_in_order"], true,
        "{label}: {record}"
    );
    assert_eq!(record["exit_status"]["run"], 0, "{label}");
    assert_eq!(
        record["exit_status"]["red_commands"][0]["exit_code"], 101,
        "{label}: the tests failed on the base"
    );
    assert_eq!(
        record["exit_status"]["green_commands"][0]["exit_code"], 0,
        "{label}"
    );
    assert_eq!(
        record["command"][0]["cmd"],
        serde_json::json!(["cargo", "test", "--offline"]),
        "{label}"
    );
    assert_eq!(record["source_revision"]["fixture_version"], "1.0.0");
    assert!(record["source_revision"]["base"].is_string(), "{label}");
    assert!(record["input_sha256"].is_string(), "{label}");
    assert!(record["actual"]["diff_sha256"].is_string(), "{label}");
    assert!(record["actual"]["lock_sha256"].is_string(), "{label}");
    assert!(record["evidence"]["bundle_sha256"].is_string(), "{label}");
    assert!(
        record["evidence"]["files"]
            .as_u64()
            .is_some_and(|files| files >= 10),
        "{label}"
    );
    assert_eq!(record["variance"]["model_requests"], 1, "{label}");
}

#[test]
fn two_clean_runs_of_each_fixture_agree_and_count_once_per_input() {
    let suite = suite("standalone-coverage");
    let fixtures = fixtures(&root()).expect("fixtures");
    let names: Vec<&str> = fixtures
        .iter()
        .map(|fixture| fixture.manifest.name.as_str())
        .collect();
    assert_eq!(names, ["cli-option", "normalize-sort", "optional-config"]);

    let mut records = clean_runs(&suite, &fixtures, scripted);
    assert_eq!(records.len(), 6);
    records.iter().for_each(assert_clean_pass);
    let run_ids: BTreeSet<&str> = records
        .iter()
        .filter_map(|record| record["run_id"].as_str())
        .collect();
    assert_eq!(run_ids.len(), 6, "every clean run has its own run id");

    // A retry of a finished run replays it, and a negative control is refused. Neither counts.
    let first = &fixtures[0];
    let transport = scripted(first);
    let retried = records[0]["run_id"].as_str().expect("run id").to_owned();
    let retry = suite.retry(first, &transport, &retried).expect("the retry");
    assert_eq!(retry["kind"], "retry");
    assert_eq!(retry["replayed"], true, "{retry}");
    assert_eq!(retry["actual"]["verdict"], "PASS");
    records.push(retry);
    let talk = fake_ollama(vec![answer("I fixed it, trust me.".to_owned())]);
    let control = suite
        .negative_control(first, &Transport::Mock { url: talk.url }, "control")
        .expect("the control");
    assert_eq!(control["kind"], "negative_control");
    assert_eq!(control["actual"]["verdict"], "NOT_RUN", "{control}");
    records.push(control);

    let mut transports = vec![transport_status("mock", Ok(6))];
    match Transport::live() {
        Ok(live) => {
            let live_records = clean_runs(&suite, &fixtures, |_| live.clone());
            transports.push(transport_status("live", Ok(live_records.len())));
            for record in &live_records {
                assert_eq!(record["transport"], "live");
                assert_eq!(record["identity"]["one_run_id"], true);
                assert_ne!(record["actual"]["verdict"], Value::Null);
            }
            records.extend(live_records);
        }
        Err(reason) => {
            assert!(reason.contains("MOLLY_LIVE_OLLAMA_URL"), "{reason}");
            transports.push(transport_status("live", Err(reason)));
        }
    }

    let report = report(&fixtures, &records, &transports);
    let path = suite.root.join("report.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&report).expect("json")).expect("report");
    eprintln!("standalone coverage report: {}", path.display());

    let mock: Vec<&Value> = report["comparison"]
        .as_array()
        .expect("comparison")
        .iter()
        .filter(|group| group["transport"] == "mock")
        .collect();
    assert_eq!(mock.len(), 3);
    for group in mock {
        assert_eq!(group["runs"], CLEAN_RUNS, "{group}");
        assert_eq!(group["stable"], true, "{group}");
        assert_eq!(group["differences"], serde_json::json!([]), "{group}");
        assert!(group["stable_fields"]["diff_sha256"].is_string(), "{group}");
        let variance = group["variance"].as_array().expect("variance");
        assert_eq!(variance.len(), CLEAN_RUNS);
        assert_ne!(variance[0]["run_id"], variance[1]["run_id"]);
        assert!(variance.iter().all(|run| run["wall_ms"].is_u64()));
    }
    let counting = &report["counting"];
    assert_eq!(counting["successes"], 3, "{counting}");
    assert_eq!(counting["distinct_inputs"], 3, "{counting}");
    let reasons = counting["not_counted"].to_string();
    assert!(reasons.contains("a retry of a run"), "{reasons}");
    assert!(reasons.contains("a negative control"), "{reasons}");
    assert_eq!(count(&records), report["counting"]);
    let live = report["transports"]
        .as_array()
        .expect("transports")
        .iter()
        .find(|transport| transport["transport"] == "live")
        .expect("the live transport is reported");
    assert!(
        matches!(live["status"].as_str(), Some("ran" | "skipped")),
        "{live}"
    );

    // The evidence has no path of this machine outside the suite and the fixtures.
    let text = report.to_string();
    assert!(
        !text.contains(&*suite.root.to_string_lossy()),
        "the suite root leaked"
    );
    assert!(
        !text.contains("/private/"),
        "a resolved temporary path leaked"
    );
    assert!(
        !text.contains(env!("CARGO_MANIFEST_DIR")),
        "the source path leaked"
    );
}
