//! Port of `src/Complexity/Support/Git.php` and `GitContext.php`.
//!
//! Every git call runs the `git` binary as a process with the same arguments PHP passes, at the
//! configured root, with `GIT_OPTIONAL_LOCKS=0` and a 120 second timeout. Nothing links libgit2,
//! so the output is git's own. A spawn failure or timeout counts as an exception in PHP, so a
//! preflight that hits one reports `git-not-found`.

use std::cell::OnceCell;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use molly_phpjson::Value;

use crate::clever_config::CleverConfig;
use crate::git_status::GitStatus;
use crate::php_text;
use crate::report_value::Object;

const TIMEOUT: Duration = Duration::from_secs(120);

/// The finished process of one git call.
struct GitOutput {
    successful: bool,
    stdout: Vec<u8>,
}

/// Branch, short sha and dirty state for the report envelope, PHP's `GitContext`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitContext {
    pub available: bool,
    pub branch: Option<String>,
    pub sha: Option<String>,
    pub dirty: Option<bool>,
}

/// A `git` output that cannot be written to a JSON report because it is not valid UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MalformedUtf8;

impl GitContext {
    /// The context of a root without usable git history.
    #[must_use]
    pub fn unavailable() -> Self {
        GitContext {
            available: false,
            branch: None,
            sha: None,
            dirty: None,
        }
    }

    /// The `git` object of the report: `available`, `branch`, `sha`, `dirty`, in that order.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Object::new()
            .with("available", Value::Bool(self.available))
            .with(
                "branch",
                self.branch.clone().map_or(Value::Null, Value::Str),
            )
            .with("sha", self.sha.clone().map_or(Value::Null, Value::Str))
            .with("dirty", self.dirty.map_or(Value::Null, Value::Bool))
            .build()
    }
}

/// The git process wrapper, memoizing the preflight for its root.
pub struct Git {
    root: String,
    preflight: OnceCell<(GitStatus, bool)>,
}

impl Git {
    #[must_use]
    pub fn new(config: &CleverConfig) -> Self {
        Git {
            root: config.root.clone(),
            preflight: OnceCell::new(),
        }
    }

    /// Cheap ordered checks: binary present, inside a work tree, at least one commit. Also
    /// records whether the clone is shallow. Memoized for the life of this value.
    pub fn preflight(&self) -> GitStatus {
        self.checked().0
    }

    /// Whether the repository is a shallow clone. False unless the preflight passed.
    pub fn is_shallow(&self) -> bool {
        self.checked().1
    }

    fn checked(&self) -> (GitStatus, bool) {
        *self.preflight.get_or_init(|| self.run_preflight())
    }

    fn run_preflight(&self) -> (GitStatus, bool) {
        let ran = |arguments: &[&str]| self.run(arguments);

        let Ok(version) = ran(&["--version"]) else {
            return (GitStatus::NotFound, false);
        };
        if !version.successful {
            return (GitStatus::NotFound, false);
        }

        match ran(&["rev-parse", "--is-inside-work-tree"]) {
            Ok(output) if output.successful => {}
            Ok(_) => return (GitStatus::NotARepo, false),
            Err(_) => return (GitStatus::NotFound, false),
        }

        match ran(&["rev-parse", "HEAD"]) {
            Ok(output) if output.successful => {}
            Ok(_) => return (GitStatus::NoCommits, false),
            Err(_) => return (GitStatus::NotFound, false),
        }

        match ran(&["rev-parse", "--is-shallow-repository"]) {
            Ok(output) => (
                GitStatus::Ok,
                output.successful && php_text::trim(&output.stdout) == b"true",
            ),
            Err(_) => (GitStatus::NotFound, false),
        }
    }

    /// Run `git log --no-merges --relative` with the extra arguments and return its raw output,
    /// or `None` on failure. `-c core.quotepath=off` keeps non-ASCII paths unescaped.
    pub fn log(&self, extra_arguments: &[&str]) -> Option<Vec<u8>> {
        let mut arguments = vec![
            "-c",
            "core.quotepath=off",
            "log",
            "--no-merges",
            "--relative",
        ];
        arguments.extend_from_slice(extra_arguments);

        match self.run(&arguments) {
            Ok(output) if output.successful => Some(output.stdout),
            _ => None,
        }
    }

    /// Branch, short sha and dirty state for the report envelope.
    ///
    /// # Errors
    ///
    /// [`MalformedUtf8`] when the branch or sha is not valid UTF-8, where PHP's `json_encode`
    /// would throw while writing the report.
    pub fn context(&self) -> Result<GitContext, MalformedUtf8> {
        if self.preflight() != GitStatus::Ok {
            return Ok(GitContext::unavailable());
        }

        let (Ok(branch), Ok(sha), Ok(status)) = (
            self.run(&["rev-parse", "--abbrev-ref", "HEAD"]),
            self.run(&["rev-parse", "--short", "HEAD"]),
            self.run(&["status", "--porcelain"]),
        ) else {
            return Ok(GitContext::unavailable());
        };

        if !branch.successful || !sha.successful {
            return Ok(GitContext::unavailable());
        }

        let text = |bytes: &[u8]| {
            String::from_utf8(php_text::trim(bytes).to_vec()).map_err(|_| MalformedUtf8)
        };

        Ok(GitContext {
            available: true,
            branch: Some(text(&branch.stdout)?),
            sha: Some(text(&sha.stdout)?),
            dirty: status
                .successful
                .then(|| !php_text::trim(&status.stdout).is_empty()),
        })
    }

    fn run(&self, arguments: &[&str]) -> Result<GitOutput, String> {
        let mut child = Command::new("git")
            .args(arguments)
            .current_dir(&self.root)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;

        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "git has no stdout".to_owned())?;
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let result = stdout.read_to_end(&mut bytes).map(|_| bytes);
            // The receiver is gone only after a timeout, when nobody wants the bytes.
            let _ = sender.send(result);
        });

        let outcome = receiver.recv_timeout(TIMEOUT);
        if outcome.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().map_err(|error| error.to_string());
        let _ = reader.join();

        let stdout = outcome
            .map_err(|_| "The git process timed out after 120 seconds.".to_owned())?
            .map_err(|error| error.to_string())?;

        Ok(GitOutput {
            successful: status?.success(),
            stdout,
        })
    }
}
