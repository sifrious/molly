//! `molly-core knowledge status` and `molly-core knowledge history`: what the knowledge store
//! holds for a workspace, and what the last indexes changed. Both read a few rows and write
//! nothing.

use std::path::Path;

use molly_knowledge::app_index::{APP_INDEXER_VERSION, APP_SCOPE_VERSION};
use molly_knowledge::index_history::IndexChange;
use molly_knowledge::namespaces::{GraphNamespace, SourceManifest};
use molly_knowledge::store::KnowledgeStore;
use molly_settings::clock::gmdate_iso;
use serde_json::{Value, json};

/// The time of an index as ISO 8601. The commands record milliseconds since 1970, and a caller of
/// the library may have recorded another text, which stays as it is.
fn time(observed_at: &str) -> String {
    observed_at
        .parse::<i64>()
        .map_or_else(|_| observed_at.to_owned(), |ms| gmdate_iso(ms / 1000))
}

fn change_json(change: &IndexChange) -> Value {
    json!({
        "from_revision": change.from_revision,
        "from_source": change.from_source,
        "to_revision": change.to_revision,
        "to_source": change.to_source,
        "ref": change.reference,
        "indexer_version": change.indexer_version,
        "indexed_at": time(&change.observed_at),
        "added": change.added,
        "changed": change.changed,
        "removed": change.removed,
    })
}

/// Why the application index is not the index of exactly the commit `expected` by this binary.
fn outdated(manifest: Option<&SourceManifest>, expected: &str) -> Vec<&'static str> {
    let Some(manifest) = manifest else {
        return vec!["not_indexed"];
    };
    let mut reasons = Vec::new();
    if manifest.revision != expected {
        reasons.push("revision_changed");
    }
    match manifest.metadata["source"].as_str() {
        Some("commit") => {}
        Some(_) => reasons.push("working_tree"),
        None => reasons.push("source_unrecorded"),
    }
    if manifest.metadata["indexer_version"] != APP_INDEXER_VERSION {
        reasons.push("indexer_changed");
    }
    reasons
}

fn application(manifest: Option<&SourceManifest>, last_change: Option<&IndexChange>) -> Value {
    let Some(manifest) = manifest else {
        return json!({"status": "missing", "revision": null});
    };
    let recorded = &manifest.metadata;
    json!({
        "status": manifest.status,
        "revision": manifest.revision,
        "source": recorded["source"],
        "dirty": recorded["dirty"],
        "ref": recorded["ref"],
        "directory": recorded["directory"],
        "indexer_version": recorded["indexer_version"],
        "indexed_at": time(&manifest.observed_at),
        "manifest_sha256": manifest.manifest_sha256,
        "counts": {
            "files": recorded["files_indexed"],
            "symbols": recorded["symbols_indexed"],
            "routes": recorded["routes_indexed"],
            "tests": recorded["tests_indexed"],
            "resolved_edges": recorded["resolved_edges"],
            "unresolved_edges": recorded["unresolved_edges"],
        },
        "last_change": last_change.map(change_json),
    })
}

fn other(manifests: &[SourceManifest], namespace: GraphNamespace) -> Vec<Value> {
    manifests
        .iter()
        .filter(|manifest| manifest.namespace == namespace)
        .map(|manifest| {
            json!({
                "scope_version": manifest.scope_version,
                "status": manifest.status,
                "revision": manifest.revision,
                "package_name": manifest.package_name,
                "package_version": manifest.package_version,
                "indexed_at": time(&manifest.observed_at),
                "manifest_sha256": manifest.manifest_sha256,
            })
        })
        .collect()
}

/// Read from the store at `path`, or give the empty answer when there is none yet.
fn read<T: Default>(
    path: &Path,
    read: impl Fn(&KnowledgeStore) -> Result<T, molly_knowledge::store::StoreError>,
) -> Result<T, String> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(format!("Cannot read {}: {error}", path.display())),
        Ok(_) => KnowledgeStore::read_only(path, read).map_err(|error| error.to_string()),
    }
}

/// What the store holds for `workspace_id`. With `expect`, `current` says whether the application
/// index is the one that this binary makes of that commit.
///
/// # Errors
///
/// Returns why the store cannot be read, or that `expect` is not the full id of a commit.
pub fn status(path: &Path, workspace_id: &str, expect: Option<&str>) -> Result<Value, String> {
    if let Some(expect) = expect {
        crate::knowledge_revision::require_full_id("--expect", expect)?;
    }
    let (manifests, changes) = read(path, |store| {
        Ok((
            store.list_manifests(workspace_id)?,
            store.index_changes(
                workspace_id,
                GraphNamespace::Application,
                APP_SCOPE_VERSION,
                1,
            )?,
        ))
    })?;
    let manifest = manifests.iter().find(|manifest| {
        manifest.namespace == GraphNamespace::Application
            && manifest.scope_version == APP_SCOPE_VERSION
    });
    let mut graph = application(manifest, changes.first());
    if let Some(expect) = expect {
        let reasons = outdated(manifest, expect);
        graph["expected_revision"] = json!(expect);
        graph["current"] = json!(reasons.is_empty());
        graph["reasons"] = json!(reasons);
    }
    Ok(json!({
        "ok": true,
        "workspace_id": workspace_id,
        "indexer_version": APP_INDEXER_VERSION,
        "application": graph,
        "framework": other(&manifests, GraphNamespace::Framework),
        "work": other(&manifests, GraphNamespace::Work),
    }))
}

/// The newest `limit` changes of the application index, newest first, each with its first `files`
/// files.
///
/// # Errors
///
/// Returns why the store cannot be read.
pub fn history(
    path: &Path,
    workspace_id: &str,
    limit: usize,
    files: usize,
) -> Result<Value, String> {
    let changes = read(path, |store| {
        let changes = store.index_changes(
            workspace_id,
            GraphNamespace::Application,
            APP_SCOPE_VERSION,
            limit,
        )?;
        changes
            .iter()
            .map(|change| {
                let listed = store.changed_files(change, files)?;
                let total = change.added + change.changed + change.removed;
                let mut value = change_json(change);
                value["files_truncated"] = json!(listed.len() < total);
                value["files"] = json!(listed);
                Ok(value)
            })
            .collect::<Result<Vec<Value>, _>>()
    })?;
    Ok(json!({"ok": true, "workspace_id": workspace_id, "changes": changes}))
}
