//! `molly-core demo [--workspace <dir>] [--target php|rust] [--json] [--render]`: the greeting
//! demo task of `php artisan molly:demo` (`src/Console/MollyDemoCommand.php`), saved as a
//! standalone record instead of a database row (MME-9515).
//!
//! The PHP target writes the same two files as `molly:demo`, byte for byte. The Rust target writes
//! a Cargo crate in `greeting/` that builds on its own. Both need Git and a committed checkout
//! before anything is written, ensure `.molly/` is in `.gitignore`, keep files that exist, and
//! save the task once. `molly-core bloom-contract demo-greeting` reads the saved task.

use std::io::IsTerminal as _;

use molly_settings::directory::{dirname, ensure, molly, reason, replace_file};
use molly_settings::{CodedError, sha256_hex};
use serde_json::{Value, json};

use crate::command_options::parse;
use crate::command_output::{encode, notes, report_failure};
use crate::git_checkout::{require_commit, require_git};
use crate::standalone_task::{self, TaskRecord, new_uuid};
use crate::task_journal::workspace_root;

/// `MollyDemoCommand::TASK_NAME`.
pub const TASK_NAME: &str = "demo-greeting";
/// `MollyDemoCommand::PROMPT`.
pub const PROMPT: &str = "Return Hello from the greeting helper.";
/// `config('molly.max_file_bytes')`, the largest protected test Molly reads.
const MAX_FILE_BYTES: u64 = 65_536;

/// The `<<<'PHP'` stub of `MollyDemoCommand::ensureGreetingStub`.
const PHP_GREETING: &str = "<?php

namespace App;

class Greeting
{
    public static function message(): string
    {
        // Molly fills this in so the protected Pest test can pass.
        return '';
    }
}
";

/// The `<<<'PHP'` test of `MollyDemoCommand::ensureGreetingTest`.
const PHP_TEST: &str = "<?php

use App\\Greeting;

it('returns Hello from the greeting helper', function () {
    expect(Greeting::message())->toBe('Hello');
});
";

const RUST_MANIFEST: &str = "[package]
name = \"greeting\"
version = \"0.1.0\"
edition = \"2021\"
publish = false

# The demo crate stands on its own, even inside another Cargo workspace.
[workspace]
";

const RUST_GITIGNORE: &str = "/target\n";

const RUST_GREETING: &str = "/// The greeting the protected test expects.
pub fn message() -> &'static str {
    // Molly fills this in so the protected test can pass.
    \"\"
}
";

const RUST_TEST: &str = "#[test]
fn returns_hello_from_the_greeting_helper() {
    assert_eq!(greeting::message(), \"Hello\");
}
";

/// The project the demo scaffolds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// `app/Greeting.php` and its Pest test, as `molly:demo` writes them.
    Php,
    /// A Cargo crate in `greeting/`, with an integration test.
    Rust,
}

impl Target {
    fn implementation(self) -> &'static str {
        match self {
            Target::Php => "app/Greeting.php",
            Target::Rust => "greeting/src/lib.rs",
        }
    }

    fn test(self) -> &'static str {
        match self {
            Target::Php => "tests/Feature/GreetingTest.php",
            Target::Rust => "greeting/tests/greeting.rs",
        }
    }

    /// The files besides the two the task names, written when missing and not reported.
    fn support_files(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Target::Php => &[],
            Target::Rust => &[
                ("greeting/Cargo.toml", RUST_MANIFEST),
                ("greeting/.gitignore", RUST_GITIGNORE),
            ],
        }
    }

    fn contents(self) -> (&'static str, &'static str) {
        match self {
            Target::Php => (PHP_GREETING, PHP_TEST),
            Target::Rust => (RUST_GREETING, RUST_TEST),
        }
    }

    fn test_label(self) -> &'static str {
        match self {
            Target::Php => "Protected Pest test",
            Target::Rust => "Protected test",
        }
    }

    fn test_command(self) -> &'static str {
        match self {
            Target::Php => "vendor/bin/pest tests/Feature/GreetingTest.php",
            Target::Rust => "cargo test --manifest-path greeting/Cargo.toml",
        }
    }
}

/// What one run did.
struct Outcome {
    root: String,
    task: TaskRecord,
    record_path: String,
    created_greeting: bool,
    created_test: bool,
    created_task: bool,
}

/// `molly-core demo`. The `Ok` pair is stdout and the exit code.
pub fn run(args: &[&str]) -> Result<(String, u8), String> {
    let parsed = parse(args, &["workspace", "target"], &["json", "render"], 0)?;
    let json = parsed.flag("json");
    let render = parsed.flag("render");
    if json && render {
        return Err("Use --json or --render, not both: --json prints JSON only.".to_owned());
    }
    let target = match parsed.value("target").unwrap_or("php") {
        "php" => Target::Php,
        "rust" => Target::Rust,
        other => return Err(format!("Unknown --target {other}: use php or rust.")),
    };
    let current = std::env::current_dir()
        .map_err(|error| format!("Cannot read the working directory: {error}"))?;
    let workspace = parsed
        .value("workspace")
        .filter(|path| !path.is_empty())
        .map_or_else(|| current.to_string_lossy().into_owned(), str::to_owned);

    let outcome = match scaffold(&workspace, target) {
        Ok(outcome) => outcome,
        Err(error) => return Ok(report_failure(&error.0, None, json)),
    };
    if json {
        return Ok((encode(&payload(&outcome, target)), 0));
    }
    let text = transcript(&outcome, target);
    if !render {
        return Ok((text, 0));
    }

    match frame(&outcome, target) {
        Ok((drawn, 0)) => Ok((format!("{text}\n\n{drawn}"), 0)),
        Ok((_, code)) => Ok((text, code)),
        Err(error) => Ok(report_failure(&error.0, None, false)),
    }
}

/// `MollyDemoCommand::handle` up to the printing.
fn scaffold(workspace: &str, target: Target) -> Result<Outcome, CodedError> {
    let root = workspace_root(workspace)?;
    // Saving the task needs Git and a committed checkout; check both before writing the demo files.
    require_git()?;
    require_commit(&root)?;

    ensure_molly_gitignored(&root)?;
    for (path, contents) in target.support_files() {
        ensure_file(&root, path, contents)?;
    }
    let (greeting, test) = target.contents();
    let created_greeting = ensure_file(&root, target.implementation(), greeting)?;
    let created_test = ensure_file(&root, target.test(), test)?;

    let record_path = standalone_task::record_path(&root, TASK_NAME)?;
    let (task, created_task) = match standalone_task::find(&root, TASK_NAME)? {
        Some(task) => (task, false),
        None => {
            let task = TaskRecord {
                schema: TaskRecord::SCHEMA.to_owned(),
                id: new_uuid()?,
                nickname: Some(TASK_NAME.to_owned()),
                prompt: PROMPT.to_owned(),
                workspace: root.clone(),
                paths: vec![target.implementation().to_owned()],
                test_path: target.test().to_owned(),
                test_digest: Some(test_digest(&root, target.test())?),
                allow_test_edits: false,
            };
            standalone_task::save(&root, &task)?;
            (task, true)
        }
    };

    Ok(Outcome {
        root,
        task,
        record_path,
        created_greeting,
        created_test,
        created_task,
    })
}

/// `Workspace::testDigest`: the SHA-256 of the protected test, which must exist and fit in the
/// context limit.
fn test_digest(root: &str, test: &str) -> Result<String, CodedError> {
    let path = format!("{root}/{test}");
    let too_large =
        || CodedError::new(format!("FILE_TOO_LARGE: {test} exceeds the context limit."));
    if std::fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() > MAX_FILE_BYTES) {
        return Err(too_large());
    }
    let bytes = std::fs::read(&path).map_err(|_| {
        CodedError::new(format!(
            "PROTECTED_TEST_MISSING: {test} does not exist in {root}. Create and approve the required Pest test before the implementation turn."
        ))
    })?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }

    Ok(sha256_hex(&bytes))
}

/// `MollyDemoCommand::write`: write a demo file, or fail with `code`, the path, and the reason
/// the system gave.
fn write(code: &str, path: &str, contents: &str, append: bool) -> Result<(), CodedError> {
    use std::io::Write as _;

    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(append)
        .write(true)
        .truncate(!append)
        .open(path)
        .and_then(|mut file| file.write_all(contents.as_bytes()));

    written.map_err(|error| {
        let why = reason(&error);
        CodedError::new(format!(
            "{code}: Molly could not write {path} ({}). Check free disk space and that {} is writable, then run molly-core demo again.",
            if why.is_empty() { "the file is not writable" } else { &why },
            dirname(path)
        ))
    })
}

/// `MollyDemoCommand::ensureMollyGitignored`: add `.molly/` unless a line already names it.
fn ensure_molly_gitignored(root: &str) -> Result<(), CodedError> {
    let gitignore = format!("{root}/.gitignore");
    if !std::path::Path::new(&gitignore).is_file() {
        return write("GITIGNORE_UNWRITABLE", &gitignore, ".molly/\n", false);
    }

    let contents = std::fs::read(&gitignore).map_err(|error| {
        CodedError::new(format!(
            "GITIGNORE_UNWRITABLE: Molly could not read {gitignore} ({}).",
            reason(&error)
        ))
    })?;
    let contents = String::from_utf8_lossy(&contents);
    // `/(^|\n)\s*\.molly\/?\s*($|\n)/`: a line that is `.molly` or `.molly/` between whitespace.
    let named = contents.split('\n').any(|line| {
        let line = line.trim_matches([' ', '\t', '\u{0B}', '\u{0C}', '\r']);
        line == ".molly" || line == ".molly/"
    });
    if named {
        return Ok(());
    }

    let separator = if contents.ends_with('\n') { "" } else { "\n" };
    write(
        "GITIGNORE_UNWRITABLE",
        &gitignore,
        &format!("{separator}.molly/\n"),
        true,
    )
}

/// `ensureGreetingStub` and `ensureGreetingTest`: write `relative` unless a file is there.
/// Returns whether it was written.
fn ensure_file(root: &str, relative: &str, contents: &str) -> Result<bool, CodedError> {
    let path = format!("{root}/{relative}");
    if std::path::Path::new(&path).is_file() {
        return Ok(false);
    }

    ensure(&dirname(&path), 0o755)?;
    write("DEMO_FILE_UNWRITABLE", &path, contents, false)?;

    Ok(true)
}

/// The record path relative to the workspace, as the transcript shows it.
fn shown_record(outcome: &Outcome) -> &str {
    outcome
        .record_path
        .strip_prefix(&format!("{}/", outcome.root))
        .unwrap_or(&outcome.record_path)
}

/// The steps `molly:demo` shows in its terminal UI, with their outcome.
fn steps(outcome: &Outcome, target: Target) -> [String; 2] {
    [
        format!(
            "{} {} and {}",
            if outcome.created_greeting {
                "Wrote"
            } else {
                "Kept"
            },
            target.implementation(),
            target.test()
        ),
        format!(
            "{} in {}",
            if outcome.created_task {
                "Saved the demo-greeting task"
            } else {
                "Found the saved demo-greeting task"
            },
            shown_record(outcome)
        ),
    ]
}

/// `MollyDemoCommand`'s `--json` payload: the same keys, with next steps this binary can run.
fn payload(outcome: &Outcome, target: Target) -> Value {
    let mut next = vec![Value::from(target.test_command())];
    if target == Target::Php {
        next.push(Value::from(format!(
            "In Bloom: Open existing branch… then run molly-core bloom-contract {TASK_NAME} --workspace={} --workspace-id=UUID --branch=BRANCH --base-sha=40CHARSHA",
            outcome.root
        )));
    }

    json!({
        "status": "ready",
        "task": outcome.task.reference(),
        "task_id": outcome.task.id,
        "prompt": PROMPT,
        "allowed_write_paths": [target.implementation()],
        "protected_paths": [target.test()],
        "created": {
            "greeting": outcome.created_greeting,
            "test": outcome.created_test,
            "task": outcome.created_task,
        },
        "next": next,
    })
}

/// The plain transcript: `molly:demo`'s four notes and next steps, with the two outcomes its
/// terminal UI shows. Without the final newline `main` adds.
fn transcript(outcome: &Outcome, target: Target) -> String {
    let mut text = notes(&[
        format!("Molly demo task \"{TASK_NAME}\" is ready."),
        format!("Request: {PROMPT}"),
        format!("Molly may change: {}", target.implementation()),
        format!("{}: {}", target.test_label(), target.test()),
    ]);
    text.push('\n');
    let [files, task] = steps(outcome, target);
    let bloom = match target {
        Target::Php => format!(
            "2. Open an existing Bloom branch, then print the contract (Bloom supplies the three values):\n   molly-core bloom-contract {TASK_NAME} --workspace-id=… --branch=… --base-sha=…"
        ),
        Target::Rust => "2. Bloom contracts (molly.task_contract.v1) need a protected Pest test under tests/, so molly-core bloom-contract refuses this task. Run molly-core demo --target php for the Bloom flow.".to_owned(),
    };
    let lines = [
        "What Molly did:".to_owned(),
        format!("1. {files}"),
        format!("2. {task}"),
        String::new(),
        "Next steps (plain language):".to_owned(),
        format!(
            "1. Run the protected test. It fails until Molly fills in {}:",
            target.implementation()
        ),
        format!("   {}", target.test_command()),
        bloom,
        "Molly never creates a Bloom worktree and never calls cloud from this command.".to_owned(),
    ];
    text.push_str(&lines.join("\n"));

    text
}

/// The demo's steps as workspace events, for `molly-core render`. The clock is the step number,
/// so the same outcome gives the same events.
fn events(outcome: &Outcome, target: Target) -> String {
    let [files, task] = steps(outcome, target);
    let digest = outcome.task.test_digest.as_deref().unwrap_or_default();
    let mut events = vec![
        json!({"type": "session_started", "session": "demo", "title": format!("Molly demo: {TASK_NAME}")}),
        json!({"type": "task_queued", "session": "demo", "task": "files", "title": files}),
        json!({"type": "state_changed", "task": "files", "state": "passed"}),
        json!({"type": "task_queued", "session": "demo", "task": "task", "title": task, "depends_on": ["files"]}),
        json!({"type": "verification", "task": "task", "check": "protected test digest", "outcome": "passed", "detail": format!("sha256 {}", digest.get(..12).unwrap_or(digest))}),
        json!({"type": "state_changed", "task": "task", "state": "passed"}),
        json!({"type": "task_queued", "session": "demo", "task": "test", "title": format!("Run {}", target.test_command()), "depends_on": ["task"]}),
        json!({"type": "task_queued", "session": "demo", "task": "contract", "title": format!("molly-core bloom-contract {TASK_NAME}"), "depends_on": ["task"]}),
    ];
    if target == Target::Rust {
        events.push(json!({"type": "state_changed", "task": "contract", "state": "blocked", "reason": "molly.task_contract.v1 needs a protected Pest test"}));
    }

    events
        .into_iter()
        .enumerate()
        .map(|(at, mut event)| {
            event["at_ms"] = Value::from(at);
            format!("{event}\n")
        })
        .collect()
}

/// Save the events to `.molly/demo-events.jsonl` and draw them with the `evidence-dag` scene.
/// ANSI on a terminal unless `NO_COLOR` is set, plain text otherwise.
fn frame(outcome: &Outcome, target: Target) -> Result<(String, u8), CodedError> {
    let path = molly(&outcome.root, "demo-events.jsonl")?;
    ensure(&dirname(&path), 0o700)?;
    replace_file(
        &path,
        events(outcome, target).as_bytes(),
        "DEMO_FILE_UNWRITABLE",
        0o600,
        None,
    )?;
    let colors = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let mode = if colors { "ansi" } else { "plain" };

    crate::term_render::cli::run(&[
        "--scene",
        "evidence-dag",
        "--events",
        &path,
        "--mode",
        mode,
        "--width",
        "80",
        "--height",
        "14",
    ])
    .map_err(|usage| CodedError::new(format!("RENDER_FAILED: {usage}")))
}
