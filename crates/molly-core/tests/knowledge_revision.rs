//! `molly-core knowledge index application --revision`, `knowledge status` and
//! `knowledge history` on real Git repositories.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use molly_knowledge::app_index::APP_SCOPE_VERSION;
use molly_knowledge::namespaces::GraphNamespace;
use molly_knowledge::store::KnowledgeStore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const UNKNOWN: &str = "0123456789012345678901234567890123456789";

/// A repository, a store and a temp directory of its own, so a test can see what is left there.
struct Place(PathBuf);

impl Place {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "molly-core-knowledge-{label}-{}-{nanos}",
            std::process::id()
        ));
        for name in ["shop", "tmp"] {
            std::fs::create_dir_all(root.join(name)).expect("directory");
        }
        let place = Self(root);
        place.git(&["init", "-q", "-b", "main"]);
        place
    }

    fn repo(&self) -> PathBuf {
        self.0.join("shop")
    }

    fn store(&self) -> PathBuf {
        self.0.join("store/knowledge.sqlite")
    }

    fn git(&self, args: &[&str]) -> String {
        let output = clean("git")
            .arg("-C")
            .arg(self.repo())
            .args(["-c", "user.name=p", "-c", "user.email=p@localhost"])
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn write(&self, files: &[(&str, &str)]) {
        for (path, text) in files {
            let path = self.repo().join(path);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("directory");
            std::fs::write(path, text).expect("file");
        }
    }

    fn commit(&self) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "change"]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// Run a knowledge command for the workspace `shop`, and give its exit code and JSON.
    fn knowledge(&self, args: &[&str]) -> (i32, Value) {
        self.knowledge_in(&self.repo(), args)
    }

    fn knowledge_in(&self, workspace: &Path, args: &[&str]) -> (i32, Value) {
        let output = self.run(
            &[
                args,
                &["--workspace", workspace.to_str().expect("UTF-8")],
                &["--workspace-id", "shop"],
            ]
            .concat(),
        );
        let answer = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "{args:?} did not print JSON ({error}): {}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
        (output.status.code().unwrap_or(-1), answer)
    }

    fn run(&self, args: &[&str]) -> std::process::Output {
        clean(env!("CARGO_BIN_EXE_molly-core"))
            .arg("knowledge")
            .args(args)
            .arg("--store")
            .arg(self.store())
            .current_dir(&self.0)
            .env("TMPDIR", self.0.join("tmp"))
            .output()
            .expect("molly-core runs")
    }

    fn index(&self, revision: &str, more: &[&str]) -> Value {
        let args = [&["index", "application", "--revision", revision], more].concat();
        let (code, answer) = self.knowledge(&args);
        assert_eq!((code, &answer["ok"]), (0, &json!(true)), "{answer}");
        answer
    }

    /// The error of an index that has to be refused.
    fn refused(&self, args: &[&str]) -> String {
        let (code, answer) = self.knowledge(&[&["index", "application"], args].concat());
        assert_eq!((code, &answer["ok"]), (1, &json!(false)), "{answer}");
        answer["error"].as_str().expect("an error").to_owned()
    }

    fn application(&self, more: &[&str]) -> Value {
        let (code, answer) = self.knowledge(&[&["status"], more].concat());
        assert_eq!((code, &answer["ok"]), (0, &json!(true)), "{answer}");
        answer["application"].clone()
    }

    fn history(&self) -> Vec<Value> {
        let (code, answer) = self.knowledge(&["history"]);
        assert_eq!(code, 0, "{answer}");
        answer["changes"].as_array().expect("changes").clone()
    }

    /// The indexed files with their digests.
    fn indexed(&self) -> BTreeMap<String, String> {
        KnowledgeStore::read_only(&self.store(), |store| {
            store.indexed_files("application:shop", APP_SCOPE_VERSION)
        })
        .expect("a store")
    }

    fn assert_nothing_left(&self) {
        let left: Vec<_> = std::fs::read_dir(self.0.join("tmp"))
            .expect("tmp")
            .flatten()
            .map(|entry| entry.path())
            .collect();
        assert_eq!(left, Vec::<PathBuf>::new(), "temporary files");
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A command without the variables that a Git hook or a person sets.
fn clean(program: &str) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command.env_remove("MOLLY_KNOWLEDGE_STORE");
    command
}

fn sha(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn digests(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), sha(text)))
        .collect()
}

const ORDER: (&str, &str) = ("app/Order.php", "<?php\nnamespace App;\nclass Order {}\n");
const CART: (&str, &str) = ("app/Cart.php", "<?php\nnamespace App;\nclass Cart {}\n");
const NEW_ORDER: (&str, &str) = (
    "app/Order.php",
    "<?php\nnamespace App;\nclass Order { public $total; }\n",
);

#[test]
fn a_dirty_working_tree_is_neither_indexed_nor_changed() {
    let place = Place::new("dirty");
    place.write(&[ORDER, CART]);
    let id = place.commit();
    place.write(&[
        NEW_ORDER,
        ("app/Untracked.php", "<?php\nclass Untracked {}\n"),
    ]);
    std::fs::remove_file(place.repo().join(CART.0)).expect("removed");
    place.git(&["add", "app/Order.php"]);
    let state = || {
        (
            std::fs::read(place.repo().join(".git/index")).expect("index"),
            place.git(&["for-each-ref"]),
            std::fs::read(place.repo().join(ORDER.0)).expect("file"),
            place.repo().join(".git/FETCH_HEAD").exists(),
            place.git(&["worktree", "list"]),
        )
    };
    let before = state();

    let answer = place.index(&id, &["--ref", "refs/heads/main"]);
    assert_eq!(answer["revision"], id);
    assert_eq!(answer["source"], "commit");
    assert_eq!(answer["unchanged"], false);
    assert_eq!(answer["stats"]["files_indexed"], 2);
    assert_eq!(
        answer["changes"],
        json!({"added": 2, "changed": 0, "removed": 0})
    );
    assert_eq!(place.indexed(), digests(&[ORDER, CART]));
    assert_eq!(state(), before);
    place.assert_nothing_left();
}

#[test]
fn the_commit_is_indexed_while_another_branch_is_checked_out() {
    let place = Place::new("branch");
    place.write(&[ORDER]);
    let main = place.commit();
    place.git(&["checkout", "-q", "-b", "topic"]);
    place.write(&[CART]);
    let topic = place.commit();

    place.index(&main, &["--ref", "main"]);
    assert_eq!(place.indexed(), digests(&[ORDER]));
    place.git(&["checkout", "-q", "main"]);
    place.index(&topic, &["--ref", "topic"]);
    assert_eq!(place.indexed(), digests(&[ORDER, CART]));
    let graph = place.application(&["--expect", &topic]);
    assert_eq!(graph["revision"], topic);
    assert_eq!(graph["ref"], "topic");
    assert_eq!(graph["current"], true);
    assert_eq!(place.git(&["branch", "--show-current"]), "main");
}

#[test]
fn only_the_full_id_of_a_commit_in_the_repository_is_accepted() {
    let place = Place::new("unknown");
    place.write(&[ORDER]);
    let id = place.commit();
    place.git(&["tag", "-a", "v1", "-m", "v1"]);
    let tag = place.git(&["rev-parse", "v1"]);
    let tree = place.git(&["rev-parse", "HEAD^{tree}"]);

    let unknown = place.refused(&["--revision", UNKNOWN]);
    assert!(unknown.starts_with("REVISION_NOT_FOUND: "), "{unknown}");
    for name in ["main", "HEAD", &id[..12], &id.to_uppercase(), ""] {
        let said = place.refused(&["--revision", name]);
        assert!(said.starts_with("REVISION_INVALID: "), "{name}: {said}");
    }
    let said = place.refused(&["--revision", &tag]);
    assert!(said.contains(&format!("of its commit, {id}.")), "{said}");
    place.refused(&["--revision", &tree]);
    let said = place.refused(&["--revision", &id, "--ref", "a\nb"]);
    assert!(said.starts_with("REFERENCE_INVALID: "), "{said}");
    assert!(!place.store().exists(), "a refusal makes no store");

    place.index(&id, &[]);
    place.write(&[CART]);
    let next = place.commit();
    let said = place.refused(&["--revision", &next, "--previous", UNKNOWN]);
    assert!(said.starts_with("REVISION_NOT_FOUND: "), "{said}");
    assert_eq!(place.application(&[])["revision"], id);
    assert_eq!(place.history().len(), 1);
    place.assert_nothing_left();
}

#[test]
fn the_same_revision_again_changes_nothing_and_says_so() {
    let place = Place::new("again");
    place.write(&[ORDER]);
    let id = place.commit();
    let first = place.index(&id, &["--ref", "main"]);
    let bytes = std::fs::read(place.store()).expect("store");

    let again = place.index(&id, &["--ref", "other"]);
    assert_eq!(again["unchanged"], true);
    assert_eq!(again["ref"], "main", "the answer is what the store holds");
    assert_eq!(again["manifest_sha256"], first["manifest_sha256"]);
    assert_eq!(std::fs::read(place.store()).expect("store"), bytes);
    assert_eq!(place.history().len(), 1);
}

#[test]
fn an_index_of_another_indexer_version_is_built_again() {
    let place = Place::new("indexer");
    place.write(&[ORDER]);
    let id = place.commit();
    place.index(&id, &[]);
    {
        let mut store = KnowledgeStore::open(place.store()).expect("store");
        let mut manifest = store
            .get_manifest("shop", GraphNamespace::Application, APP_SCOPE_VERSION)
            .expect("readable")
            .expect("a manifest");
        manifest.metadata["indexer_version"] = json!("0");
        store
            .publish_manifest(&manifest.with_computed_digest())
            .expect("published");
    }
    let graph = place.application(&["--expect", &id]);
    assert_eq!(graph["current"], false);
    assert_eq!(graph["reasons"], json!(["indexer_changed"]));

    assert_eq!(place.index(&id, &[])["unchanged"], false);
    assert_eq!(place.application(&["--expect", &id])["current"], true);
}

#[test]
fn history_lists_added_changed_and_removed_files() {
    let place = Place::new("history");
    place.write(&[ORDER, CART]);
    let first = place.commit();
    place.write(&[NEW_ORDER, ("app/Coupon.php", "<?php\nclass Coupon {}\n")]);
    std::fs::remove_file(place.repo().join(CART.0)).expect("removed");
    let second = place.commit();
    place.write(&[("README.md", "Shop\n")]);
    let third = place.commit();

    place.index(&first, &["--ref", "main"]);
    let answer = place.index(&second, &["--ref", "main"]);
    assert_eq!(answer["previous_revision"], first);
    assert_eq!(
        answer["changes"],
        json!({"added": 1, "changed": 1, "removed": 1})
    );
    let expected = json!([
        {"path": "app/Cart.php", "change": "removed", "before_sha256": sha(CART.1), "after_sha256": null},
        {"path": "app/Coupon.php", "change": "added", "before_sha256": null, "after_sha256": sha("<?php\nclass Coupon {}\n")},
        {"path": "app/Order.php", "change": "changed", "before_sha256": sha(ORDER.1), "after_sha256": sha(NEW_ORDER.1)},
    ]);
    let change = &place.history()[0];
    assert_eq!(change["from_revision"], first);
    assert_eq!(change["to_revision"], second);
    assert_eq!(change["ref"], "main");
    assert_eq!(change["files"], expected);
    assert_eq!(change["files_truncated"], false);

    // The commit changed no indexed file, and the index still moved to it.
    place.index(&third, &[]);
    let last = &place.application(&[])["last_change"];
    assert_eq!(last["to_revision"], third);
    assert_eq!(
        [&last["added"], &last["changed"], &last["removed"]],
        [&json!(0); 3]
    );

    // The store holds the third commit. The comparison is with the first, read from Git.
    place.index(&second, &["--previous", &first]);
    let changes = place.history();
    assert_eq!(changes.len(), 4);
    assert_eq!(changes[0]["from_revision"], first);
    assert_eq!(changes[0]["files"], expected);

    let (_, short) = place.knowledge(&["history", "--limit", "1", "--files", "2"]);
    assert_eq!(short["changes"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        short["changes"][0]["files"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(short["changes"][0]["files_truncated"], true);
    place.assert_nothing_left();
}

#[test]
fn an_index_that_fails_on_the_way_keeps_the_old_one() {
    let place = Place::new("failure");
    place.write(&[ORDER]);
    let first = place.commit();
    place.write(&[NEW_ORDER, CART]);
    let second = place.commit();
    place.index(&first, &[]);
    rusqlite::Connection::open(place.store())
        .and_then(|conn| {
            conn.execute_batch(
                "CREATE TRIGGER broken BEFORE INSERT ON source_history
                 BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
            )
        })
        .expect("trigger");

    let said = place.refused(&["--revision", &second]);
    assert!(said.contains("the disk is full"), "{said}");
    assert_eq!(place.indexed(), digests(&[ORDER]));
    assert_eq!(place.application(&["--expect", &first])["current"], true);
    assert_eq!(place.index(&first, &[])["unchanged"], true);
    place.assert_nothing_left();
}

/// A checkout would give the files other bytes than the commit has.
#[test]
fn attributes_in_the_commit_do_not_change_what_is_indexed() {
    let place = Place::new("attributes");
    let order = "<?php\n// $Id$\nclass Order {}\n";
    place.write(&[
        ("app/Order.php", order),
        (
            ".gitattributes",
            "*.php text eol=crlf ident working-tree-encoding=UTF-16\n",
        ),
    ]);
    // Without a clean filter on the way in, the commit has the bytes above.
    place.git(&[
        "-c",
        "core.attributesFile=/dev/null",
        "add",
        ".gitattributes",
    ]);
    let blob = place.git(&["hash-object", "-w", "--no-filters", "app/Order.php"]);
    let entry = format!("100644,{blob},app/Order.php");
    place.git(&["update-index", "--add", "--cacheinfo", &entry]);
    place.git(&["commit", "-q", "-m", "bytes"]);
    let id = place.git(&["rev-parse", "HEAD"]);

    place.index(&id, &[]);
    assert_eq!(place.indexed(), digests(&[("app/Order.php", order)]));
}

#[test]
fn a_workspace_below_the_top_indexes_that_directory_of_the_commit() {
    let place = Place::new("directory");
    place.write(&[ORDER, ("backend/app/Cart.php", CART.1)]);
    let first = place.commit();
    place.git(&["rm", "-q", "-r", "backend"]);
    let without = place.commit();
    let backend = place.repo().join("backend");
    std::fs::create_dir_all(&backend).expect("directory");

    let index =
        |id: &str| place.knowledge_in(&backend, &["index", "application", "--revision", id]);
    assert_eq!(index(&first).1["unchanged"], false);
    assert_eq!(place.indexed(), digests(&[CART]));
    assert_eq!(place.application(&[])["directory"], "backend");
    let (code, answer) = index(&without);
    assert_eq!(code, 1);
    let said = answer["error"].as_str().expect("an error");
    assert!(said.starts_with("REVISION_DIRECTORY_MISSING: "), "{said}");
    // The whole commit is another index than its directory.
    assert_eq!(place.index(&first, &[])["unchanged"], false);
}

#[test]
fn without_a_revision_the_manifest_says_that_the_files_came_from_the_disk() {
    let place = Place::new("working-tree");
    place.write(&[ORDER]);
    let id = place.commit();
    let index = || place.knowledge(&["index", "application"]).1;

    let clean = index();
    assert_eq!(clean["revision"], id);
    assert_eq!(clean["source"], "working_tree");
    assert_eq!(clean["dirty"], false);
    place.write(&[CART]);
    assert_eq!(index()["dirty"], true);

    let graph = place.application(&["--expect", &id]);
    assert_eq!(graph["revision"], id);
    assert_eq!(graph["source"], "working_tree");
    assert_eq!(graph["dirty"], true);
    assert_eq!(graph["current"], false);
    assert_eq!(graph["reasons"], json!(["working_tree"]));

    // The commit itself is not indexed yet, although the revision is the same.
    let answer = place.index(&id, &[]);
    assert_eq!(answer["unchanged"], false);
    assert_eq!(
        answer["changes"],
        json!({"added": 0, "changed": 0, "removed": 1})
    );
    assert_eq!(place.history()[0]["from_source"], "working_tree");
}

#[test]
fn status_reads_and_never_writes() {
    let place = Place::new("status");
    place.write(&[ORDER]);
    let id = place.commit();
    let missing = place.application(&["--expect", &id]);
    assert_eq!(
        missing,
        json!({
            "status": "missing", "revision": null, "expected_revision": id, "current": false,
            "reasons": ["not_indexed"],
        })
    );
    assert_eq!(place.history(), Vec::<Value>::new());
    assert!(!place.store().exists(), "status makes no store");

    place.index(&id, &["--ref", "main"]);
    let listing = || {
        let mut names: Vec<_> = std::fs::read_dir(place.store().parent().expect("a parent"))
            .expect("directory")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        names.sort();
        (names, std::fs::read(place.store()).expect("store"))
    };
    let before = listing();
    let (code, status) = place.knowledge(&["status"]);
    assert_eq!(code, 0);
    assert_eq!(status["framework"], json!([]));
    assert_eq!(status["work"], json!([]));
    let graph = &status["application"];
    assert_eq!(graph["revision"], id);
    assert_eq!(graph["status"], "available");
    assert_eq!(graph["counts"]["files"], 1);
    assert!(graph["current"].is_null(), "nothing was expected");
    let time = graph["indexed_at"].as_str().expect("a time");
    assert!(time.starts_with("20") && time.ends_with("+00:00"), "{time}");
    assert_eq!(listing(), before);

    let other = place.application(&["--expect", UNKNOWN]);
    assert_eq!(other["current"], false);
    assert_eq!(other["reasons"], json!(["revision_changed"]));
    let (code, answer) = place.knowledge(&["status", "--expect", "main"]);
    assert_eq!((code, &answer["ok"]), (1, &json!(false)));

    std::fs::write(place.store(), "not a store").expect("damage");
    let (code, answer) = place.knowledge(&["status"]);
    assert_eq!((code, &answer["ok"]), (1, &json!(false)));
}

#[test]
fn options_without_a_meaning_are_usage_errors() {
    let place = Place::new("usage");
    for (args, message) in [
        (
            vec!["index", "application", "--ref", "main"],
            "--ref needs --revision.",
        ),
        (
            vec!["index", "application", "--previous", UNKNOWN],
            "--previous needs --revision.",
        ),
        (
            vec!["index", "work", "--revision", UNKNOWN],
            "--revision is only for knowledge index application.",
        ),
        (
            vec!["history", "--limit", "all"],
            "--limit must be a whole number.",
        ),
    ] {
        let output = place.run(&args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{stderr}");
        assert_eq!(stderr.lines().next(), Some(message));
    }
}
