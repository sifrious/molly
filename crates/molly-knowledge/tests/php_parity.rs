//! MME-9513: Rust and PHP agree on the canonical snapshot digest and can each read the
//! `.molly/knowledge.sqlite` store the other wrote.
//!
//! PHP never ships a snapshot digest of its own, so `DIGEST_SCRIPT` implements the documented
//! canonical form (`molly.graph_snapshot.v1`) on top of the PHP `GraphSnapshot::toArray()`
//! records. The tests skip with a message when `php` or its `pdo_sqlite` extension is missing.
//! The script requires the standalone `src/Knowledge/*.php` files directly, so no vendor
//! directory or symlink is needed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use molly_knowledge::graph_query::GraphQuery;
use molly_knowledge::graph_snapshot::GraphSnapshot;
use molly_knowledge::record_ids::{edge_id, node_id, source_id};
use molly_knowledge::store::KnowledgeStore;
use serde_json::{Value, json};

const PHP_SCRIPT: &str = r#"<?php
// Loaded standalone: the knowledge classes need only these files and two Laravel helpers.
function base_path(string $path = ''): string { return '/nonexistent-molly-root'.($path === '' ? '' : '/'.$path); }
$root = $argv[1];
foreach (['Workspace/Directory', 'Knowledge/GraphSource', 'Knowledge/GraphNode', 'Knowledge/GraphEdge',
          'Knowledge/GraphSnapshot', 'Knowledge/GraphSchema', 'Knowledge/GraphQuery',
          'Knowledge/GraphResult', 'Knowledge/Graph'] as $file) {
    require_once $root.'/src/'.$file.'.php';
}
use Sifrious\Molly\Knowledge\Graph;
use Sifrious\Molly\Knowledge\GraphQuery;
use Sifrious\Molly\Knowledge\GraphSchema;
use Sifrious\Molly\Knowledge\GraphSnapshot;

function canonical(mixed $value): mixed {
    if (! is_array($value)) { return $value; }
    if (array_is_list($value)) { return array_map('canonical', $value); }
    ksort($value, SORT_STRING);
    return array_map('canonical', $value);
}
function record(array $row): array {
    $row = canonical($row);
    if (isset($row['source_ids'])) {
        $ids = array_values(array_unique($row['source_ids']));
        sort($ids, SORT_STRING);
        $row['source_ids'] = $ids;
    }
    return $row;
}
function digest(GraphSnapshot $snapshot): string {
    $payload = $snapshot->toArray();
    $byId = fn (array $records, array $rows): array => (function () use ($records, $rows): array {
        $out = [];
        foreach ($records as $i => $record) { $out[$record->id()] = record($rows[$i]); }
        ksort($out, SORT_STRING);
        return array_values($out);
    })();
    $canonical = [
        'namespace' => $payload['namespace'],
        'version' => $payload['version'],
        'sources' => $byId($snapshot->sources, $payload['sources']),
        'nodes' => $byId($snapshot->nodes, $payload['nodes']),
        'edges' => $byId($snapshot->edges, $payload['edges']),
    ];
    // Top-level keys keep this fixed order (the Rust map preserves insertion order); only the
    // keys inside each record are sorted.
    $json = json_encode($canonical, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
    return hash('sha256', "molly.graph_snapshot.v1\0".$json);
}
$mode = $argv[2];
if ($mode === 'digest') {
    $snapshot = GraphSnapshot::fromArray(json_decode(file_get_contents($argv[3]), true, 512, JSON_THROW_ON_ERROR));
    echo digest($snapshot);
} elseif ($mode === 'write') {
    $snapshot = GraphSnapshot::fromArray(json_decode(file_get_contents($argv[4]), true, 512, JSON_THROW_ON_ERROR));
    $graph = new Graph(new GraphSchema(), $argv[3]);
    echo json_encode($graph->replace($snapshot->namespace, $snapshot->version, $snapshot->sources, $snapshot->nodes, $snapshot->edges));
} elseif ($mode === 'query') {
    $graph = new Graph(new GraphSchema(), $argv[3]);
    $query = new GraphQuery($argv[4], $argv[5], $argv[6], (int) $argv[7], (int) $argv[8]);
    echo json_encode($graph->query($query)->toArray(), JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE);
} elseif ($mode === 'counts') {
    $graph = new Graph(new GraphSchema(), $argv[3]);
    echo json_encode($graph->counts($argv[4], $argv[5]));
}
"#;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "molly-php-parity-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A PHP runner, or `None` (with a printed reason) when PHP or `pdo_sqlite` is unavailable.
struct Php {
    script: PathBuf,
    root: PathBuf,
}

impl Php {
    fn detect(dir: &Path) -> Option<Self> {
        let modules = Command::new("php").arg("-m").output().ok()?;
        if !modules.status.success()
            || !String::from_utf8_lossy(&modules.stdout)
                .to_ascii_lowercase()
                .contains("pdo_sqlite")
        {
            eprintln!("skipping PHP parity test: php with pdo_sqlite is not available");
            return None;
        }
        let script = dir.join("parity.php");
        fs::write(&script, PHP_SCRIPT).expect("script");
        Some(Self {
            script,
            root: repo_root(),
        })
    }

    fn run(&self, args: &[&str]) -> String {
        let mut command = Command::new("php");
        command.arg(&self.script).arg(&self.root).args(args);
        for (key, _) in std::env::vars() {
            if key.starts_with("DB_") || key.starts_with("SLACK_DB_") {
                command.env_remove(key);
            }
        }
        let output = command.output().expect("run php");
        assert!(
            output.status.success(),
            "php {args:?} failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("utf8")
    }
}

fn sample(ns: &str, ver: &str, reverse: bool) -> GraphSnapshot {
    let s_app = source_id(ns, ver, "file", "app/Services/Ünï/Summary.php");
    let s_test = source_id(ns, ver, "test", "tests/Feature/SummaryTest.php");
    let mut sources = vec![
        json!({"namespace": ns, "version": ver, "type": "file", "key": "app/Services/Ünï/Summary.php",
               "title": "Summary \"quoted\" café", "location": "app/Services/Ünï/Summary.php",
               "revision": "rev-9513", "digest": "dig-app", "metadata": {"z": 1, "a": {"y": true, "b": [3, 2, 1]}}}),
        json!({"namespace": ns, "version": ver, "type": "test", "key": "tests/Feature/SummaryTest.php",
               "title": "SummaryTest", "location": null, "revision": "rev-9513", "digest": "dig-test",
               "metadata": []}),
    ];
    let mut nodes = vec![
        json!({"namespace": ns, "version": ver, "type": "class", "key": "App\\Services\\Summary",
               "label": "Summary", "source_ids": [s_test, s_app], "metadata": {"file": "app/Summary.php", "line": 12}}),
        json!({"namespace": ns, "version": ver, "type": "test", "key": "SummaryTest",
               "label": "SummaryTest", "source_ids": [s_test], "metadata": {"protected": true}}),
    ];
    let from = node_id(ns, ver, "test", "SummaryTest");
    let to = node_id(ns, ver, "class", "App\\Services\\Summary");
    let edges = vec![
        json!({"namespace": ns, "version": ver, "relation": "tests", "from": from,
                            "to": to, "source_ids": [s_test], "metadata": {"resolution": "static"}}),
    ];
    // Keep the edge id helper exercised so id drift between runtimes would be caught.
    assert_eq!(edge_id(ns, ver, "tests", &from, &to).len(), 64);
    if reverse {
        sources.reverse();
        nodes.reverse();
    }
    GraphSnapshot::new(ns, ver, sources, nodes, edges).expect("snapshot")
}

#[test]
fn repeated_builds_and_shuffled_inputs_produce_one_digest() {
    let ns = "application:ws-parity";
    let digests: Vec<String> = (0..5)
        .flat_map(|i| [sample(ns, "rev-9513", i % 2 == 0).snapshot_digest()])
        .collect();
    assert!(
        digests.windows(2).all(|pair| pair[0] == pair[1]),
        "{digests:?}"
    );
    assert_eq!(digests[0].len(), 64);

    // source_ids order and duplicates never change the digest.
    let base = sample(ns, "rev-9513", false);
    let mut shuffled = base.clone();
    for node in &mut shuffled.nodes {
        let ids = node["source_ids"].as_array_mut().expect("ids");
        ids.reverse();
        let first = ids[0].clone();
        ids.push(first);
    }
    assert_eq!(base.snapshot_digest(), shuffled.snapshot_digest());

    // Changing any content does change it.
    let mut changed = base.clone();
    changed.nodes[0]["label"] = json!("Other");
    assert_ne!(base.snapshot_digest(), changed.snapshot_digest());
}

#[test]
fn rust_and_php_compute_the_same_snapshot_digest() {
    let dir = temp_dir("digest");
    let Some(php) = Php::detect(&dir) else {
        return;
    };
    for (index, reverse) in [false, true].into_iter().enumerate() {
        let snap = sample("application:ws-parity", "rev-9513", reverse);
        let input = dir.join(format!("snapshot-{index}.json"));
        fs::write(&input, serde_json::to_vec(&snap.to_value()).unwrap()).expect("input");
        let php_digest = php.run(&["digest", input.to_str().unwrap()]);
        assert_eq!(php_digest, snap.snapshot_digest(), "reverse={reverse}");
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn rust_written_store_is_queryable_by_php() {
    let dir = temp_dir("rust-to-php");
    let Some(php) = Php::detect(&dir) else {
        return;
    };
    let ns = "application:ws-parity";
    let ver = "rev-9513";
    let snap = sample(ns, ver, false);
    let db = dir.join(".molly").join("knowledge.sqlite");
    let mut store = KnowledgeStore::open(&db).expect("rust store");
    store.replace_snapshot(&snap).expect("publish");
    let query = GraphQuery::new(ns, ver, "Summary", 2, 20, &[]).expect("query");
    let rust = store.query(&query).expect("rust query").to_value();
    assert!(!rust["nodes"].as_array().unwrap().is_empty());

    let counts: Value = serde_json::from_str(&php.run(&["counts", db.to_str().unwrap(), ns, ver]))
        .expect("counts json");
    assert_eq!(counts, json!({"sources": 2, "nodes": 2, "edges": 1}));

    let php_result: Value = serde_json::from_str(&php.run(&[
        "query",
        db.to_str().unwrap(),
        ns,
        ver,
        "Summary",
        "2",
        "20",
    ]))
    .expect("php query json");
    assert_eq!(
        php_result, rust,
        "PHP reads the Rust-written store identically"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn php_written_store_is_queryable_by_rust() {
    let dir = temp_dir("php-to-rust");
    let Some(php) = Php::detect(&dir) else {
        return;
    };
    let ns = "application:ws-parity";
    let ver = "rev-9513";
    let snap = sample(ns, ver, true);
    let input = dir.join("snapshot.json");
    fs::write(&input, serde_json::to_vec(&snap.to_value()).unwrap()).expect("input");
    let db = dir.join("php").join("knowledge.sqlite");
    fs::create_dir_all(db.parent().unwrap()).expect("dir");
    let written: Value =
        serde_json::from_str(&php.run(&["write", db.to_str().unwrap(), input.to_str().unwrap()]))
            .expect("write json");
    assert_eq!(written, json!({"sources": 2, "nodes": 2, "edges": 1}));

    let store = KnowledgeStore::open(&db).expect("rust opens php store");
    assert_eq!(store.recorded_version(), Some(1));
    let loaded = store
        .load_snapshot(ns, ver)
        .expect("load")
        .expect("present");
    assert_eq!(loaded.snapshot_digest(), snap.snapshot_digest());
    for record in loaded.nodes.iter().chain(loaded.edges.iter()) {
        assert!(!record["source_ids"].as_array().unwrap().is_empty());
    }

    let query = GraphQuery::new(ns, ver, "Summary", 2, 20, &[]).expect("query");
    let rust = store.query(&query).expect("rust query").to_value();
    let php_result: Value = serde_json::from_str(&php.run(&[
        "query",
        db.to_str().unwrap(),
        ns,
        ver,
        "Summary",
        "2",
        "20",
    ]))
    .expect("php query json");
    assert_eq!(
        rust, php_result,
        "Rust reads the PHP-written store identically"
    );
    let _ = fs::remove_dir_all(dir);
}
