//! What an application index records about the files that it changed, and about where it came from.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use molly_knowledge::app_index::{
    APP_INDEXER_VERSION, APP_SCOPE_VERSION, AppIndexOrigin, AppSourceFile, commit_index,
    index_application, index_application_from,
};
use molly_knowledge::index_history::{FileChange, IndexChange, RevisionFiles};
use molly_knowledge::namespaces::GraphNamespace;
use molly_knowledge::store::KnowledgeStore;
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const WORKSPACE: &str = "shop";
const NAMESPACE: &str = "application:shop";

struct Dir(PathBuf);

impl Dir {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "molly-index-history-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    fn store(&self) -> PathBuf {
        self.0.join("knowledge.sqlite")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn class(name: &str, body: &str) -> AppSourceFile {
    AppSourceFile {
        path: format!("app/{name}.php"),
        content: format!("<?php\nnamespace App;\nclass {name} {{ {body} }}\n"),
    }
}

fn sha(file: &AppSourceFile) -> String {
    format!("{:x}", Sha256::digest(file.content.as_bytes()))
}

fn commit(reference: &str, previous: Option<RevisionFiles>) -> AppIndexOrigin {
    AppIndexOrigin::Commit {
        reference: Some(reference.to_owned()),
        directory: String::new(),
        previous,
    }
}

fn changes(store: &KnowledgeStore) -> Vec<IndexChange> {
    store
        .index_changes(
            WORKSPACE,
            GraphNamespace::Application,
            APP_SCOPE_VERSION,
            10,
        )
        .expect("changes")
}

fn listed(store: &KnowledgeStore, change: &IndexChange) -> Value {
    json!(store.changed_files(change, 100).expect("files"))
}

#[test]
fn each_index_records_the_files_it_added_changed_and_removed() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let (kept, old, new, gone, fresh) = (
        class("Kept", ""),
        class("Edited", ""),
        class("Edited", "public $x;"),
        class("Gone", ""),
        class("Fresh", ""),
    );
    let first = [kept.clone(), old.clone(), gone.clone()];
    index_application_from(
        &mut store,
        WORKSPACE,
        "a",
        &first,
        "t1",
        &commit("main", None),
    )
    .expect("first");
    let second = [kept, new.clone(), fresh.clone()];
    let report = index_application_from(
        &mut store,
        WORKSPACE,
        "b",
        &second,
        "t2",
        &commit("main", None),
    )
    .expect("second");

    let recorded = changes(&store);
    assert_eq!(recorded[0], report.change);
    assert_eq!(
        json!(recorded),
        json!([
            {
                "from_revision": "a", "from_source": "commit", "to_revision": "b",
                "to_source": "commit", "ref": "main", "indexer_version": APP_INDEXER_VERSION,
                "observed_at": "t2", "added": 1, "changed": 1, "removed": 1,
            },
            {
                "from_revision": null, "from_source": null, "to_revision": "a",
                "to_source": "commit", "ref": "main", "indexer_version": APP_INDEXER_VERSION,
                "observed_at": "t1", "added": 3, "changed": 0, "removed": 0,
            },
        ])
    );
    assert_eq!(
        listed(&store, &recorded[0]),
        json!([
            {"path": "app/Edited.php", "change": "changed", "before_sha256": sha(&old), "after_sha256": sha(&new)},
            {"path": "app/Fresh.php", "change": "added", "before_sha256": null, "after_sha256": sha(&fresh)},
            {"path": "app/Gone.php", "change": "removed", "before_sha256": sha(&gone), "after_sha256": null},
        ])
    );
}

#[test]
fn a_named_previous_revision_replaces_what_the_store_holds_in_the_comparison() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let (one, two) = (class("One", ""), class("Two", ""));
    index_application(
        &mut store,
        WORKSPACE,
        "held",
        std::slice::from_ref(&one),
        "t1",
    )
    .expect("held");
    let previous = RevisionFiles {
        revision: "base".to_owned(),
        files: BTreeMap::from([(two.path.clone(), sha(&two))]),
    };
    let origin = commit("topic", Some(previous));
    let report = index_application_from(&mut store, WORKSPACE, "b", &[one, two], "t2", &origin)
        .expect("indexed");

    assert_eq!(report.change.from_revision.as_deref(), Some("base"));
    assert_eq!(report.change.from_source.as_deref(), Some("commit"));
    let files = store.changed_files(&report.change, 10).expect("files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "app/One.php");
    assert_eq!(files[0].change, FileChange::Added);
}

/// The digest of such a manifest is part of evidence packs that are already recorded.
#[test]
fn a_manifest_without_an_origin_has_the_counts_alone() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let files = [class("One", "")];
    let report = index_application(&mut store, WORKSPACE, "a", &files, "t1").expect("index");
    let metadata = report.manifest.metadata.as_object().expect("an object");
    let mut names: Vec<_> = metadata.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "files_indexed",
            "framework_seams",
            "resolved_edges",
            "routes_indexed",
            "symbols_indexed",
            "tests_indexed",
            "unresolved_edges",
        ]
    );
}

#[test]
fn two_workspaces_in_one_store_have_their_own_history() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let files = [class("One", "")];
    index_application(&mut store, WORKSPACE, "a", &files, "t1").expect("shop");
    let other = index_application(&mut store, "blog", "a", &files, "t2").expect("blog");
    assert_eq!(other.change.from_revision, None);
    assert_eq!(other.change.added, 1);
    assert_eq!(changes(&store).len(), 1);
}

/// The history is written after the graph and the manifest, so a failure there comes when both
/// are replaced in the transaction already.
#[test]
fn an_index_that_fails_on_the_way_leaves_the_old_one() {
    let dir = Dir::new("failure");
    let mut store = KnowledgeStore::open(dir.store()).expect("store");
    let origin = commit("main", None);
    index_application_from(
        &mut store,
        WORKSPACE,
        "a",
        &[class("One", "")],
        "t1",
        &origin,
    )
    .expect("first");
    let graph = store
        .load_snapshot(NAMESPACE, APP_SCOPE_VERSION)
        .expect("graph");
    let manifest = store.list_manifests(WORKSPACE).expect("manifests");
    let history = changes(&store);

    let break_history = "CREATE TRIGGER broken BEFORE INSERT ON source_history
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;";
    Connection::open(dir.store())
        .and_then(|conn| conn.execute_batch(break_history))
        .expect("trigger");
    let error = index_application_from(
        &mut store,
        WORKSPACE,
        "b",
        &[class("Two", "")],
        "t2",
        &origin,
    )
    .expect_err("the history cannot be written");
    assert!(error.message.contains("the disk is full"), "{error}");

    assert_eq!(
        store
            .load_snapshot(NAMESPACE, APP_SCOPE_VERSION)
            .expect("graph"),
        graph
    );
    assert_eq!(
        store.list_manifests(WORKSPACE).expect("manifests"),
        manifest
    );
    assert_eq!(changes(&store), history);
    let held = commit_index(&store, WORKSPACE, "a", "").expect("readable");
    assert!(held.is_some(), "the old index still answers for its commit");
}

/// A store as Molly made it before there was a history, with an index in it.
fn store_without_history(dir: &Dir) {
    let mut store = KnowledgeStore::open(dir.store()).expect("store");
    index_application(&mut store, WORKSPACE, "a", &[class("One", "")], "t1").expect("index");
    drop(store);
    let conn = Connection::open(dir.store()).expect("raw");
    conn.execute_batch(
        "DROP TABLE source_history; DROP TABLE index_history;
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .expect("drop");
}

#[test]
fn an_older_store_opens_keeps_its_graph_and_starts_a_history() {
    let dir = Dir::new("migrate");
    store_without_history(&dir);
    let mut store = KnowledgeStore::open(dir.store()).expect("migrates");
    let counts = store.counts(NAMESPACE, APP_SCOPE_VERSION).expect("counts");
    assert_eq!(counts.sources, 1);
    assert_eq!(store.list_manifests(WORKSPACE).expect("manifests").len(), 1);
    assert_eq!(changes(&store), []);

    let files = [class("One", ""), class("Two", "")];
    let report = index_application(&mut store, WORKSPACE, "b", &files, "t2").expect("index");
    assert_eq!(report.change.from_revision.as_deref(), Some("a"));
    assert_eq!(report.change.from_source, None, "the old index did not say");
    assert_eq!((report.change.added, report.change.changed), (1, 0));
}

#[test]
fn an_older_store_can_be_read_without_changing_it() {
    let dir = Dir::new("read-only");
    store_without_history(&dir);
    let bytes = fs::read(dir.store()).expect("bytes");
    let (manifests, changes) = KnowledgeStore::read_only(&dir.store(), |store| {
        Ok((store.list_manifests(WORKSPACE)?, changes(store)))
    })
    .expect("readable");
    assert_eq!(manifests[0].revision, "a");
    assert_eq!(changes, []);
    assert_eq!(fs::read(dir.store()).expect("bytes"), bytes);
    assert_eq!(fs::read_dir(&dir.0).expect("dir").count(), 1);
}

#[test]
fn a_reader_sees_what_an_open_writer_has_committed() {
    let dir = Dir::new("live");
    let mut writer = KnowledgeStore::open(dir.store()).expect("store");
    index_application(&mut writer, WORKSPACE, "a", &[class("One", "")], "t1").expect("index");
    let revision = || {
        KnowledgeStore::read_only(&dir.store(), |store| store.list_manifests(WORKSPACE))
            .expect("readable")[0]
            .revision
            .clone()
    };
    assert_eq!(revision(), "a");
    index_application(&mut writer, WORKSPACE, "b", &[class("One", "")], "t2").expect("index");
    assert_eq!(revision(), "b");
}

#[test]
fn only_an_intact_index_of_that_commit_and_directory_counts_as_held() {
    let dir = Dir::new("held");
    let mut store = KnowledgeStore::open(dir.store()).expect("store");
    let files = [class("One", "")];
    let held = |store: &KnowledgeStore, revision: &str, directory: &str| {
        commit_index(store, WORKSPACE, revision, directory)
            .expect("readable")
            .is_some()
    };

    let tree = AppIndexOrigin::WorkingTree { dirty: Some(false) };
    for origin in [AppIndexOrigin::Unstated, tree] {
        index_application_from(&mut store, WORKSPACE, "a", &files, "t1", &origin).expect("index");
        assert!(!held(&store, "a", ""), "{origin:?} is not a commit");
    }
    let origin = commit("main", None);
    index_application_from(&mut store, WORKSPACE, "a", &files, "t2", &origin).expect("index");
    assert!(held(&store, "a", ""));
    assert!(!held(&store, "b", ""));
    assert!(!held(&store, "a", "backend"));

    Connection::open(dir.store())
        .and_then(|conn| conn.execute("DELETE FROM nodes WHERE type = 'file'", []))
        .expect("damage");
    assert!(!held(&store, "a", ""), "a damaged graph is indexed again");
}
