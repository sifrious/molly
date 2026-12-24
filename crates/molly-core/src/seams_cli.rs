//! `molly-core seams list|show|coverage`: the read-only seam commands, byte for byte what
//! `php artisan molly:seam list|inspect|coverage --json` prints (MME-9512).
//!
//! `show` takes an instruction pack ID such as `laravel-framework/commands`, which prints what
//! `molly:seam inspect --seam=<id> --json` prints, or a catalogue `source_guide_id` such as
//! `MME-5885`, which prints what `molly:seam coverage --seam=<id> --json` prints.
//!
//! A failure prints the PHP error document on stdout and one `CODE: message` line on stderr, then
//! exits 1, like `ReportsFailures::reportFailure`. `coverage` also exits 1 when its status is not
//! `pass`, with the document still on stdout. Usage errors exit 2.

// A `SeamError` carries the whole PHP `SeamError::toArray()` payload, so it is large; each is read once.
#![allow(clippy::result_large_err)]

use std::path::{Path, PathBuf};

use molly_redaction::Redactor;
use molly_seams::{SeamError, coverage, packs, split_code, value};
use serde_json::{Value, json};

/// A usage mistake, for exit code 2.
#[derive(Debug)]
pub struct Usage(pub String);

#[derive(Default)]
struct Options {
    workspace: Option<String>,
    package_root: Option<String>,
    seam: Option<String>,
    family: Option<String>,
    json: bool,
    positional: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    List,
    Show,
    Coverage,
}

impl Operation {
    fn name(self) -> &'static str {
        match self {
            Operation::List => "list",
            Operation::Show => "show",
            Operation::Coverage => "coverage",
        }
    }

    fn accepts(self, flag: &str) -> bool {
        match flag {
            "--workspace" | "--package-root" | "--json" => true,
            "--seam" => self != Operation::List,
            "--family" => self == Operation::Coverage,
            _ => false,
        }
    }
}

fn parse(operation: Operation, args: &[&str]) -> Result<Options, Usage> {
    let mut options = Options::default();
    let mut rest = args.iter().copied();
    while let Some(arg) = rest.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg, None),
        };
        if !flag.starts_with("--") {
            if operation == Operation::Show {
                options.positional.push(arg.to_owned());
                continue;
            }
            return Err(Usage(format!(
                "seams {} takes no argument {arg}.",
                operation.name()
            )));
        }
        if !operation.accepts(flag) {
            return Err(Usage(format!(
                "seams {} does not take {flag}.",
                operation.name()
            )));
        }
        if flag == "--json" {
            if inline.is_some() {
                return Err(Usage("--json takes no value.".to_owned()));
            }
            options.json = true;
            continue;
        }
        let text = match inline {
            Some(text) => text,
            None => rest
                .next()
                .ok_or_else(|| Usage(format!("{flag} needs a value.")))?
                .to_owned(),
        };
        match flag {
            "--workspace" => options.workspace = Some(text),
            "--package-root" => options.package_root = Some(text),
            "--seam" => options.seam = Some(text),
            _ => options.family = Some(text),
        }
    }
    if !options.json {
        return Err(Usage("seams commands print JSON. Add --json.".to_owned()));
    }

    Ok(options)
}

/// The Molly checkout this binary was built from, which holds `resources/seams`.
pub(crate) fn default_package_root() -> PathBuf {
    let built_from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    built_from.canonicalize().unwrap_or(built_from)
}

/// Runs one `seams` subcommand. The `Ok` pair is stdout and the exit code.
///
/// # Errors
///
/// [`Usage`] for a missing or unknown argument.
pub fn run(args: &[&str]) -> Result<(String, u8), Usage> {
    let (operation, rest) = match args {
        ["list", rest @ ..] => (Operation::List, rest),
        ["show", rest @ ..] => (Operation::Show, rest),
        ["coverage", rest @ ..] => (Operation::Coverage, rest),
        _ => {
            return Err(Usage(
                "Use molly-core seams list, show or coverage.".to_owned(),
            ));
        }
    };
    let options = parse(operation, rest)?;
    let workspace = match &options.workspace {
        Some(workspace) => workspace.clone(),
        None => std::env::current_dir()
            .map_err(|error| Usage(format!("Cannot read the working directory: {error}")))?
            .to_string_lossy()
            .into_owned(),
    };
    let package_root = options
        .package_root
        .as_deref()
        .map_or_else(default_package_root, PathBuf::from);

    let outcome = match operation {
        Operation::List => list(&package_root, &workspace).map(|document| (document, 0)),
        Operation::Coverage => coverage_document(
            &package_root,
            options.seam.as_deref(),
            options.family.as_deref(),
        ),
        Operation::Show => {
            let id = match (&options.seam, options.positional.as_slice()) {
                (Some(id), []) => id.clone(),
                (None, [id]) => id.clone(),
                _ => {
                    return Err(Usage(
                        "seams show needs one ID: --seam <id> or <id>.".to_owned(),
                    ));
                }
            };
            show(&package_root, &workspace, &id)
        }
    };

    Ok(match outcome {
        Ok((document, code)) => (encode(&document), code),
        Err(error) => failure(&error),
    })
}

/// `SeamWorkflow::handle` for `list`.
fn list(package_root: &Path, workspace: &str) -> Result<Value, SeamError> {
    let packs = packs::list(package_root, workspace)?;
    let catalogue = packs::catalogue(package_root)?;

    Ok(json!({"packs": packs, "catalogue": catalogue}))
}

/// `SeamWorkflow::handle` for `coverage`, with `MollySeamCommand`'s exit code.
fn coverage_document(
    package_root: &Path,
    seam: Option<&str>,
    family: Option<&str>,
) -> Result<(Value, u8), SeamError> {
    for (name, text, limit) in [("seam", seam, 160), ("family", family, 100)] {
        if text.is_some_and(|text| text.chars().count() > limit) {
            return Err(too_long(name, limit));
        }
    }
    let view = coverage::coverage(package_root, seam, family)?;
    let code = u8::from(view.get("status").and_then(Value::as_str) != Some("pass"));

    Ok((view, code))
}

/// The `INPUT_INVALID` error `SeamWorkflow::handle` raises for an over-long `seam` or `family`.
fn too_long(name: &str, limit: usize) -> SeamError {
    SeamError::new(
        "INPUT_INVALID",
        "Supply the documented fields for this seam operation. Clients cannot submit verification results.",
        "request",
    )
    .expected(json!([
        "operation", "workspace", "seam", "family", "contract", "plan", "revision", "digest",
        "step", "key", "actor", "candidate_digest", "evidence_digest", "recipient"
    ]))
    .observed(json!({ name: [format!("The {name} field must not be greater than {limit} characters.")] }))
}

/// A pack ID (`package/seam`) prints the `inspect` document. Any other ID prints that catalogue
/// row's `coverage` document, which names an unknown ID the way `molly:seam coverage --seam` does.
fn show(package_root: &Path, workspace: &str, id: &str) -> Result<(Value, u8), SeamError> {
    if id.chars().count() > 160 {
        return Err(too_long("seam", 160));
    }
    if id.contains('/') {
        return packs::inspect(package_root, workspace, id, true).map(|document| (document, 0));
    }

    coverage_document(package_root, Some(id), None)
}

/// `WritesJson::writeJson`: unescaped slashes, escaped Unicode, no newline (the caller adds it).
fn encode(document: &Value) -> String {
    value::encode_cli(document).unwrap_or_else(|| {
        "{\"status\":\"error\",\"error\":\"COMMAND_FAILED: The document cannot be encoded as JSON.\"}"
            .to_owned()
    })
}

/// `ReportsFailures::reportFailure` with `--json`: the error document on stdout, one line on stderr.
fn failure(error: &SeamError) -> (String, u8) {
    let redactor = Redactor::of_process();
    let message =
        String::from_utf8_lossy(&redactor.text(error.full_message().as_bytes())).into_owned();
    let document = redactor.value(&json!({"error": error.to_value()}));
    eprintln!("{}", diagnostic_line(&message));

    (encode(&document), 1)
}

/// `ReportsFailures::diagnosticLine`: whitespace collapsed, `COMMAND_FAILED` when no code leads.
fn diagnostic_line(message: &str) -> String {
    let line = message.split_whitespace().collect::<Vec<_>>().join(" ");

    if split_code(&line).0.is_some() {
        line
    } else {
        format!("COMMAND_FAILED: {line}")
    }
}
