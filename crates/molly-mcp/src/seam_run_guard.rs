//! The checks `InspectSeamRun::inspect` runs on a saved revision: `GuardSeamRevision::handle`,
//! `WorkspaceEvidence::capture` and `assertScope`, `Workspace::testDigest` and
//! `RecordSeamAttempt::verify`.
//!
//! PHP runs these inside a `try` and reports only the error code. A `SeamError` keeps its code and
//! any other exception becomes `ENVIRONMENT_UNAVAILABLE`. [`Stop::Code`] is that code. A state the
//! Rust server cannot answer with the same result is [`Stop::Closed`] and ends the whole read.
//!
//! Two inputs come from outside the saved records: the git state of the workspace, read with the
//! same `git` arguments PHP uses, and the PHP environment (`PHP_VERSION`, the SHA-256 of
//! `PHP_BINARY` and `get_loaded_extensions()`), which `environment_digest` covers. Rust reads that
//! environment from the `php` executable on `PATH`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use molly_phpjson::{Array, Key, Value, key_from_str};
use rusqlite::Connection;

use crate::seam_run_progress::Progress;
use crate::seam_run_store::{self, Revision};
use crate::seam_run_value::{Failure, at, canonical, get, is_text, list, sha256, string, text};
use crate::server::MollyConfig;

/// Why a guard check stopped.
#[derive(Debug)]
pub enum Stop {
    /// The `errorCode` of a `SeamError`, or `ENVIRONMENT_UNAVAILABLE` for another exception.
    Code(String),
    Closed(Failure),
}

impl From<Failure> for Stop {
    fn from(failure: Failure) -> Self {
        Self::Closed(failure)
    }
}

fn code(code: &str) -> Stop {
    Stop::Code(code.to_owned())
}

fn environment() -> Stop {
    code("ENVIRONMENT_UNAVAILABLE")
}

/// The parts of the snapshot the checks read, with their types checked once.
pub struct Snapshot<'a> {
    pub raw: &'a Value,
    pub workspace: &'a str,
    pub pack_digest: &'a str,
    pub preview_path: &'a str,
    pub preview_sha256: &'a str,
    pub production_paths: Vec<&'a str>,
    pub baseline: &'a Value,
    pub planning: &'a Value,
    pub policies: &'a Array,
}

fn shape(what: &str) -> Failure {
    Failure::closed(format!(
        "the saved snapshot has no usable {what}, where PHP raises an exception."
    ))
}

impl<'a> Snapshot<'a> {
    pub fn read(raw: &'a Value) -> Result<Self, Failure> {
        let need = |path: &[&str]| text(at(raw, path)).ok_or_else(|| shape(&path.join(".")));
        let production = at(raw, &["preview", "contract", "production_paths"])
            .ok_or_else(|| shape("preview.contract.production_paths"))?;
        let Value::Array(production) = production else {
            return Err(shape("preview.contract.production_paths list"));
        };
        let production_paths = production
            .iter()
            .map(|(_, path)| text(Some(path)).ok_or_else(|| shape("production path string")))
            .collect::<Result<Vec<_>, _>>()?;
        let baseline = at(raw, &["baseline"]).ok_or_else(|| shape("baseline"))?;
        for field in ["commit", "tree_digest", "environment_digest"] {
            need_in(baseline, field, "baseline")?;
        }
        if !matches!(get(baseline, "files"), Some(Value::Array(_))) {
            return Err(shape("baseline.files"));
        }
        let Some(Value::Array(policies)) = at(raw, &["policies"]) else {
            return Err(shape("policies"));
        };
        Ok(Self {
            raw,
            workspace: need(&["workspace"])?,
            pack_digest: need(&["pack", "digest"])?,
            preview_path: need(&["preview", "path"])?,
            preview_sha256: need(&["preview", "sha256"])?,
            production_paths,
            baseline,
            planning: at(raw, &["planning"]).ok_or_else(|| shape("planning"))?,
            policies,
        })
    }
}

fn need_in(value: &Value, field: &str, parent: &str) -> Result<(), Failure> {
    text(get(value, field))
        .map(|_| ())
        .ok_or_else(|| shape(&format!("{parent}.{field}")))
}

/// What `InspectSeamRun::inspect` learns from the guard and the artifact checks.
pub fn candidate(
    config: &MollyConfig,
    db: &Connection,
    revision: &Revision,
    snapshot: &Snapshot,
    progress: &Progress,
) -> Result<Array, Stop> {
    let current = guard(config, db, revision, snapshot, progress)?;
    for (_, result) in progress.results.iter() {
        if is_text(result, &["state"], "PASS") {
            verify_artifacts(at(result, &["artifacts"]), snapshot.workspace)?;
        }
    }

    Ok(current)
}

/// `GuardSeamRevision::handle` with `requireTest` set when the revision has a task.
fn guard(
    config: &MollyConfig,
    db: &Connection,
    revision: &Revision,
    snapshot: &Snapshot,
    progress: &Progress,
) -> Result<Array, Stop> {
    if matches!(progress.status, "superseded" | "cancelled") {
        return Err(code("PLAN_REVISION_STALE"));
    }
    if sha256(canonical(snapshot.raw)?.as_bytes()) != revision.digest {
        return Err(code("ARTIFACT_DIGEST_MISMATCH"));
    }
    match molly_seams::packs::inspect(
        &config.package_root,
        snapshot.workspace,
        &revision.seam_id,
        true,
    ) {
        Err(failure) if failure.code == "SEAM_OPERATION_UNAVAILABLE" => {
            return Err(Stop::Closed(Failure::from(failure)));
        }
        Err(failure) => return Err(Stop::Code(raised_code(&failure))),
        Ok(pack) => {
            if pack["digest"].as_str() != Some(snapshot.pack_digest) {
                return Err(code("INSTRUCTION_DIGEST_CHANGED"));
            }
        }
    }
    let Some(plan) = seam_run_store::plan(db, &revision.plan_id)? else {
        return Err(environment());
    };
    let mut planning = Array::new();
    planning.set(key_from_str("answers"), plan.answers);
    planning.set(key_from_str("guide_version"), plan.guide_version);
    planning.set(key_from_str("review_mode"), plan.review_mode);
    if Value::Array(planning) != *snapshot.planning {
        return Err(code("PLAN_REVISION_STALE"));
    }
    if revision.task_id.is_some() {
        let actual = test_digest(snapshot.workspace, snapshot.preview_path)?;
        if actual.as_deref() != Some(snapshot.preview_sha256) {
            return Err(code("TEST_DIGEST_CHANGED"));
        }
    }
    let candidate = capture(snapshot.workspace, &[snapshot.preview_path])?;
    assert_scope(snapshot, &candidate)?;
    let post_digest = at(
        &Value::Array(progress.results.clone()),
        &["post", "observed", "candidate", "tree_digest"],
    )
    .and_then(|value| text(Some(value)).map(str::to_owned));
    let candidate_digest = text(candidate.get(&key_from_str("tree_digest"))).map(str::to_owned);
    if is_text(
        &Value::Array(progress.results.clone()),
        &["post", "state"],
        "PASS",
    ) && post_digest != candidate_digest
    {
        return Err(code("STALE_EVIDENCE"));
    }

    Ok(candidate)
}

/// The code `catch (\Throwable)` reports for a pack inspection failure. A failure that
/// `SeamError::from_message` built stands for a PHP exception that is not a `SeamError`, and PHP
/// reports `ENVIRONMENT_UNAVAILABLE` for it.
fn raised_code(failure: &molly_seams::SeamError) -> String {
    let converted = molly_seams::SeamError::from_message("CODE: text");
    if failure.file == converted.file && failure.repair == converted.repair {
        "ENVIRONMENT_UNAVAILABLE".to_owned()
    } else {
        failure.code.clone()
    }
}

/// `new Workspace($path)`: the real path of an existing directory.
fn workspace_path(path: &str) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    real.is_dir().then_some(real)
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// `(new Workspace($workspace))->testDigest($testPath)`. An error is a PHP `RuntimeException`.
pub fn test_digest(workspace: &str, test_path: &str) -> Result<Option<String>, Stop> {
    let root = workspace_path(workspace).ok_or_else(environment)?;
    if !test_path.starts_with("tests/") || !test_path.ends_with(".php") {
        return Err(environment());
    }
    let (head, rest) = test_path.split_once('/').ok_or_else(environment)?;
    let allowed = ["app", "routes", "resources", "tests"].contains(&head)
        && !rest.is_empty()
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-'));
    if !allowed {
        return Err(environment());
    }
    let mut absolute = root;
    for segment in test_path.split('/') {
        if segment.is_empty() || segment.starts_with('.') {
            return Err(environment());
        }
        absolute.push(segment);
        if is_link(&absolute) {
            return Err(environment());
        }
    }
    if absolute.exists() && !absolute.is_file() {
        return Err(environment());
    }
    if !absolute.exists() {
        return Ok(None);
    }
    let contents = std::fs::read(&absolute).map_err(|_| environment())?;
    if contents.len() > 65536 {
        return Err(environment());
    }

    Ok(Some(sha256(&contents)))
}

struct PhpEnvironment {
    version: String,
    binary_sha256: String,
    extensions: Vec<String>,
}

/// The PHP the `php` executable on `PATH` is, read once.
fn php_environment() -> Result<&'static PhpEnvironment, Failure> {
    static PROBE: OnceLock<Result<PhpEnvironment, String>> = OnceLock::new();
    PROBE
        .get_or_init(|| {
            let output = Command::new("php")
                .args(["-r", r#"echo json_encode([PHP_VERSION, hash_file("sha256", PHP_BINARY), get_loaded_extensions()]);"#])
                .output()
                .map_err(|error| format!("it could not start php: {error}"))?;
            let parsed: serde_json::Value = serde_json::from_slice(&output.stdout)
                .map_err(|_| "php did not print its environment".to_owned())?;
            let version = parsed[0].as_str().ok_or("php printed no version")?.to_owned();
            let binary_sha256 = parsed[1].as_str().ok_or("php printed no binary digest")?.to_owned();
            let mut extensions: Vec<String> = parsed[2]
                .as_array()
                .ok_or("php printed no extensions")?
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect();
            extensions.sort();

            Ok(PhpEnvironment { version, binary_sha256, extensions })
        })
        .as_ref()
        .map_err(|reason| {
            Failure::closed(format!(
                "the candidate's environment_digest covers the PHP version, binary and extensions, and {reason}. Put php on PATH."
            ))
        })
}

fn run_git(directory: &Path, args: &[&str]) -> Option<(bool, Vec<u8>)> {
    let output = Command::new("git")
        .args(args)
        .current_dir(directory)
        .output()
        .ok()?;

    Some((output.status.success(), output.stdout))
}

/// PHP's `trim()`.
fn php_trim(bytes: &str) -> &str {
    bytes.trim_matches([' ', '\t', '\n', '\r', '\0', '\u{b}'])
}

/// `WorkspaceEvidence::capture`.
fn capture(workspace: &str, exclude: &[&str]) -> Result<Array, Stop> {
    let root = workspace_path(workspace).ok_or_else(environment)?;
    // `GitBinary::require` and `ObserveCheckout::head`.
    let (_, head) =
        run_git(&root, &["rev-parse", "--verify", "--quiet", "HEAD"]).ok_or_else(environment)?;
    let head = php_trim(&String::from_utf8_lossy(&head)).to_lowercase();
    if head.len() != 40
        || !head
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(environment());
    }
    let (ok, listing) = run_git(
        &root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )
    .ok_or_else(environment)?;
    if !ok {
        return Err(environment());
    }
    let listing = String::from_utf8(listing)
        .map_err(|_| Stop::Closed(Failure::closed("a workspace path is not UTF-8.")))?;
    // `array_unique(array_filter(explode("\0", ...)))`: array_filter drops "" and "0".
    let mut paths: Vec<String> = Vec::new();
    for path in listing
        .split('\0')
        .filter(|path| !path.is_empty() && *path != "0")
    {
        if !paths.iter().any(|seen| seen == path) {
            paths.push(path.to_owned());
        }
    }
    for environment in [".env", ".env.testing"] {
        if root.join(environment).exists() {
            paths.push(environment.to_owned());
        }
    }
    let mut hashes = Array::new();
    for path in &paths {
        if path.starts_with(".molly/") || exclude.contains(&path.as_str()) {
            continue;
        }
        let absolute = root.join(path);
        if path.contains("..") || path.starts_with('/') || is_link(&absolute) {
            return Err(code("PATH_OUTSIDE_WORKSPACE"));
        }
        let mut parent = root.clone();
        for segment in path.split('/') {
            parent.push(segment);
            if is_link(&parent) {
                return Err(code("PATH_OUTSIDE_WORKSPACE"));
            }
        }
        let hash = if absolute.is_file() {
            Value::Str(sha256(
                &std::fs::read(&absolute).map_err(|_| environment())?,
            ))
        } else {
            Value::Null
        };
        hashes.set(key_from_str(path), hash);
    }
    hashes.ksort_string();

    let php = php_environment()?;
    let installed = root.join("vendor/composer/installed.json");
    let mut php_env = Array::new();
    php_env.set(key_from_str("php"), string(&php.version));
    php_env.set(key_from_str("binary"), string(&php.binary_sha256));
    php_env.set(
        key_from_str("extensions"),
        list(php.extensions.iter().map(|name| string(name)).collect()),
    );
    php_env.set(
        key_from_str("installed_packages"),
        if installed.is_file() {
            Value::Str(sha256(
                &std::fs::read(&installed).map_err(|_| environment())?,
            ))
        } else {
            Value::Null
        },
    );

    let files = Value::Array(hashes);
    let mut candidate = Array::new();
    candidate.set(key_from_str("commit"), Value::Str(head));
    candidate.set(
        key_from_str("tree_digest"),
        Value::Str(sha256(canonical(&files)?.as_bytes())),
    );
    candidate.set(key_from_str("files"), files);
    candidate.set(
        key_from_str("environment_digest"),
        Value::Str(sha256(canonical(&Value::Array(php_env))?.as_bytes())),
    );

    Ok(candidate)
}

/// `WorkspaceEvidence::assertScope`.
fn assert_scope(snapshot: &Snapshot, candidate: &Array) -> Result<(), Stop> {
    let baseline_environment = text(get(snapshot.baseline, "environment_digest"));
    if baseline_environment != text(candidate.get(&key_from_str("environment_digest"))) {
        return Err(code("STALE_EVIDENCE"));
    }
    let (Some(Value::Array(before)), Some(Value::Array(after))) = (
        get(snapshot.baseline, "files"),
        candidate.get(&key_from_str("files")),
    ) else {
        return Err(Stop::Closed(shape("files")));
    };
    let mut paths: Vec<&Key> = before.iter().map(|(key, _)| key).collect();
    for (key, _) in after.iter() {
        if !paths.contains(&key) {
            paths.push(key);
        }
    }
    for key in paths {
        let changed =
            before.get(key).unwrap_or(&Value::Null) != after.get(key).unwrap_or(&Value::Null);
        if changed && !snapshot.production_paths.contains(&key.to_text().as_str()) {
            return Err(code("CAPABILITY_DENIED"));
        }
    }

    Ok(())
}

/// `Directory::molly($workspace, $relative)`: an error is a `RuntimeException`.
fn molly_path_is_inside(workspace: &str, relative: &str) -> Result<(), Stop> {
    let root = workspace.replace('\\', "/");
    let root = root.trim_end_matches('/');
    let real = std::fs::canonicalize(root).map_err(|_| environment())?;
    if !real.is_dir() {
        return Err(environment());
    }
    let real_text = real.to_string_lossy().into_owned();
    let mut path = root.to_owned();
    let mut segments = vec![".molly"];
    segments.extend(relative.trim_matches('/').split('/'));
    for segment in segments {
        if segment.is_empty() {
            continue;
        }
        if segment == "." || segment == ".." {
            return Err(environment());
        }
        path.push('/');
        path.push_str(segment);
        if is_link(Path::new(&path)) {
            return Err(environment());
        }
        if !Path::new(&path).exists() {
            break;
        }
        let resolved = std::fs::canonicalize(&path).map_err(|_| environment())?;
        if !resolved
            .to_string_lossy()
            .starts_with(&format!("{real_text}/"))
        {
            return Err(environment());
        }
    }

    Ok(())
}

/// `RecordSeamAttempt::verify($artifacts, $workspace)`, called with `$result['artifacts'] ?? []`.
pub fn verify_artifacts(artifacts: Option<&Value>, workspace: &str) -> Result<(), Stop> {
    let artifacts = match artifacts {
        None => return Err(code("ARTIFACT_MISSING")),
        Some(Value::Array(array)) if array.is_empty() => return Err(code("ARTIFACT_MISSING")),
        Some(Value::Array(array)) => array,
        Some(_) => return Err(environment()),
    };
    let prefix = format!("{}/.molly/", workspace.trim_end_matches('/'));
    for (_, artifact) in artifacts.iter() {
        let path = text(get(artifact, "path"));
        let Some(path) = path.filter(|path| path.starts_with(&prefix)) else {
            return Err(code("ARTIFACT_MISSING"));
        };
        molly_path_is_inside(workspace, &path[prefix.len()..])?;
        let expected = text(get(artifact, "sha256"));
        let file = Path::new(path);
        let matches = file.is_file()
            && std::fs::read(file)
                .map_err(|_| environment())
                .map(|bytes| Some(sha256(&bytes).as_str()) == expected)?;
        if !matches {
            return Err(code("ARTIFACT_DIGEST_MISMATCH"));
        }
    }

    Ok(())
}
