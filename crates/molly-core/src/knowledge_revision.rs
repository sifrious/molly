//! `molly-core knowledge index application --revision`: the graph of exactly one commit.
//!
//! The files come from a private copy of the commit, so nothing that is changed, untracked or
//! checked out in the repository has a say in the index, and nothing is written there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use molly_knowledge::app_index::{
    APP_INDEXER_VERSION, APP_SCOPE_VERSION, AppIndexConfig, AppIndexOrigin, commit_index,
    directory_digests, index_workspace_directory_from,
};
use molly_knowledge::index_history::RevisionFiles;
use molly_knowledge::namespaces::{GraphNamespace, SourceManifest, scoped_namespace};
use molly_knowledge::store::KnowledgeStore;
use molly_verify::{Base, Scratch, git, is_full_id};
use serde_json::{Value, json};

/// What `--revision`, `--ref` and `--previous` ask for.
pub struct CommitRequest<'a> {
    pub store: &'a Path,
    pub workspace: &'a Path,
    pub workspace_id: &'a str,
    pub revision: &'a str,
    pub reference: Option<&'a str>,
    pub previous: Option<&'a str>,
}

/// Attributes that win over every `.gitattributes` in the commit, so that a file on the disk has
/// the bytes of the commit: no other line ends, no `$Id$`, no filter and no other encoding.
const AS_COMMITTED: &str = "* -text -ident -filter !working-tree-encoding\n";

/// The files of a directory in one commit, on the disk. They go away with this value.
struct CommitFiles {
    scratch: Scratch,
}

impl CommitFiles {
    /// Copy `directory` of the commit `id` out of the repository that has `repository` in it.
    /// Gives `None` when the commit has no such directory.
    fn copy(repository: &Path, id: &str, directory: &str) -> Result<Option<Self>, String> {
        let scratch =
            Scratch::new("revision").map_err(|error| format!("scratch directory: {error}"))?;
        let copied = Base::copy(repository, id, scratch.path().join("repository"));
        let base = copied.map_err(|error| {
            format!(
                "REVISION_NOT_FOUND: The repository at {} does not have the commit {id}. Fetch it first. Git said: {error}",
                repository.display()
            )
        })?;
        if base.commit != id {
            return Err(format!(
                "REVISION_INVALID: {id} is the id of a tag. Give the id of its commit, {}.",
                base.commit
            ));
        }
        let tree = format!("{id}:{directory}");
        // Git looks the path up in the commit, so a link there leads nowhere.
        if !directory.is_empty()
            && git(&base.repository, &["cat-file", "-t", &tree])
                .map_or(true, |kind| kind.trim() != "tree")
        {
            return Ok(None);
        }

        let files = Self { scratch };
        let root = files.root();
        let disk = |error: std::io::Error| format!("copy of {id}: {error}");
        std::fs::create_dir_all(base.repository.join("info")).map_err(disk)?;
        std::fs::write(base.repository.join("info/attributes"), AS_COMMITTED).map_err(disk)?;
        std::fs::create_dir(&root).map_err(disk)?;
        let place = format!("--work-tree={}", root.display());
        let run = |args: &[&str]| {
            git(&base.repository, &[&[place.as_str()], args].concat())
                .map_err(|error| format!("copy of {id}: {error}"))
        };
        run(&["read-tree", &tree])?;
        run(&["checkout-index", "--all", "--force", "--quiet"])?;
        // Only the disk knows whether two names are one file there.
        let changed = run(&["diff", "--name-only", "-z"])?;
        if let Some(path) = changed.split_terminator('\0').next() {
            return Err(format!(
                "REVISION_UNREADABLE: {path} is not on this disk as the commit {id} has it. Two names in the commit can be one file here."
            ));
        }
        Ok(Some(files))
    }

    fn root(&self) -> PathBuf {
        self.scratch.path().join("files")
    }
}

/// The directory of `workspace` below the top of its repository, such as `backend`, or nothing at
/// the top and in a bare repository.
fn directory_in_repository(workspace: &Path) -> Result<String, String> {
    let ask = |question| {
        git(workspace, &["rev-parse", question]).map_err(|error| {
            format!(
                "REPOSITORY_NOT_FOUND: Git cannot read a repository at {}: {error}",
                workspace.display()
            )
        })
    };
    if ask("--is-inside-work-tree")?.trim() != "true" {
        return Ok(String::new());
    }
    let prefix = ask("--show-prefix")?;
    let prefix = prefix.strip_suffix('\n').unwrap_or(&prefix);
    Ok(prefix.strip_suffix('/').unwrap_or(prefix).to_owned())
}

/// Refuse anything but the full id of a commit, because a short id or a name can mean another
/// commit tomorrow.
pub fn require_full_id(option: &str, id: &str) -> Result<(), String> {
    if is_full_id(id) {
        return Ok(());
    }
    Err(format!(
        "REVISION_INVALID: {option} needs the full id of a commit, 40 or 64 characters of 0-9 and a-f, and got '{}'. This prints it: git rev-parse 'NAME^{{commit}}'",
        id.escape_debug()
    ))
}

fn require_reference(reference: &str) -> Result<(), String> {
    if reference.is_empty() || reference.len() > 1024 || reference.chars().any(char::is_control) {
        return Err(
            "REFERENCE_INVALID: --ref needs the name of a branch or a tag, such as refs/heads/main."
                .to_owned(),
        );
    }
    Ok(())
}

fn stats(manifest: &SourceManifest) -> Value {
    let count = |name: &str| manifest.metadata[name].as_u64().unwrap_or(0);
    json!({
        "files_indexed": count("files_indexed"),
        "symbol_nodes": count("symbols_indexed"),
        "edge_count": count("resolved_edges") + count("unresolved_edges"),
    })
}

/// The files of `previous`, from the store when it holds that commit and else from Git.
fn previous_files(
    request: &CommitRequest<'_>,
    store: &KnowledgeStore,
    previous: &str,
    directory: &str,
    config: &AppIndexConfig,
) -> Result<RevisionFiles, String> {
    let held = commit_index(store, request.workspace_id, previous, directory)
        .map_err(|error| error.to_string())?;
    let files = if held.is_some() {
        let namespace = scoped_namespace(request.workspace_id, GraphNamespace::Application);
        store
            .indexed_files(&namespace, APP_SCOPE_VERSION)
            .map_err(|error| error.to_string())?
    } else {
        match CommitFiles::copy(request.workspace, previous, directory)? {
            Some(files) => {
                directory_digests(&files.root(), config).map_err(|error| error.to_string())?
            }
            None => BTreeMap::new(),
        }
    };
    Ok(RevisionFiles {
        revision: previous.to_owned(),
        files,
    })
}

/// Index the files of `request.revision`, or say that the store already holds them.
///
/// # Errors
///
/// Returns why the commit cannot be read or indexed. The store then keeps the graph it had.
pub fn index_commit(request: &CommitRequest<'_>) -> Result<Value, String> {
    require_full_id("--revision", request.revision)?;
    if let Some(previous) = request.previous {
        require_full_id("--previous", previous)?;
    }
    if let Some(reference) = request.reference {
        require_reference(reference)?;
    }
    let directory = directory_in_repository(request.workspace)?;
    let config = AppIndexConfig::default();
    let open = || KnowledgeStore::open(request.store).map_err(|error| error.to_string());

    if request.store.is_file() {
        let held = commit_index(&open()?, request.workspace_id, request.revision, &directory)
            .map_err(|error| error.to_string())?;
        if let Some(manifest) =
            held.filter(|held| held.metadata["indexer_version"] == APP_INDEXER_VERSION)
        {
            return Ok(json!({
                "ok": true,
                "workspace_id": request.workspace_id,
                "revision": manifest.revision,
                "source": "commit",
                "ref": manifest.metadata["ref"],
                "indexer_version": APP_INDEXER_VERSION,
                "manifest_sha256": manifest.manifest_sha256,
                "unchanged": true,
                "message": "This revision is already indexed. Nothing was written.",
                "stats": stats(&manifest),
            }));
        }
    }

    let files =
        CommitFiles::copy(request.workspace, request.revision, &directory)?.ok_or_else(|| {
            format!(
                "REVISION_DIRECTORY_MISSING: The commit {} has no directory {directory}.",
                request.revision
            )
        })?;
    let mut store = open()?;
    let previous = request
        .previous
        .map(|previous| previous_files(request, &store, previous, &directory, &config))
        .transpose()?;
    let (report, skipped) = index_workspace_directory_from(
        &mut store,
        request.workspace_id,
        request.revision,
        &files.root(),
        &config,
        &molly_run::custom_steps::now_ms().to_string(),
        &AppIndexOrigin::Commit {
            reference: request.reference.map(str::to_owned),
            directory,
            previous,
        },
    )
    .map_err(|error| error.to_string())?;

    let mut stats = stats(&report.manifest);
    stats["skipped_files"] = json!(skipped.len());
    Ok(json!({
        "ok": true,
        "workspace_id": request.workspace_id,
        "revision": request.revision,
        "source": "commit",
        "ref": request.reference,
        "indexer_version": APP_INDEXER_VERSION,
        "manifest_sha256": report.manifest.manifest_sha256,
        "unchanged": false,
        "previous_revision": report.change.from_revision,
        "changes": {
            "added": report.change.added,
            "changed": report.change.changed,
            "removed": report.change.removed,
        },
        "stats": stats,
    }))
}
