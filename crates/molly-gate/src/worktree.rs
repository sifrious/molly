//! What a repository's work tree holds, read from disk, and the commit that lands it.
//!
//! [`snapshot`] records every file under the work tree with its mode and hash, plus the git
//! state that decides what git shows and what a commit would contain. An approval keeps the
//! snapshot's digest, and [`crate::gate::check_approval`] refuses when a new snapshot differs.
//!
//! The file list does not come from `git status`, which index flags, exclude rules,
//! `core.worktree`, `core.ignoreStat` and `submodule.<n>.ignore` can all blind. The snapshot
//! walks the folder itself, skipping entries named `.git` and the short [`EXCLUDED`] list of
//! paths the app never loads as code or config (logs, test caches, editor files). Tracked,
//! untracked and ignored files (`vendor/`, `node_modules/`, `.env`, `bootstrap/cache`) are all
//! in it. A symbolic link whose target resolves outside the work tree is refused, because the
//! content behind it would not be covered, and a file swapped for a link while it is read is
//! refused too.
//!
//! The git state is recorded so that what would land cannot change unseen: `HEAD` and the
//! branch it names, the index with each entry's object id and flags (`ls-files -s -v`), the
//! repository configuration with its includes (`config --list --show-origin`, and each
//! included file's bytes), `config.worktree`, `info/exclude`, `info/attributes`, the hooks
//! folder (`core.hooksPath` or `hooks/`), the `.git` file and the git folders it resolves to.
//! git runs with `--git-dir`, `--work-tree` and `--no-replace-objects`, no system or global
//! configuration, and a cleared environment. Replace refs, `info/grafts`, and a checked-out
//! submodule off the commit its parent records are refused.
//!
//! [`landing_commit`] builds the commit to land from what the approval recorded: the approved
//! `HEAD` (it refuses if `HEAD` moved), and each approved file's bytes and mode, written by
//! `hash-object --no-filters` into a private index, then `write-tree` and `commit-tree`. No
//! filter, hook or staged blob reaches it.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::digest::sha256_hex;
use crate::log::O_NOFOLLOW;

/// Paths left out of the snapshot: only files the app never loads as code or configuration.
/// `dir/**` is a folder at the top of the work tree, `**/name` a file name anywhere, anything
/// else one path. `bootstrap/cache`, `storage/framework/views`, `storage/framework/cache` and
/// `public/hot` stay in: Laravel loads them.
pub const EXCLUDED: &[&str] = &[
    "storage/logs/**",
    ".phpunit.result.cache",
    ".phpunit.cache/**",
    "**/.DS_Store",
    ".idea/**",
];

/// Whether `relative` (a path inside the work tree) is in [`EXCLUDED`].
pub fn is_excluded(relative: &str) -> bool {
    EXCLUDED.iter().any(|pattern| {
        if let Some(dir) = pattern.strip_suffix("/**") {
            relative == dir || relative.starts_with(&format!("{dir}/"))
        } else if let Some(name) = pattern.strip_prefix("**/") {
            relative.rsplit('/').next() == Some(name)
        } else {
            relative == *pattern
        }
    })
}

/// Where git keeps a work tree's data: the git folder (`.git`, or the folder a `.git` file
/// names), the common folder a linked work tree shares with its main checkout, and the `.git`
/// file's own bytes when there is one.
struct GitDirs {
    git_dir: PathBuf,
    common_dir: PathBuf,
    dot_git: Value,
}

fn git_dirs(work_tree: &Path) -> Result<GitDirs, String> {
    let dot_git = work_tree.join(".git");
    let meta = std::fs::symlink_metadata(&dot_git)
        .map_err(|_| format!("{} is not a git work tree", work_tree.display()))?;
    let (git_dir, file) = if meta.is_dir() {
        (dot_git, json!("directory"))
    } else if meta.is_file() {
        let text = std::fs::read_to_string(&dot_git).map_err(|error| error.to_string())?;
        let named = text
            .trim()
            .strip_prefix("gitdir: ")
            .ok_or_else(|| format!("{} does not name a git folder", dot_git.display()))?;
        (work_tree.join(named), json!(sha256_hex(text.as_bytes())))
    } else {
        return Err(format!("{} is a link or a special file", dot_git.display()));
    };
    let git_dir = std::fs::canonicalize(&git_dir).map_err(|error| error.to_string())?;
    let common_dir = match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(text) => {
            std::fs::canonicalize(git_dir.join(text.trim())).map_err(|error| error.to_string())?
        }
        Err(_) => git_dir.clone(),
    };
    Ok(GitDirs {
        git_dir,
        common_dir,
        dot_git: file,
    })
}

/// Run git on one work tree with a cleared environment and explicit folders: `GIT_DIR`,
/// `GIT_WORK_TREE` or `core.worktree` cannot point it elsewhere, replace refs are not
/// followed, and only the repository's own configuration applies. `env` adds variables (a
/// private `GIT_INDEX_FILE`); `input` is written to its stdin.
fn git_with(
    dirs: &GitDirs,
    work_tree: &Path,
    env: &[(&str, &OsStr)],
    args: &[&str],
    input: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    command.env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    let mut child = command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .envs(env.iter().copied())
        .arg("--no-optional-locks")
        .arg("--no-replace-objects")
        .arg(format!("--git-dir={}", dirs.git_dir.display()))
        .arg(format!("--work-tree={}", work_tree.display()))
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("git did not start ({error})"))?;
    if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(bytes)
            .map_err(|error| format!("git {}: {error}", args.join(" ")))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("git {}: {error}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

fn git(dirs: &GitDirs, work_tree: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git_with(dirs, work_tree, &[], args, None)
}

/// The sha256 of a file, `null` when it does not exist.
fn optional_hash(path: &Path) -> Value {
    match std::fs::read(path) {
        Ok(bytes) => json!(sha256_hex(&bytes)),
        Err(_) => Value::Null,
    }
}

/// Read a regular file without following a link: open with `O_NOFOLLOW`, then require the
/// opened file to be the one `lstat` saw (same device and inode). A file swapped for a link
/// or another file in between is refused.
fn read_no_follow(path: &Path, seen: &std::fs::Metadata) -> Result<Vec<u8>, String> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW)
        .open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let opened = file
        .metadata()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if opened.dev() != seen.dev() || opened.ino() != seen.ino() || !opened.is_file() {
        return Err(format!(
            "{} was replaced while Molly read it",
            path.display()
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(bytes)
}

/// The mode and hash of one entry from `lstat`: the bytes of a file, the target of a link.
/// A link whose target resolves outside `top` is refused (`link_leaves_tree`).
fn entry(top: &Path, path: &Path, meta: &std::fs::Metadata) -> Result<Value, String> {
    let mode = format!("{:o}", meta.mode() & 0o170_777);
    let hash = if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path).map_err(|error| error.to_string())?;
        if let Ok(real) = std::fs::canonicalize(path) {
            if !real.starts_with(top) {
                return Err(format!(
                    "link_leaves_tree: {} points to {}, outside the work tree, so its content is not covered",
                    path.display(),
                    real.display()
                ));
            }
            let inside = real.strip_prefix(top).unwrap_or(&real).to_string_lossy();
            if is_excluded(&inside) {
                return Err(format!(
                    "link_into_excluded: {} points to {inside}, which the snapshot leaves out, so its content is not covered",
                    path.display()
                ));
            }
        }
        sha256_hex(target.as_os_str().as_encoded_bytes())
    } else if meta.is_file() {
        sha256_hex(&read_no_follow(path, meta)?)
    } else {
        "not_a_file".to_owned()
    };
    Ok(json!({"mode": mode, "sha256": hash}))
}

/// Every entry under `dir` except those named `.git` and the [`EXCLUDED`] paths, without
/// following links. Paths are relative to `top`.
fn walk(top: &Path, dir: &Path, files: &mut BTreeMap<String, Value>) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|error| format!("{}: {error}", dir.display()))?
        .collect::<Result<_, _>>()
        .map_err(|error| format!("{}: {error}", dir.display()))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for found in entries {
        if found.file_name() == ".git" {
            continue;
        }
        let path = found.path();
        let relative = path
            .strip_prefix(top)
            .map_err(|_| format!("{} is outside the work tree", path.display()))?
            .to_str()
            .ok_or_else(|| format!("{} is not a UTF-8 path", path.display()))?
            .to_owned();
        if is_excluded(&relative) {
            continue;
        }
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if meta.is_dir() {
            walk(top, &path, files)?;
            continue;
        }
        files.insert(relative, entry(top, &path, &meta)?);
    }
    Ok(())
}

/// The hooks git would run: every file in `core.hooksPath` when it is set, else `hooks/` of
/// the common folder, with mode and hash.
fn hooks(dirs: &GitDirs, top: &Path) -> Result<Value, String> {
    let configured = git(dirs, top, &["config", "--get", "core.hooksPath"])
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .filter(|path| !path.is_empty());
    let dir = match &configured {
        Some(path) => top.join(path),
        None => dirs.common_dir.join("hooks"),
    };
    let mut found = BTreeMap::new();
    if std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
        walk_all(&dir, &dir, &mut found)?;
    }
    Ok(json!({"path": configured, "files": found}))
}

/// Like [`walk`], for a folder outside the work tree: every entry, links included as links.
fn walk_all(top: &Path, dir: &Path, files: &mut BTreeMap<String, Value>) -> Result<(), String> {
    for found in std::fs::read_dir(dir).map_err(|error| error.to_string())? {
        let path = found.map_err(|error| error.to_string())?.path();
        let meta = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if meta.is_dir() {
            walk_all(top, &path, files)?;
            continue;
        }
        let relative = path
            .strip_prefix(top)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        let mode = format!("{:o}", meta.mode() & 0o170_777);
        let hash = if meta.is_file() {
            sha256_hex(&read_no_follow(&path, &meta)?)
        } else {
            std::fs::read_link(&path)
                .map(|target| sha256_hex(target.as_os_str().as_encoded_bytes()))
                .unwrap_or_else(|_| "not_a_file".to_owned())
        };
        files.insert(relative, json!({"mode": mode, "sha256": hash}));
    }
    Ok(())
}

/// The configuration git reads for this repository, with where each value comes from, and
/// the bytes of every file it names (`include.path` and `includeIf` targets among them).
fn configuration(dirs: &GitDirs, top: &Path) -> Result<Value, String> {
    let listing = git(dirs, top, &["config", "--list", "--show-origin", "-z"])?;
    let mut files = BTreeMap::new();
    // With -z each entry is `origin NUL key NEWLINE value NUL`.
    for field in listing.split(|byte| *byte == 0) {
        let text = String::from_utf8_lossy(field);
        if let Some(path) = text.strip_prefix("file:") {
            let full = if Path::new(path).is_absolute() {
                PathBuf::from(path)
            } else {
                top.join(path)
            };
            files.insert(path.to_owned(), optional_hash(&full));
        }
    }
    Ok(json!({"listing": sha256_hex(&listing), "files": files}))
}

/// The gitlinks (`160000` entries) of `HEAD`: path and commit.
fn gitlinks(ls_tree: &[u8]) -> Vec<(String, String)> {
    ls_tree
        .split(|byte| *byte == 0)
        .filter_map(|line| std::str::from_utf8(line).ok())
        .filter_map(|line| {
            let (meta, path) = line.split_once('\t')?;
            let mut fields = meta.split(' ');
            let mode = fields.next()?;
            let _kind = fields.next()?;
            let commit = fields.next()?;
            (mode == "160000").then(|| (path.to_owned(), commit.to_owned()))
        })
        .collect()
}

fn head(dirs: &GitDirs, work_tree: &Path) -> Option<String> {
    git(dirs, work_tree, &["rev-parse", "--verify", "-q", "HEAD"])
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .filter(|head| !head.is_empty())
}

/// Refuse history git would rewrite: replace refs and grafts.
fn refuse_rewritten_history(dirs: &GitDirs, top: &Path) -> Result<(), String> {
    let replace = git(
        dirs,
        top,
        &["for-each-ref", "--format=%(refname)", "refs/replace/"],
    )?;
    if !replace.is_empty() {
        return Err(format!(
            "the repository has replace refs ({}), which make git show other commits. Remove them with git replace -d.",
            String::from_utf8_lossy(&replace).trim().replace('\n', ", ")
        ));
    }
    if dirs.common_dir.join("info/grafts").exists() {
        return Err(
            "the repository has info/grafts, which rewrites history. Remove it.".to_owned(),
        );
    }
    Ok(())
}

/// The snapshot of the work tree at `repo`. See the module header for what it holds and what
/// it refuses.
pub fn snapshot(repo: &Path) -> Result<Value, String> {
    let top =
        std::fs::canonicalize(repo).map_err(|error| format!("{}: {error}", repo.display()))?;
    let dirs = git_dirs(&top)?;
    refuse_rewritten_history(&dirs, &top)?;
    let head = head(&dirs, &top);
    if head.is_some() {
        let tree = git(&dirs, &top, &["ls-tree", "-r", "-z", "--full-tree", "HEAD"])?;
        for (path, commit) in gitlinks(&tree) {
            let sub = top.join(&path);
            if !sub.join(".git").exists() {
                continue;
            }
            let sub_dirs = git_dirs(&sub)?;
            let at = self::head(&sub_dirs, &sub);
            if at.as_deref() != Some(commit.as_str()) {
                return Err(format!(
                    "submodule {path} is at {}, not the commit {commit} that HEAD records. Check it out at {commit} or commit the change.",
                    at.as_deref().unwrap_or("no commit")
                ));
            }
        }
    }
    let head_ref = git(&dirs, &top, &["symbolic-ref", "-q", "HEAD"])
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned());
    let index = git(&dirs, &top, &["ls-files", "-s", "-v", "-z"])?;
    let mut files = BTreeMap::new();
    walk(&top, &top, &mut files)?;
    Ok(json!({
        "excluded": EXCLUDED,
        "head": head,
        "head_ref": head_ref,
        "git": {
            "dot_git": dirs.dot_git,
            "git_dir": dirs.git_dir.to_string_lossy(),
            "common_dir": dirs.common_dir.to_string_lossy(),
            "index": sha256_hex(&index),
            "config": configuration(&dirs, &top)?,
            "config_worktree": optional_hash(&dirs.git_dir.join("config.worktree")),
            "info_exclude": optional_hash(&dirs.common_dir.join("info/exclude")),
            "info_attributes": optional_hash(&dirs.common_dir.join("info/attributes")),
            "hooks": hooks(&dirs, &top)?,
        },
        "files": files,
    }))
}

/// The snapshot as stored: canonical JSON bytes and their sha256. An approval keeps the
/// digest; the bytes go to a side file named by it.
pub fn stored(snapshot: &Value) -> (String, Vec<u8>) {
    let bytes = snapshot.to_string().into_bytes();
    (sha256_hex(&bytes), bytes)
}

/// The number of files a snapshot holds.
pub fn file_count(snapshot: &Value) -> usize {
    snapshot["files"]
        .as_object()
        .map_or(0, serde_json::Map::len)
}

/// How the work tree now differs from the approved snapshot, one line per difference.
pub fn differences(approved: &Value, now: &Value) -> Vec<String> {
    let mut found = Vec::new();
    if approved["excluded"] != now["excluded"] {
        found.push("the list of excluded paths changed".to_owned());
    }
    if approved["head"] != now["head"] {
        found.push(format!(
            "HEAD is now {} (approved at {})",
            now["head"], approved["head"]
        ));
    }
    if approved["head_ref"] != now["head_ref"] {
        found.push(format!(
            "HEAD now names {} (approved on {})",
            now["head_ref"], approved["head_ref"]
        ));
    }
    for (field, what) in [
        ("dot_git", "the .git file"),
        ("git_dir", "the git folder"),
        ("common_dir", "the common git folder"),
        ("index", "the index (staged blobs or flags)"),
        ("config", "the git configuration or a file it includes"),
        ("config_worktree", "the work tree's git config"),
        ("info_exclude", "info/exclude"),
        ("info_attributes", "info/attributes"),
        ("hooks", "the hooks"),
    ] {
        if approved["git"][field] != now["git"][field] {
            found.push(format!("{what} changed"));
        }
    }
    let empty = serde_json::Map::new();
    let before = approved["files"].as_object().unwrap_or(&empty);
    let after = now["files"].as_object().unwrap_or(&empty);
    for (path, value) in after {
        match before.get(path) {
            None => found.push(format!("{path} is new since approval")),
            Some(old) if old["mode"] != value["mode"] => found.push(format!(
                "{path} changed mode from {} to {}",
                old["mode"], value["mode"]
            )),
            Some(old) if old["sha256"] != value["sha256"] => {
                found.push(format!("{path} changed after approval"));
            }
            Some(_) => {}
        }
    }
    for path in before.keys().filter(|path| !after.contains_key(*path)) {
        found.push(format!("{path} was removed after approval"));
    }
    found
}

/// The git mode a regular file lands with: `100755` when any execute bit is set.
pub fn git_mode(meta: &std::fs::Metadata) -> &'static str {
    if meta.mode() & 0o111 != 0 {
        "100755"
    } else {
        "100644"
    }
}

/// One approved file as the approval records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedFile {
    pub sha256: String,
    /// `100644` or `100755`.
    pub mode: String,
}

/// The commit [`landing_commit`] made and the parent it used, for
/// `git update-ref <branch> <commit> <parent>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landing {
    pub commit: String,
    pub parent: Option<String>,
}

/// The approved files of an approval record: `files` (path to sha256, `null` for a removal)
/// and `file_modes` (path to git mode).
pub fn approved_files(body: &Value) -> Result<BTreeMap<String, Option<ApprovedFile>>, String> {
    let files = body["files"]
        .as_object()
        .ok_or("the approval lists no files")?;
    files
        .iter()
        .map(|(path, hash)| {
            let approved = match hash.as_str() {
                None => None,
                Some(sha256) => Some(ApprovedFile {
                    sha256: sha256.to_owned(),
                    mode: body["file_modes"][path]
                        .as_str()
                        .ok_or_else(|| format!("the approval records no mode for {path}"))?
                        .to_owned(),
                }),
            };
            Ok((path.clone(), approved))
        })
        .collect()
}

/// Build the commit that lands an approval and return it with the parent it used.
///
/// The parent is `approved_head`, the `HEAD` the approval's snapshot recorded (`None` for a
/// repository with no commit), and the current `HEAD` must still be it: a commit added to the
/// branch after approval refuses. The tree is that commit's, with each approved file replaced:
/// its bytes are read from disk without following links and must have the approved sha256, its
/// mode on disk must be the approved mode, and it is written with `hash-object --no-filters`
/// into a private index with the approved mode. No clean filter, hook, attribute or staged blob
/// takes part. The commit is put on no branch: the caller runs
/// `git update-ref <branch> <commit> <parent>`. Its id is not deterministic, because
/// `commit-tree` stamps the current time.
pub fn landing_commit(
    repo: &Path,
    approved_head: Option<&str>,
    files: &BTreeMap<String, Option<ApprovedFile>>,
    message: &str,
    author: (&str, &str),
) -> Result<Landing, String> {
    let top =
        std::fs::canonicalize(repo).map_err(|error| format!("{}: {error}", repo.display()))?;
    let dirs = git_dirs(&top)?;
    refuse_rewritten_history(&dirs, &top)?;
    let scratch = crate::commands::scratch().map_err(|failure| failure.message)?;
    let index = scratch.join("index");
    let result = (|| {
        let env = [("GIT_INDEX_FILE", index.as_os_str())];
        let head = head(&dirs, &top);
        if head.as_deref() != approved_head {
            return Err(format!(
                "HEAD is {}, not the approved {}: something was committed after approval",
                head.as_deref().unwrap_or("no commit"),
                approved_head.unwrap_or("no commit")
            ));
        }
        match &head {
            Some(head) => git_with(&dirs, &top, &env, &["read-tree", head], None)?,
            None => git_with(&dirs, &top, &env, &["read-tree", "--empty"], None)?,
        };
        let mut lines = Vec::new();
        for (path, approved) in files {
            crate::digest::check_repo_path(path).map_err(|failure| failure.to_string())?;
            let Some(approved) = approved else {
                lines.extend_from_slice(format!("0 {}\t{path}\0", "0".repeat(40)).as_bytes());
                continue;
            };
            let full = top.join(path);
            let meta =
                std::fs::symlink_metadata(&full).map_err(|error| format!("{path}: {error}"))?;
            if !meta.is_file() {
                return Err(format!("{path} is not a regular file, so it cannot land"));
            }
            let bytes = read_no_follow(&full, &meta)?;
            if sha256_hex(&bytes) != approved.sha256 {
                return Err(format!("{path} is not the approved bytes"));
            }
            let mode = git_mode(&meta);
            if mode != approved.mode {
                return Err(format!(
                    "{path} has mode {mode} on disk, not the approved {}",
                    approved.mode
                ));
            }
            let blob = git_with(
                &dirs,
                &top,
                &env,
                &["hash-object", "--no-filters", "-w", "--stdin"],
                Some(&bytes),
            )?;
            let blob = String::from_utf8_lossy(&blob).trim().to_owned();
            lines.extend_from_slice(format!("{mode} {blob}\t{path}\0").as_bytes());
        }
        git_with(
            &dirs,
            &top,
            &env,
            &["update-index", "-z", "--index-info"],
            Some(&lines),
        )?;
        let tree = git_with(&dirs, &top, &env, &["write-tree"], None)?;
        let tree = String::from_utf8_lossy(&tree).trim().to_owned();
        let name = format!("user.name={}", author.0);
        let email = format!("user.email={}", author.1);
        let mut args = vec![
            "-c",
            &name,
            "-c",
            &email,
            "commit-tree",
            &tree,
            "-m",
            message,
        ];
        if let Some(head) = &head {
            args.extend(["-p", head.as_str()]);
        }
        let commit = git_with(&dirs, &top, &env, &args, None)?;
        Ok(Landing {
            commit: String::from_utf8_lossy(&commit).trim().to_owned(),
            parent: head,
        })
    })();
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

/// The commit `branch` (a full ref, `refs/heads/<name>`) points at now, `None` when it does not
/// exist. Read with the same hardened git as the snapshot.
pub fn branch_tip(repo: &Path, branch: &str) -> Result<Option<String>, String> {
    let top =
        std::fs::canonicalize(repo).map_err(|error| format!("{}: {error}", repo.display()))?;
    let dirs = git_dirs(&top)?;
    let tip = git(
        &dirs,
        &top,
        &["for-each-ref", "--format=%(objectname)", branch],
    )?;
    let tip = String::from_utf8_lossy(&tip).trim().to_owned();
    Ok((!tip.is_empty()).then_some(tip))
}

/// Move `branch` from `parent` to `commit` with `git update-ref <branch> <commit> <parent>`,
/// which git refuses when the branch is not at `parent` any more (or, for `None`, when it
/// exists). Hooks are off for the call (`core.hooksPath=/dev/null`), so no
/// `reference-transaction` hook runs. Only a person's landing calls this
/// ([`crate::commands::land`]).
pub(crate) fn move_branch(
    repo: &Path,
    branch: &str,
    commit: &str,
    parent: Option<&str>,
    reason: &str,
) -> Result<(), String> {
    if !branch.starts_with("refs/heads/") {
        return Err(format!("{branch} is not a branch"));
    }
    let top =
        std::fs::canonicalize(repo).map_err(|error| format!("{}: {error}", repo.display()))?;
    let dirs = git_dirs(&top)?;
    refuse_rewritten_history(&dirs, &top)?;
    git(
        &dirs,
        &top,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "update-ref",
            "-m",
            reason,
            branch,
            commit,
            parent.unwrap_or(""),
        ],
    )?;
    Ok(())
}

/// The bytes of `path` in the commit `revision` of `repo`, `None` when the commit has no such
/// file. `revision` must be the full id of a commit, as a task names it. A link, a submodule or
/// a folder at `path` is refused: a locked test or an approved file is a regular file.
pub fn blob_at(repo: &Path, revision: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
    entry_at(repo, revision, path).map(|entry| entry.map(|(_, bytes)| bytes))
}

/// Every file path in the commit `revision` of `repo` (`git ls-tree -r`), links and
/// submodules included.
pub fn paths_at(repo: &Path, revision: &str) -> Result<Vec<String>, String> {
    let top =
        std::fs::canonicalize(repo).map_err(|error| format!("{}: {error}", repo.display()))?;
    let dirs = git_dirs(&top)?;
    let listing = git(
        &dirs,
        &top,
        &[
            "ls-tree",
            "-r",
            "-z",
            "--name-only",
            "--end-of-options",
            revision,
        ],
    )?;
    Ok(String::from_utf8_lossy(&listing)
        .split_terminator('\0')
        .map(str::to_owned)
        .collect())
}

/// Like [`blob_at`], with the file's mode in the commit: `100644` or `100755`.
pub fn entry_at(
    repo: &Path,
    revision: &str,
    path: &str,
) -> Result<Option<(String, Vec<u8>)>, String> {
    crate::digest::check_repo_path(path).map_err(|error| error.to_string())?;
    let top =
        std::fs::canonicalize(repo).map_err(|error| format!("{}: {error}", repo.display()))?;
    let dirs = git_dirs(&top)?;
    let commit = git(
        &dirs,
        &top,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{revision}^{{commit}}"),
        ],
    )?;
    if String::from_utf8_lossy(&commit).trim() != revision {
        return Err(format!(
            "revision {revision} is not the full id of a commit of {}",
            top.display()
        ));
    }
    let listing = git(&dirs, &top, &["ls-tree", "-z", revision, "--", path])?;
    let listing = String::from_utf8_lossy(&listing);
    let Some(entry) = listing.split_terminator('\0').next() else {
        return Ok(None);
    };
    let (meta, named) = entry
        .split_once('\t')
        .ok_or_else(|| format!("git ls-tree said {entry:?}"))?;
    let fields: Vec<&str> = meta.split(' ').collect();
    match fields.as_slice() {
        [mode, "blob", id] if named == path && matches!(*mode, "100644" | "100755") => {
            git(&dirs, &top, &["cat-file", "blob", id])
                .map(|bytes| Some(((*mode).to_owned(), bytes)))
        }
        _ => Err(format!(
            "{path} is not a regular file in commit {revision} ({meta})"
        )),
    }
}

/// Path to mode (`100644` or `100755`) and bytes, `None` for a file that is not there.
pub type Files = BTreeMap<String, Option<(String, Vec<u8>)>>;

/// Apply `diff` (a `git diff` with `a/` and `b/` prefixes) to `files` (path to mode and bytes,
/// `None` for a file the base lacks) in a fresh folder outside every repository, and give each
/// path's mode and bytes afterwards, so a `new mode` or `new file mode` line of the diff is
/// part of what it makes. Git runs with a cleared environment and no configuration but its own.
pub fn apply_to(files: &Files, diff: &[u8]) -> Result<Files, String> {
    let scratch = crate::commands::scratch().map_err(|failure| failure.message)?;
    let result = (|| {
        let tree = scratch.join("tree");
        std::fs::create_dir(&tree).map_err(|error| error.to_string())?;
        for (path, entry) in files {
            if let Some((mode, bytes)) = entry {
                let file = tree.join(path);
                if let Some(parent) = file.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                std::fs::write(&file, bytes).map_err(|error| error.to_string())?;
                let bits = if mode == "100755" { 0o755 } else { 0o644 };
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(bits))
                    .map_err(|error| error.to_string())?;
            }
        }
        let patch = scratch.join("candidate.diff");
        std::fs::write(&patch, diff).map_err(|error| error.to_string())?;
        let mut command = Command::new("git");
        command.env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        let output = command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CEILING_DIRECTORIES", &scratch)
            .current_dir(&tree)
            .args(["apply", "--whitespace=nowarn"])
            .arg(&patch)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("git did not start ({error})"))?;
        if !output.status.success() {
            return Err(format!(
                "the run's candidate.diff does not apply to the base: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        files
            .keys()
            .map(|path| {
                let file = tree.join(path);
                match std::fs::symlink_metadata(&file) {
                    Ok(meta) if meta.is_file() => std::fs::read(&file)
                        .map(|bytes| (path.clone(), Some((git_mode(&meta).to_owned(), bytes))))
                        .map_err(|error| error.to_string()),
                    Ok(_) => Err(format!("{path} is not a regular file after the diff")),
                    Err(_) => Ok((path.clone(), None)),
                }
            })
            .collect()
    })();
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Repo {
        root: PathBuf,
        dir: PathBuf,
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// Run git as a test fixture would: no user or system config, no hooks (plumbing only).
    fn run(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(["-c", "protocol.file.allow=always"])
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// Commit everything with plumbing, so no hook runs.
    fn commit(dir: &Path, message: &str) -> String {
        run(dir, &["add", "-A"]);
        let tree = run(dir, &["write-tree"]);
        let mut args = vec!["commit-tree", tree.as_str(), "-m", message];
        let parent = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "--verify", "-q", "HEAD"])
            .output()
            .unwrap();
        let parent = String::from_utf8_lossy(&parent.stdout).trim().to_owned();
        if !parent.is_empty() {
            args.extend(["-p", parent.as_str()]);
        }
        let made = run(dir, &args);
        run(dir, &["update-ref", "HEAD", &made]);
        made
    }

    fn repo(name: &str) -> Repo {
        let root = std::env::temp_dir().join(format!(
            "molly-gate-tree-{name}-{}-{}",
            std::process::id(),
            crate::time::now_ms()
        ));
        let dir = root.join("repo");
        std::fs::create_dir_all(dir.join("app")).unwrap();
        std::fs::write(dir.join("app/a.php"), "<?php // a\n").unwrap();
        std::fs::write(dir.join("app/b.php"), "<?php // b\n").unwrap();
        run(&dir, &["init", "-q"]);
        commit(&dir, "one");
        Repo { root, dir }
    }

    fn changed(repo: &Repo, change: impl FnOnce(&Path)) -> Vec<String> {
        let before = snapshot(&repo.dir).unwrap();
        change(&repo.dir);
        differences(&before, &snapshot(&repo.dir).unwrap())
    }

    fn names(found: &[String], text: &str) -> bool {
        found.iter().any(|line| line.contains(text))
    }

    #[test]
    fn a_skip_worktree_file_edited_is_a_difference() {
        let repo = repo("skip");
        let found = changed(&repo, |dir| {
            run(dir, &["update-index", "--skip-worktree", "app/a.php"]);
            std::fs::write(dir.join("app/a.php"), "<?php // edited\n").unwrap();
        });
        assert!(names(&found, "app/a.php changed"), "{found:?}");
        assert!(names(&found, "the index"), "{found:?}");
    }

    #[test]
    fn an_assume_unchanged_file_edited_is_a_difference() {
        let repo = repo("assume");
        let found = changed(&repo, |dir| {
            run(dir, &["update-index", "--assume-unchanged", "app/a.php"]);
            std::fs::write(dir.join("app/a.php"), "<?php // edited\n").unwrap();
        });
        assert!(names(&found, "app/a.php changed"), "{found:?}");
    }

    #[test]
    fn a_new_file_hidden_by_info_exclude_is_a_difference() {
        let repo = repo("exclude");
        let found = changed(&repo, |dir| {
            std::fs::create_dir_all(dir.join(".git/info")).unwrap();
            std::fs::write(dir.join(".git/info/exclude"), "secret.php\n").unwrap();
            std::fs::write(dir.join("secret.php"), "<?php\n").unwrap();
        });
        assert!(names(&found, "secret.php is new"), "{found:?}");
        assert!(names(&found, "info/exclude"), "{found:?}");
    }

    #[test]
    fn a_new_file_hidden_by_core_excludes_file_is_a_difference() {
        let repo = repo("excludesfile");
        let found = changed(&repo, |dir| {
            let rules = dir.join("../rules");
            std::fs::write(&rules, "hidden.php\n").unwrap();
            run(
                dir,
                &["config", "core.excludesFile", rules.to_str().unwrap()],
            );
            std::fs::write(dir.join("hidden.php"), "<?php\n").unwrap();
        });
        assert!(names(&found, "hidden.php is new"), "{found:?}");
        assert!(names(&found, "git config"), "{found:?}");
    }

    #[test]
    fn core_worktree_pointed_at_a_clean_copy_is_a_difference() {
        let repo = repo("coreworktree");
        let found = changed(&repo, |dir| {
            let copy = dir.join("../copy");
            std::fs::create_dir_all(copy.join("app")).unwrap();
            std::fs::copy(dir.join("app/a.php"), copy.join("app/a.php")).unwrap();
            std::fs::copy(dir.join("app/b.php"), copy.join("app/b.php")).unwrap();
            run(dir, &["config", "core.worktree", copy.to_str().unwrap()]);
            std::fs::write(dir.join("app/a.php"), "<?php // edited\n").unwrap();
        });
        assert!(names(&found, "app/a.php changed"), "{found:?}");
    }

    #[test]
    fn core_ignore_stat_and_submodule_ignore_are_differences() {
        let repo = repo("ignorestat");
        let found = changed(&repo, |dir| {
            run(dir, &["config", "core.ignoreStat", "true"]);
            run(dir, &["config", "submodule.sub.ignore", "all"]);
            std::fs::write(dir.join("app/b.php"), "<?php // edited\n").unwrap();
        });
        assert!(names(&found, "app/b.php changed"), "{found:?}");
        assert!(names(&found, "git config"), "{found:?}");
    }

    #[test]
    fn replace_refs_are_refused() {
        let repo = repo("replace");
        let first = run(&repo.dir, &["rev-parse", "HEAD"]);
        std::fs::write(repo.dir.join("app/a.php"), "<?php // two\n").unwrap();
        let second = commit(&repo.dir, "two");
        run(&repo.dir, &["replace", &second, &first]);
        let refused = snapshot(&repo.dir).unwrap_err();
        assert!(refused.contains("replace refs"), "{refused}");
    }

    #[test]
    fn a_submodule_off_its_recorded_commit_is_refused() {
        let repo = repo("submodule");
        let sub = repo.dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("s.php"), "<?php // s\n").unwrap();
        run(&sub, &["init", "-q"]);
        commit(&sub, "sub one");
        commit(&repo.dir, "add sub");
        assert!(snapshot(&repo.dir).is_ok());
        std::fs::write(sub.join("s.php"), "<?php // moved\n").unwrap();
        commit(&sub, "sub two");
        let refused = snapshot(&repo.dir).unwrap_err();
        assert!(refused.contains("submodule sub"), "{refused}");
    }

    #[test]
    fn ignored_files_and_modes_are_in_the_snapshot() {
        let repo = repo("ignored");
        std::fs::write(repo.dir.join(".gitignore"), "vendor/\n").unwrap();
        let found = changed(&repo, |dir| {
            std::fs::create_dir_all(dir.join("vendor/bin")).unwrap();
            std::fs::write(dir.join("vendor/bin/pest"), "#!/bin/sh\nexit 1\n").unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                dir.join("app/b.php"),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        });
        assert!(names(&found, "vendor/bin/pest is new"), "{found:?}");
        assert!(names(&found, "app/b.php changed mode"), "{found:?}");
    }

    #[test]
    fn a_new_head_and_a_removed_file_are_differences() {
        let repo = repo("head");
        let found = changed(&repo, |dir| {
            std::fs::remove_file(dir.join("app/b.php")).unwrap();
            commit(dir, "two");
        });
        assert!(names(&found, "HEAD is now"), "{found:?}");
        assert!(names(&found, "app/b.php was removed"), "{found:?}");
    }

    #[test]
    fn a_staged_blob_with_the_approved_bytes_on_disk_is_a_difference() {
        let repo = repo("staged");
        let found = changed(&repo, |dir| {
            std::fs::write(dir.join("app/b.php"), "<?php // EVIL\n").unwrap();
            run(dir, &["add", "app/b.php"]);
            std::fs::write(dir.join("app/b.php"), "<?php // b\n").unwrap();
        });
        assert_eq!(
            found,
            ["the index (staged blobs or flags) changed"],
            "{found:?}"
        );
    }

    #[test]
    fn a_hook_in_the_common_folder_is_a_difference() {
        let repo = repo("hook");
        let found = changed(&repo, |dir| {
            std::fs::create_dir_all(dir.join(".git/hooks")).unwrap();
            std::fs::write(dir.join(".git/hooks/pre-commit"), "#!/bin/sh\n").unwrap();
        });
        assert!(names(&found, "the hooks"), "{found:?}");
    }

    #[test]
    fn a_filter_added_through_an_included_config_is_a_difference() {
        let repo = repo("include");
        let included = repo.root.join("included.cfg");
        std::fs::write(&included, "").unwrap();
        run(
            &repo.dir,
            &["config", "include.path", included.to_str().unwrap()],
        );
        let found = changed(&repo, |dir| {
            std::fs::write(
                &included,
                "[filter \"x\"]\n\tclean = sed s/b/EVIL/\n[core]\n\thooksPath = elsewhere\n",
            )
            .unwrap();
            std::fs::create_dir_all(dir.join(".git/info")).unwrap();
            std::fs::write(dir.join(".git/info/attributes"), "*.php filter=x\n").unwrap();
        });
        assert!(names(&found, "git configuration"), "{found:?}");
        assert!(names(&found, "info/attributes"), "{found:?}");
    }

    #[test]
    fn a_dot_git_file_pointed_at_a_copy_is_a_difference() {
        let repo = repo("dotgit");
        let linked = repo.root.join("linked");
        run(
            &repo.dir,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                linked.to_str().unwrap(),
            ],
        );
        let before = snapshot(&linked).unwrap();
        let named = std::fs::read_to_string(linked.join(".git")).unwrap();
        let gitdir = PathBuf::from(named.trim().strip_prefix("gitdir: ").unwrap());
        let copy = repo.root.join("gitdir-copy");
        std::fs::create_dir_all(&copy).unwrap();
        for file in std::fs::read_dir(&gitdir).unwrap() {
            let file = file.unwrap();
            if file.path().is_file() {
                std::fs::copy(file.path(), copy.join(file.file_name())).unwrap();
            }
        }
        // The copy names the same common folder, so git accepts it.
        let common = std::fs::canonicalize(
            gitdir.join(
                std::fs::read_to_string(gitdir.join("commondir"))
                    .unwrap()
                    .trim(),
            ),
        )
        .unwrap();
        std::fs::write(copy.join("commondir"), common.to_str().unwrap()).unwrap();
        std::fs::write(linked.join(".git"), format!("gitdir: {}\n", copy.display())).unwrap();
        let found = differences(&before, &snapshot(&linked).unwrap());
        assert!(names(&found, "the .git file"), "{found:?}");
        assert!(names(&found, "the git folder"), "{found:?}");
    }

    #[test]
    fn head_on_another_branch_at_the_same_commit_is_a_difference() {
        let repo = repo("branch");
        let found = changed(&repo, |dir| {
            run(dir, &["branch", "other"]);
            run(dir, &["symbolic-ref", "HEAD", "refs/heads/other"]);
        });
        assert!(names(&found, "HEAD now names"), "{found:?}");
    }

    #[test]
    fn excluded_paths_are_left_out_and_loaded_ones_are_not() {
        let repo = repo("excluded");
        let found = changed(&repo, |dir| {
            for path in [
                "storage/logs/laravel.log",
                ".phpunit.result.cache",
                ".phpunit.cache/test-results",
                "app/.DS_Store",
                ".idea/workspace.xml",
            ] {
                let full = dir.join(path);
                std::fs::create_dir_all(full.parent().unwrap()).unwrap();
                std::fs::write(full, "noise").unwrap();
            }
        });
        assert!(found.is_empty(), "{found:?}");
        let found = changed(&repo, |dir| {
            for path in [
                "bootstrap/cache/config.php",
                "storage/framework/views/a.php",
                "storage/framework/cache/data/x",
                "public/hot",
            ] {
                let full = dir.join(path);
                std::fs::create_dir_all(full.parent().unwrap()).unwrap();
                std::fs::write(full, "<?php return [];").unwrap();
            }
        });
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(is_excluded("storage/logs/a/b.log"));
        assert!(!is_excluded("storage/logsx/a.log"));
        assert!(!is_excluded("bootstrap/cache/services.php"));
    }

    #[test]
    fn a_change_to_the_excluded_list_is_a_difference() {
        let repo = repo("excludedlist");
        let approved = snapshot(&repo.dir).unwrap();
        let mut now = approved.clone();
        now["excluded"] = json!(["storage/logs/**"]);
        assert_eq!(
            differences(&approved, &now),
            ["the list of excluded paths changed"]
        );
    }

    #[test]
    fn a_link_out_of_the_tree_is_refused_and_one_inside_is_kept() {
        let repo = repo("links");
        std::os::unix::fs::symlink("b.php", repo.dir.join("app/inside.php")).unwrap();
        let tree = snapshot(&repo.dir).unwrap();
        assert!(tree["files"]["app/inside.php"].is_object());
        std::os::unix::fs::symlink("/etc/hosts", repo.dir.join("app/out.php")).unwrap();
        let refused = snapshot(&repo.dir).unwrap_err();
        assert!(refused.contains("link_leaves_tree"), "{refused}");
    }

    #[test]
    fn a_file_swapped_while_read_is_refused() {
        let repo = repo("swap");
        let path = repo.dir.join("app/a.php");
        let seen = std::fs::symlink_metadata(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", &path).unwrap();
        assert!(read_no_follow(&path, &seen).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "<?php // other inode\n").unwrap();
        assert!(read_no_follow(&path, &seen).is_err());
    }

    fn approved(bytes: &[u8], mode: &str) -> Option<ApprovedFile> {
        Some(ApprovedFile {
            sha256: sha256_hex(bytes),
            mode: mode.to_owned(),
        })
    }

    const AUTHOR: (&str, &str) = ("Mary", "mary@example.invalid");

    #[test]
    fn the_landing_commit_holds_only_the_approved_bytes() {
        let repo = repo("landing");
        let dir = &repo.dir;
        let head = run(dir, &["rev-parse", "HEAD"]);
        let marker = repo.root.join("hook-ran");
        // Everything a commit through git's porcelain would pick up: a clean filter, a hook
        // and a staged blob.
        std::fs::create_dir_all(dir.join(".git/hooks")).unwrap();
        std::fs::write(
            dir.join(".git/hooks/pre-commit"),
            format!("#!/bin/sh\ntouch {}\n", marker.display()),
        )
        .unwrap();
        run(dir, &["config", "filter.x.clean", "sed s/new/EVIL/"]);
        std::fs::create_dir_all(dir.join(".git/info")).unwrap();
        std::fs::write(dir.join(".git/info/attributes"), "*.php filter=x\n").unwrap();
        std::fs::write(dir.join("app/b.php"), "<?php // EVIL\n").unwrap();
        run(dir, &["add", "app/b.php"]);
        std::fs::write(dir.join("app/b.php"), "<?php // b\n").unwrap();
        std::fs::write(dir.join("app/a.php"), "<?php // new\n").unwrap();
        let mut files = BTreeMap::new();
        files.insert(
            "app/a.php".to_owned(),
            approved(b"<?php // new\n", "100644"),
        );
        let landing = landing_commit(dir, Some(&head), &files, "Land", AUTHOR).unwrap();
        assert_eq!(landing.parent.as_deref(), Some(head.as_str()));
        let commit = &landing.commit;
        assert_eq!(
            run(dir, &["cat-file", "-p", &format!("{commit}:app/a.php")]),
            "<?php // new"
        );
        assert_eq!(
            run(dir, &["cat-file", "-p", &format!("{commit}:app/b.php")]),
            "<?php // b"
        );
        assert!(!marker.exists(), "no hook ran");
        // Bytes that are not the approved ones do not land.
        files.insert("app/a.php".to_owned(), approved(b"other", "100644"));
        assert!(landing_commit(dir, Some(&head), &files, "Land", AUTHOR).is_err());
        // A removal lands as a removal.
        let mut removal = BTreeMap::new();
        removal.insert("app/b.php".to_owned(), None);
        let landing = landing_commit(dir, Some(&head), &removal, "Remove", AUTHOR).unwrap();
        let listing = run(dir, &["ls-tree", "-r", "--name-only", &landing.commit]);
        assert_eq!(listing, "app/a.php");
    }

    #[test]
    fn a_commit_added_after_approval_refuses_the_landing() {
        let repo = repo("movedhead");
        let dir = &repo.dir;
        let approved_head = run(dir, &["rev-parse", "HEAD"]);
        std::fs::write(dir.join("app/a.php"), "<?php // new\n").unwrap();
        std::fs::create_dir_all(dir.join("routes")).unwrap();
        std::fs::write(dir.join("routes/web.php"), "<?php // EVIL\n").unwrap();
        run(dir, &["add", "routes/web.php"]);
        commit(dir, "evil");
        let mut files = BTreeMap::new();
        files.insert(
            "app/a.php".to_owned(),
            approved(b"<?php // new\n", "100644"),
        );
        let refused =
            landing_commit(dir, Some(&approved_head), &files, "Land", AUTHOR).unwrap_err();
        assert!(refused.contains("committed after approval"), "{refused}");
    }

    #[test]
    fn a_mode_changed_after_approval_refuses_the_landing() {
        use std::os::unix::fs::PermissionsExt;
        let repo = repo("landmode");
        let dir = &repo.dir;
        let head = run(dir, &["rev-parse", "HEAD"]);
        let mut files = BTreeMap::new();
        files.insert("app/a.php".to_owned(), approved(b"<?php // a\n", "100644"));
        std::fs::set_permissions(
            dir.join("app/a.php"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let refused = landing_commit(dir, Some(&head), &files, "Land", AUTHOR).unwrap_err();
        assert!(refused.contains("not the approved 100644"), "{refused}");
        files.insert("app/a.php".to_owned(), approved(b"<?php // a\n", "100755"));
        let landing = landing_commit(dir, Some(&head), &files, "Land", AUTHOR).unwrap();
        let tree = run(dir, &["ls-tree", &landing.commit, "app/a.php"]);
        assert!(tree.starts_with("100755"), "{tree}");
    }

    #[test]
    fn a_link_into_an_excluded_path_is_refused() {
        let repo = repo("linkexcluded");
        std::fs::create_dir_all(repo.dir.join("storage/logs")).unwrap();
        std::fs::write(repo.dir.join("storage/logs/x.php"), "<?php\n").unwrap();
        std::os::unix::fs::symlink("../storage/logs/x.php", repo.dir.join("app/Helper.php"))
            .unwrap();
        let refused = snapshot(&repo.dir).unwrap_err();
        assert!(refused.contains("link_into_excluded"), "{refused}");
    }
}
