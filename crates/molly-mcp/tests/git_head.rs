//! `git_head` asks the hardened git of the verifier: a `GIT_DIR` of the caller cannot point it at
//! another repository.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Set by the parent test: the child prints what `git_head` says about this project.
const PROBE: &str = "MOLLY_MCP_GIT_HEAD_PROBE";

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A repository with one empty commit whose message is `message`; gives the commit id.
fn repository(dir: &Path, message: &str) -> String {
    std::fs::create_dir_all(dir).expect("dir");
    git(dir, &["init", "-q"]);
    let tree = git(dir, &["mktree"]);
    let commit = git(dir, &["commit-tree", &tree, "-m", message]);
    git(dir, &["update-ref", "HEAD", &commit]);
    commit
}

#[test]
fn a_callers_git_dir_does_not_move_git_head() {
    if let Some(project) = std::env::var_os(PROBE) {
        let head = molly_mcp::readonly::git_head(Path::new(&project));
        println!("head={}", head.unwrap_or_default());
        return;
    }
    let root: PathBuf =
        std::env::temp_dir().join(format!("molly-mcp-git-head-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let project = repository(&root.join("project"), "project");
    let other = repository(&root.join("other"), "other");
    assert_ne!(project, other);

    let output = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "a_callers_git_dir_does_not_move_git_head",
            "--exact",
            "--nocapture",
        ])
        .env(PROBE, root.join("project"))
        .env("GIT_DIR", root.join("other/.git"))
        .output()
        .expect("child");
    let text = String::from_utf8_lossy(&output.stdout);
    let _ = std::fs::remove_dir_all(&root);
    assert!(text.contains(&format!("head={project}")), "{text}");
    assert!(!text.contains(&other), "{text}");
}
