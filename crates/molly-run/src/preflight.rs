//! What a run checks about this machine before the model is asked (MME-9774, MME-9523,
//! MME-9359). A verdict should say something about the candidate, and not about the machine. So a
//! run first asks whether the commands of the task can run here at all. A check that fails ends the
//! run with `NOT_RUN` before the first model request, and the evidence names the code of each
//! failure. Nothing here repairs the machine, and nothing here runs code of the repository.
//!
//! The checks, in their order:
//!
//! 1. `paths`: the run directory, its `work/`, the evidence root and the temp directory, where the
//!    verifier makes its scratch directory, each take a new file. Code `path_unwritable`.
//! 2. `sandbox`: on macOS the program that applies the sandbox of the verifier is there. The
//!    verifier still tests its profile before any command runs. A run never turns the sandbox
//!    off. With `MOLLY_VERIFY_ALLOW_UNISOLATED=1`, and on other systems, the check is skipped and
//!    says why. Code `sandbox_unavailable`.
//! 3. `toolchain`: the program of each command is there and can run: `cargo` on the `PATH`, a
//!    program of `vendor/bin/` in the copy of `vendor/`, a script in the frozen base. A program
//!    of `vendor/bin/` whose first line names PHP needs `php` on the `PATH`, as new as
//!    `vendor/composer/platform_check.php` asks. Codes `toolchain_missing` and `command_missing`.
//! 4. `vendor`, 5. `vite` and 6. `database` ask about a PHP project, and only when a command
//!    runs a program from `vendor/bin/` ([`php`]). A task with `cargo` commands only is never
//!    asked about `vendor/`.
//! 7. `model`: right before the first warm-up or request of a process, Ollama lists the model of
//!    the workflow at `/api/tags`. An endpoint that answers with no list, such as a scripted model
//!    that only answers `/api/generate`, skips the check. Code `model_unavailable`.
//!
//! A run that fails a check concludes like any run that cannot ask the model: the journal has the
//! conclusion with the codes in `preflight`, `verdict.json` has the blockers and the whole report,
//! and `molly-core run` prints the codes and exits 3. A failed assertion of the candidate is
//! another matter. The verifier says `FAIL` about it, and the model gets to repair it.

pub(crate) mod php;

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use molly_verify::{ALLOW_UNISOLATED, SANDBOX_EXEC, base_files, needs_vendor};
use serde_json::{Value, json};

use crate::model::{self, Listed};
use crate::plan::Plan;
use crate::{Options, Task};

/// The code of a finding of the preflight. Each one is a reason of its own why a run did not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// A directory of the run takes no new file.
    PathUnwritable,
    /// The sandbox of the verifier is needed, and its program is not there.
    SandboxUnavailable,
    /// `cargo` or `php` is not there, or PHP is older than the packages ask for.
    ToolchainMissing,
    /// The program of a command is not there or cannot run.
    CommandMissing,
    /// `vendor/` or its list of packages is not there.
    VendorUnavailable,
    /// Nothing says which packages the commit needs.
    ComposerLockMissing,
    /// `vendor/` has other packages than `composer.lock` names.
    ComposerLockMismatch,
    /// A package of a `path` repository is a link, and the tests load it.
    LinkedPackageMissing,
    /// A package of a `path` repository is a link, and nothing loads it. Only a warning.
    LinkedPackageLeftOut,
    /// The views call `@vite`, and the base has no built assets.
    MissingViteAssets,
    /// The tests are set up for a database on another host.
    DatabaseUnsafe,
    /// The tests cannot reach the database that they are set up for.
    DatabaseUnavailable,
    /// The model endpoint does not answer, or it does not have the model.
    ModelUnavailable,
}

impl Code {
    /// The code as the evidence writes it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Code::PathUnwritable => "path_unwritable",
            Code::SandboxUnavailable => "sandbox_unavailable",
            Code::ToolchainMissing => "toolchain_missing",
            Code::CommandMissing => "command_missing",
            Code::VendorUnavailable => "vendor_unavailable",
            Code::ComposerLockMissing => "composer_lock_missing",
            Code::ComposerLockMismatch => "composer_lock_mismatch",
            Code::LinkedPackageMissing => "linked_package_missing",
            Code::LinkedPackageLeftOut => "linked_package_left_out",
            Code::MissingViteAssets => "missing_vite_assets",
            Code::DatabaseUnsafe => "database_unsafe",
            Code::DatabaseUnavailable => "database_unavailable",
            Code::ModelUnavailable => "model_unavailable",
        }
    }
}

/// One thing that a check found: its code and the sentence about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub code: Code,
    pub message: String,
}

impl Finding {
    /// The finding as a blocker of a verdict: `code: message`.
    #[must_use]
    pub fn blocker(&self) -> String {
        format!("{}: {}", self.code.as_str(), self.message)
    }

    fn to_json(&self) -> Value {
        json!({"code": self.code.as_str(), "message": self.message})
    }
}

/// What one check found. It failed when it has a failure, it was skipped when it says why, and
/// otherwise it passed. A skipped check never counts as passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// `paths`, `sandbox`, `toolchain`, `vendor`, `vite`, `database` or `model`.
    pub name: &'static str,
    /// Why the check did not apply.
    pub skipped: Option<String>,
    /// What stops the run.
    pub failures: Vec<Finding>,
    /// What the run goes on with, and the verdict mentions.
    pub warnings: Vec<Finding>,
    /// What the check found when it passed, such as a version.
    pub note: Option<String>,
}

impl Check {
    pub(crate) fn new(name: &'static str) -> Self {
        Self {
            name,
            skipped: None,
            failures: Vec::new(),
            warnings: Vec::new(),
            note: None,
        }
    }

    /// A check that did not apply, and why.
    pub(crate) fn skipped(name: &'static str, reason: &str) -> Self {
        Self {
            skipped: Some(reason.to_owned()),
            ..Self::new(name)
        }
    }

    pub(crate) fn fail(&mut self, code: Code, message: String) {
        self.failures.push(Finding { code, message });
    }

    pub(crate) fn warn(&mut self, code: Code, message: String) {
        self.warnings.push(Finding { code, message });
    }

    pub(crate) fn note(&mut self, note: String) {
        self.note = Some(note);
    }

    /// `failed`, `skipped` or `passed`.
    #[must_use]
    pub fn status(&self) -> &'static str {
        if !self.failures.is_empty() {
            "failed"
        } else if self.skipped.is_some() {
            "skipped"
        } else {
            "passed"
        }
    }

    fn to_json(&self) -> Value {
        let mut value = json!({"check": self.name, "status": self.status()});
        if let Some(reason) = &self.skipped {
            value["reason"] = json!(reason);
        }
        if let Some(note) = &self.note {
            value["note"] = json!(note);
        }
        if !self.failures.is_empty() {
            value["failures"] = self.failures.iter().map(Finding::to_json).collect();
        }
        if !self.warnings.is_empty() {
            value["warnings"] = self.warnings.iter().map(Finding::to_json).collect();
        }
        value
    }
}

/// What the preflight of one process found, check by check. Empty before it ran. Each process
/// works it out again, as it works out the rest of its plan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preflight {
    pub checks: Vec<Check>,
}

impl Preflight {
    /// Add a check, in the place of an earlier one with its name.
    pub(crate) fn add(&mut self, check: Check) {
        match self
            .checks
            .iter_mut()
            .find(|known| known.name == check.name)
        {
            Some(known) => *known = check,
            None => self.checks.push(check),
        }
    }

    /// Whether a check failed.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.checks.iter().any(|check| !check.failures.is_empty())
    }

    /// Every failure as a blocker of a verdict, in the order of the checks.
    #[must_use]
    pub fn blockers(&self) -> Vec<String> {
        self.checks
            .iter()
            .flat_map(|check| check.failures.iter().map(Finding::blocker))
            .collect()
    }

    /// Every warning, in the order of the checks.
    pub fn warnings(&self) -> impl Iterator<Item = &Finding> {
        self.checks.iter().flat_map(|check| check.warnings.iter())
    }

    /// The report in a verdict: the code of each failure, once, and every check.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut failed: Vec<&str> = Vec::new();
        for finding in self.checks.iter().flat_map(|check| &check.failures) {
            if !failed.contains(&finding.code.as_str()) {
                failed.push(finding.code.as_str());
            }
        }
        json!({
            "failed": failed,
            "checks": self.checks.iter().map(Check::to_json).collect::<Vec<_>>(),
        })
    }
}

/// Why the PHP checks do not apply.
const NO_PHP: &str = "no command runs a program from vendor/bin/";

/// The checks that need no model, for the run in `dir` whose repository is the folder `fixture`.
/// `trusted` is the frozen copy of the base, with the copy of `vendor/` when there is one.
pub(crate) fn check(
    options: &Options,
    dir: &Path,
    fixture: &Path,
    plan: &Plan,
    trusted: &Path,
) -> Preflight {
    let task = &plan.inputs.task;
    let base = base_files(trusted, &plan.base).unwrap_or_default();
    let mut preflight = Preflight::default();
    preflight.add(paths(options, dir));
    preflight.add(sandbox());
    preflight.add(toolchain(task, trusted, &base));
    let program = task
        .verification
        .iter()
        .find(|command| needs_vendor(&command.cmd))
        .and_then(|command| command.cmd.first());
    match program {
        Some(program) => {
            preflight.add(php::vendor(
                task,
                fixture,
                trusted,
                plan.vendor_from_folder,
                program,
            ));
            preflight.add(php::vite(trusted, &base));
            preflight.add(php::database(trusted, &base, contained()));
        }
        None => {
            for name in ["vendor", "vite", "database"] {
                preflight.add(Check::skipped(name, NO_PHP));
            }
        }
    }
    // [`model`] takes its place right before the first warm-up or request of the process.
    preflight.add(Check::skipped("model", NOT_ASKED));
    preflight
}

/// The ordinary warning remains authoritative unless it is only a contained local
/// PostgreSQL reachability refusal and an actual isolated, exact RED proves the declared
/// frozen offline bootstrap works. Non-loopback hosts cannot enter this branch.
pub(crate) fn resolve_private_php_database(
    plan: &mut Plan,
    trusted: &Path,
    red: impl FnOnce() -> Value,
) {
    let only_reachability = plan
        .preflight
        .checks
        .iter()
        .flat_map(|check| &check.failures)
        .collect::<Vec<_>>();
    if !contained()
        || only_reachability.len() != 1
        || only_reachability[0].code != Code::DatabaseUnavailable
        || !only_reachability[0]
            .message
            .contains("sets DB_CONNECTION=pgsql, and the sandbox")
        || !php::private_offline_proof(trusted, &plan.inputs.task, red)
    {
        return;
    }
    let mut check = Check::new("database");
    check.note("Exact protected PHPUnit RED independently reproduced under Seatbelt using the frozen SQLite memory bootstrap; no database network access granted.".to_owned());
    plan.preflight.add(check);
}

/// Why the check `model` did not run, until it does.
const NOT_ASKED: &str =
    "the run checks the model right before its first request, and this process sent none";

/// Whether Ollama at `url` has the model `name`, right before the first warm-up or request of a
/// process.
pub(crate) fn model(url: &str, name: &str) -> Check {
    let mut check = Check::new("model");
    match model::listed(url, name) {
        Listed::Installed => check.note(format!("Ollama lists {name}")),
        Listed::Missing => check.fail(
            Code::ModelUnavailable,
            format!(
                "Ollama at --ollama does not list {name}, the model of the workflow. Run ollama pull {name}."
            ),
        ),
        Listed::NoList => {
            return Check::skipped(
                "model",
                "the endpoint gives no list of models at /api/tags, so the first request says whether it has the model",
            );
        }
        Listed::Unreachable(error) => check.fail(
            Code::ModelUnavailable,
            format!(
                "nothing answers at the address of --ollama ({error}). Start Ollama, or name its address in --ollama."
            ),
        ),
    }
    check
}

/// Each directory that a run writes to takes a new file.
fn paths(options: &Options, dir: &Path) -> Check {
    let mut check = Check::new("paths");
    let places = [
        ("the run directory", dir.to_path_buf()),
        ("the work directory of the run", dir.join("work")),
        ("the evidence root", options.evidence_root.clone()),
        ("the temp directory", std::env::temp_dir()),
    ];
    for (what, place) in places {
        if let Err(error) = writable(&place) {
            check.fail(
                Code::PathUnwritable,
                format!(
                    "{what} takes no new file ({error}). A run writes its journal, its copies of the repository, the scratch directory of the verifier and the evidence there."
                ),
            );
        }
    }
    check
}

/// Make `dir` when it is not there, and write and remove a file in it. The name begins with a
/// dot and ends with `.tmp`, like the files that an atomic write leaves behind. Runs in threads of
/// one process share the evidence root, and the clock of macOS counts whole microseconds, so the
/// name has a number that no other probe of this process has.
fn writable(dir: &Path) -> std::io::Result<()> {
    static PROBES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    std::fs::create_dir_all(dir)?;
    let number = PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let probe = dir.join(format!(
        ".preflight.{}.{number}.{nanos}.tmp",
        std::process::id()
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    std::fs::remove_file(&probe)
}

/// Whether a developer let the commands run without the sandbox.
fn opted_out() -> bool {
    std::env::var_os(ALLOW_UNISOLATED).is_some_and(|value| value == "1")
}

/// Whether the commands of the verifier run in the sandbox of macOS, which has no network.
pub(crate) fn contained() -> bool {
    cfg!(target_os = "macos") && !opted_out()
}

/// The program that applies the sandbox of the verifier is there.
fn sandbox() -> Check {
    if opted_out() {
        return Check::skipped(
            "sandbox",
            "MOLLY_VERIFY_ALLOW_UNISOLATED=1 lets the commands run without the sandbox of the verifier, and its verdicts say isolation: limited",
        );
    }
    if !cfg!(target_os = "macos") {
        return Check::skipped(
            "sandbox",
            "the verifier has no OS sandbox on this OS, and its verdicts say isolation: limited",
        );
    }
    let program = std::env::var_os(SANDBOX_EXEC)
        .map_or_else(|| PathBuf::from("/usr/bin/sandbox-exec"), PathBuf::from);
    let mut check = Check::new("sandbox");
    if program_at(&program).is_some() {
        check.note(
            "sandbox-exec is there, and the verifier tests its profile before any command runs"
                .to_owned(),
        );
    } else {
        check.fail(
            Code::SandboxUnavailable,
            "sandbox-exec, which applies the sandbox of the verifier, is not there or cannot run. The verifier runs no command of a task without it, and a run never turns it off.".to_owned(),
        );
    }
    check
}

/// The program of each command is there and can run, and so does PHP for a program that needs it.
fn toolchain(task: &Task, trusted: &Path, base: &[String]) -> Check {
    let mut check = Check::new("toolchain");
    let mut seen: Vec<&str> = Vec::new();
    let mut needs_php: Option<&str> = None;
    for command in &task.verification {
        let Some(program) = command.cmd.first().map(String::as_str) else {
            continue;
        };
        if seen.contains(&program) {
            continue;
        }
        seen.push(program);
        if program.starts_with("vendor/") {
            // Without a `vendor/` the check `vendor` says what to do.
            if !trusted.join("vendor").is_dir() {
                continue;
            }
            let path = trusted.join(program);
            if program_at(&path).is_none() {
                check.fail(
                    Code::CommandMissing,
                    format!(
                        "{program} is not in the copy of vendor/ that the commands use, or it cannot run. Run composer install in repo. A link in vendor/bin/ stays out of the copy."
                    ),
                );
            } else if first_line(&path).contains("php") {
                needs_php.get_or_insert(program);
            }
        } else if Path::new(program).is_absolute() {
            if program_at(Path::new(program)).is_none() {
                check.fail(
                    Code::CommandMissing,
                    format!("{program} is not there or cannot run."),
                );
            }
        } else if program.contains('/') {
            // `./bin/test` is the file `bin/test` of the repository.
            let inside = program.trim_start_matches("./");
            let written = task.authorized_files.iter().any(|file| file == inside);
            let frozen = base.iter().any(|file| file == inside);
            if !written && (!frozen || program_at(&trusted.join(inside)).is_none()) {
                check.fail(
                    Code::CommandMissing,
                    format!(
                        "{program} is not a program of the frozen base. The verifier runs the commands in a checkout of the base, without files that are not committed."
                    ),
                );
            }
        } else if on_path(program).is_none() {
            let code = if matches!(program, "cargo" | "php") {
                Code::ToolchainMissing
            } else {
                Code::CommandMissing
            };
            check.fail(
                code,
                format!("{program} is not on the PATH that the verifier passes to the commands."),
            );
        } else if program == "php" {
            needs_php.get_or_insert(program);
        }
    }
    if let Some(program) = needs_php {
        php::check_version(&mut check, trusted, program);
    }
    check
}

/// The path of a program that can run: a file with a bit that lets somebody run it. A link counts
/// for what it leads to.
pub(crate) fn program_at(path: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let metadata = std::fs::metadata(path).ok()?;
    (metadata.is_file() && metadata.permissions().mode() & 0o111 != 0).then(|| path.to_path_buf())
}

/// The program `name` in a directory of the `PATH`.
pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| program_at(&dir.join(name)))
}

/// The first line of a file, at most 200 bytes of it.
fn first_line(path: &Path) -> String {
    let mut head = [0u8; 200];
    let read = std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .unwrap_or(0);
    let text = String::from_utf8_lossy(&head[..read]).into_owned();
    text.lines().next().unwrap_or_default().to_owned()
}

/// How long a program of the toolchain may take to say its version.
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

/// What `program` prints on stdout with `args`, when it exits 0 within ten seconds.
pub(crate) fn output_of(program: &str, args: &[&str]) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < VERSION_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "it did not answer within {} seconds",
                    VERSION_TIMEOUT.as_secs()
                ));
            }
            Err(error) => return Err(error.to_string()),
        }
    };
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    if status.success() {
        Ok(out)
    } else {
        Err(format!("it exited with {status}"))
    }
}

#[cfg(test)]
mod tests;
