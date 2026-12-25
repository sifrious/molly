//! Helpers for `demo_cli.rs` and `bloom_contract.rs`: temporary Git checkouts, the real
//! `molly-core` binary in a clean environment, and the PHP sources these commands mirror.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use sha2::{Digest as _, Sha256};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// The repository root.
pub fn repo_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// A temporary directory that is removed when it goes out of scope.
pub struct Temp {
    pub path: PathBuf,
}

impl Temp {
    pub fn new(label: &str) -> Self {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().canonicalize().expect("temp dir");
        let path = base.join(format!("molly-{label}-{}-{number}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");

        Self { path }
    }

    pub fn join(&self, relative: &str) -> PathBuf {
        self.path.join(relative)
    }

    pub fn text(&self) -> &str {
        self.path.to_str().expect("utf-8 path")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Environment variables that point Git or Laravel somewhere else.
fn leaked(name: &str) -> bool {
    name.starts_with("DB_") || name.starts_with("SLACK_DB_") || name.starts_with("GIT_")
}

/// `git <args>` in `dir`, which must succeed.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    command.args([
        "-c",
        "user.name=Molly Test",
        "-c",
        "user.email=molly@example.com",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "init.defaultBranch=main",
    ]);
    for (name, _) in std::env::vars_os() {
        if leaked(&name.to_string_lossy()) {
            command.env_remove(name);
        }
    }
    let output = command
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A Git checkout with one commit holding `.gitignore` (`/vendor/`) and `README.md`.
pub fn checkout(label: &str) -> Temp {
    let temp = Temp::new(label);
    std::fs::write(temp.join(".gitignore"), "/vendor/\n").expect(".gitignore");
    std::fs::write(temp.join("README.md"), "# Demo\n").expect("README.md");
    git(&temp.path, &["init", "-q"]);
    git(&temp.path, &["add", "."]);
    git(&temp.path, &["commit", "-q", "-m", "Start"]);

    temp
}

/// `molly-core <args>` in `cwd`, with `MOLLY_HOME` in `home` and `envs` set.
pub fn molly(cwd: &Path, home: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_molly-core"));
    for (name, _) in std::env::vars_os() {
        if leaked(&name.to_string_lossy()) {
            command.env_remove(name);
        }
    }
    command
        .args(args)
        .current_dir(cwd)
        .env("MOLLY_HOME", home)
        .env_remove("NO_COLOR");
    for (name, value) in envs {
        command.env(name, value);
    }

    command.output().expect("molly-core runs")
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn mode(path: &Path) -> u32 {
    std::fs::metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

/// `src/Console/MollyDemoCommand.php`.
pub fn demo_command_source() -> String {
    std::fs::read_to_string(repo_root().join("src/Console/MollyDemoCommand.php"))
        .expect("MollyDemoCommand.php")
}

/// The body of the `<<<'PHP'` nowdoc that follows `marker` in the PHP source. The closing
/// `PHP);` is at the start of its line, so nothing is unindented.
pub fn nowdoc_after(source: &str, marker: &str) -> String {
    let after = &source[source.find(marker).expect("the marker")..];
    let start = after.find("<<<'PHP'\n").expect("a nowdoc") + "<<<'PHP'\n".len();
    let end = after[start..].find("\nPHP);").expect("its end");

    after[start..start + end].to_owned()
}

/// The value of `public const NAME = '...';` in the PHP source.
pub fn php_const(source: &str, name: &str) -> String {
    let marker = format!("public const {name} = '");
    let start = source.find(&marker).expect("the constant") + marker.len();
    let end = source[start..].find("';").expect("its end");

    source[start..start + end].to_owned()
}

/// Whether `php` runs; prints why a live check is skipped when it does not.
pub fn php_runs(test: &str) -> bool {
    let runs = Command::new("php")
        .arg("-v")
        .output()
        .is_ok_and(|output| output.status.success());
    if !runs {
        eprintln!("SKIPPED the live PHP part of {test}: php is not on PATH");
    }

    runs
}
