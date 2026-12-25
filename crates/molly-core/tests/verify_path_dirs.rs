//! `molly-core verify` takes `verifier.path_dirs` from the settings file in the Molly home, and
//! from nowhere else: an entry it refuses stops the verification before any command runs, and an
//! entry it takes is recorded in the verdict. The Molly home is a temp folder.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@localhost",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Verify a one-line change with the Molly home holding `settings`; the verdict.
fn verify(label: &str, settings: &Value, tools: impl Fn(&Path)) -> Value {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let root = Temp(std::env::temp_dir().join(format!(
        "molly-verify-dirs-{label}-{}-{nanos}",
        std::process::id()
    )));
    let repo = root.0.join("repo");
    std::fs::create_dir_all(&repo).expect("repo");
    std::fs::write(repo.join("a.txt"), "a\n").expect("file");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(
        root.0.join("task.json"),
        json!({
            "id": "dirs", "authorized_files": ["a.txt"], "protected": [],
            "verification": [{"cmd": ["/bin/sh", "-c", "true"], "timeout_s": 30}]
        })
        .to_string(),
    )
    .expect("task");
    std::fs::write(
        root.0.join("candidate.diff"),
        "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n",
    )
    .expect("diff");
    let home = root.0.join("molly-home");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::write(home.join("settings.json"), settings.to_string()).expect("settings");
    tools(&root.0);
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .arg("verify")
        .arg("--repo")
        .arg(&repo)
        .args(["--base", &base, "--candidate-base", &base])
        .arg("--task")
        .arg(root.0.join("task.json"))
        .arg("--diff")
        .arg(root.0.join("candidate.diff"))
        .arg("--out")
        .arg(root.0.join("out"))
        .env("MOLLY_HOME", &home)
        .output()
        .expect("molly-core verify");
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)))
}

fn check<'a>(verdict: &'a Value, name: &str) -> Option<&'a Value> {
    verdict["checks"]
        .as_array()
        .and_then(|checks| checks.iter().find(|check| check["check"] == name))
}

#[test]
fn without_path_dirs_nothing_changes() {
    let verdict = verify("none", &json!({}), |_| {});
    assert!(check(&verdict, "path_dirs").is_none(), "{verdict}");
    assert_ne!(verdict["outcome"], "NOT_RUN", "{verdict}");
}

#[test]
fn a_named_directory_is_recorded_in_the_verdict() {
    let verdict = verify(
        "taken",
        &json!({"verifier": {"path_dirs": ["/usr/bin"]}}),
        |_| {},
    );
    assert_eq!(
        check(&verdict, "path_dirs").map(|check| &check["detail"]),
        Some(&json!(["/usr/bin"])),
        "{verdict}"
    );
}

#[test]
fn a_directory_others_may_write_stops_the_verification() {
    let open = std::env::temp_dir().join(format!("molly-open-tools-{}", std::process::id()));
    let verdict = verify(
        "refused",
        &json!({"verifier": {"path_dirs": [open.display().to_string()]}}),
        |_| {
            std::fs::create_dir_all(&open).expect("dir");
            std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).expect("mode");
        },
    );
    let _ = std::fs::remove_dir_all(&open);
    assert_eq!(verdict["outcome"], "NOT_RUN", "{verdict}");
    let blocker = verdict["blockers"][0].as_str().unwrap_or("");
    assert!(blocker.starts_with("path_dirs_refused: "), "{verdict}");
    assert!(
        verdict["commands"].as_array().is_none_or(Vec::is_empty),
        "{verdict}"
    );
}
