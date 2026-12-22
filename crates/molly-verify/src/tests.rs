//! What the verifier reads of the protected files.

use crate::outcome::Stop;
use crate::scope::protected_changes;
use crate::{Request, Task, git, scratch_dir};

mod given;
mod php;

/// A patch of a protected file is refused for its path before, so no patch gets this far. It is
/// the last look at these files before a command runs.
#[test]
fn a_protected_file_that_is_not_as_it_was_at_the_base_is_named() {
    let scratch = scratch_dir("protected");
    let (repo, workspace) = (scratch.join("repo"), scratch.join("workspace"));
    std::fs::create_dir_all(&repo).expect("mkdir");
    for name in ["changed", "gone", "kept", "link", "open"] {
        std::fs::write(repo.join(name), name).expect("write");
    }
    let run = |step: &[&str]| git(&repo, step).expect("git").trim().to_owned();
    let commit = || {
        run(&["add", "-A"]);
        let person = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        let quiet = ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "t"];
        run(&[&person[..], &quiet].concat());
        run(&["rev-parse", "HEAD"])
    };
    run(&["init", "-q"]);
    let base = commit();
    // The branch went on after the base. Only the base counts.
    std::fs::write(repo.join("changed"), "altered").expect("write");
    commit();
    let path = workspace.to_string_lossy();
    run(&["worktree", "add", "-q", "--detach", &path, &base]);
    let task = Task {
        id: "t".to_owned(),
        authorized_files: Vec::new(),
        protected: ["changed", "gone", "kept", "link"]
            .map(str::to_owned)
            .to_vec(),
        required_tests: None,
        verification: Vec::new(),
    };
    let request = Request {
        repo: &repo,
        frozen_base: &base,
        candidate_base: &base,
        diff: b"",
        task: &task,
        scratch: &scratch,
        tools: &crate::NO_TOOLS,
    };
    assert_eq!(protected_changes(&request, &workspace), Ok(4));

    std::fs::write(workspace.join("changed"), "altered").expect("write");
    std::fs::write(workspace.join("open"), "other").expect("write");
    std::fs::remove_file(workspace.join("gone")).expect("remove");
    std::fs::remove_file(workspace.join("link")).expect("remove");
    std::os::unix::fs::symlink(repo.join("link"), workspace.join("link")).expect("link");
    assert_eq!(
        protected_changes(&request, &workspace),
        Err(Stop::fail(
            ["changed", "gone", "link"]
                .map(|name| format!("protected_changed: {name}"))
                .to_vec()
        ))
    );
    let _ = std::fs::remove_dir_all(&scratch);
}
