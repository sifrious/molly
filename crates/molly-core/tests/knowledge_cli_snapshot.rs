//! MME-9513: `molly-core knowledge pack` and `ask` read a transactionally consistent copy of
//! the store while another process publishes new generations into it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use molly_knowledge::app_index::{AppSourceFile, index_application};
use molly_knowledge::store::KnowledgeStore;
use serde_json::{Value, json};

const WORKSPACE: &str = "ws-race";
const REVISION: &str = "app-rev-race";

fn temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "molly-core-snapshot-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn files(generation: usize) -> Vec<AppSourceFile> {
    vec![AppSourceFile {
        path: "app/Services/CommitSummaryService.php".to_string(),
        content: format!(
            "<?php\n\nnamespace App\\Services;\n\nclass CommitSummaryService\n{{\n    // generation {generation}\n    public function summarize(string $sha): string\n    {{\n        return $sha;\n    }}\n}}\n"
        ),
    }]
}

fn request() -> Value {
    json!({
        "mode": "ask",
        "workspace_id": WORKSPACE,
        "account_id": "acct-race",
        "base_revision": REVISION,
        "grant": {
            "workspace_id": WORKSPACE,
            "account_id": "acct-race",
            "allowed_namespaces": ["framework", "application", "work"],
            "revoked": false,
            "expired": false,
        },
        "concept": "CommitSummaryService",
        "explicit_targets": ["app/Services/CommitSummaryService.php"],
    })
}

fn run(cwd: &Path, command: &[&str], request: &Path, store: &Path) -> (i32, Value, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(command)
        .args(["--request", request.to_str().unwrap()])
        .args(["--store", store.to_str().unwrap(), "--json"])
        .current_dir(cwd)
        .env_remove("LINEAR_API_KEY")
        .output()
        .expect("molly-core runs");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let parsed: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is not JSON ({error}): {}\nstderr: {stderr}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    (output.status.code().unwrap_or(-1), parsed, stderr)
}

#[test]
fn cli_reads_one_consistent_generation_while_a_writer_publishes() {
    let dir = temp_dir("race");
    let db = dir.join("knowledge.sqlite");
    {
        let mut store = KnowledgeStore::open(&db).expect("open");
        index_application(
            &mut store,
            WORKSPACE,
            REVISION,
            &files(0),
            "2026-12-19T12:00:00Z",
        )
        .expect("seed");
    }
    let request_path = dir.join("request.json");
    std::fs::write(&request_path, serde_json::to_vec(&request()).unwrap()).expect("request");

    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let db = db.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut store = KnowledgeStore::open(&db).expect("writer");
            let mut generation = 1;
            while !stop.load(Ordering::Relaxed) {
                index_application(
                    &mut store,
                    WORKSPACE,
                    REVISION,
                    &files(generation),
                    &format!(
                        "2026-12-19T13:{:02}:{:02}Z",
                        (generation / 60) % 60,
                        generation % 60
                    ),
                )
                .expect("publish");
                generation += 1;
            }
            generation
        })
    };

    let mut manifests = BTreeSet::new();
    for round in 0..20 {
        let command: &[&str] = if round % 2 == 0 {
            &["knowledge", "pack"]
        } else {
            &["ask"]
        };
        let (code, document, stderr) = run(&dir, command, &request_path, &db);
        assert!(
            code == 0 || code == 3,
            "round {round}: exit {code}, stderr: {stderr}, stdout: {document}"
        );
        assert_eq!(
            document["source_statuses"]["application"]["status"], "available",
            "round {round}: torn or invalid read: {document}"
        );
        assert_eq!(document["pack_digest_valid"], true, "round {round}");
        let codes: Vec<&str> = document["blockers"]
            .as_array()
            .map(|list| list.iter().filter_map(|b| b["code"].as_str()).collect())
            .unwrap_or_default();
        assert!(
            !codes
                .iter()
                .any(|c| c.starts_with("APPLICATION_SOURCE_") || *c == "MIXED_GENERATION"),
            "round {round}: application blockers {codes:?}"
        );
        manifests.insert(
            document["source_statuses"]["application"]["manifest_sha256"]
                .as_str()
                .expect("manifest")
                .to_string(),
        );
    }
    stop.store(true, Ordering::Relaxed);
    let generations = writer.join().expect("writer");
    assert!(
        generations > 2,
        "writer published {generations} generations"
    );
    assert!(
        manifests.len() > 1,
        "CLI runs should have seen more than one generation: {manifests:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
