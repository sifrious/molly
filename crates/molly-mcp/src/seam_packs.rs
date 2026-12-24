//! Instruction packs, ported from `src/Seams/InstructionPacks.php`, `src/Seams/PackFiles.php` and
//! the `composer.lock` read of `src/Knowledge/ComposerLock.php`.
//!
//! Every path goes through [`pack_path`], which is `PackFiles::path`: a relative path without hidden
//! segments, resolved under the real path of the root, and refused when any segment is a symbolic
//! link. Output keys follow the order PHP builds its arrays in.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::php_json::{self, Slashes};
use crate::seam_error::SeamFailure;
use crate::server::MollyConfig;
use crate::validator::{Rule, Rules, validate};
use crate::{seam_schema, seam_semver};

/// `InstructionPacks::FILES`.
pub const FILES: [&str; 7] = [
    "manifest.json",
    "instructions.md",
    "input.schema.json",
    "plan.json",
    "examples/good.pest.stub",
    "examples/bad.pest.stub",
    "templates/feature.pest.stub",
];

/// `config('molly-seams.path')`.
const OVERRIDES: &str = "resources/molly/seams";
/// `config('molly-seams.max_file_bytes')`.
const MAX_FILE_BYTES: u64 = 262_144;
/// `config('molly-seams.max_pack_bytes')`.
const MAX_PACK_BYTES: usize = 2_097_152;

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `new Workspace($path)`: the real path of an existing directory, or the `WORKSPACE_INVALID` error.
pub fn real_directory(path: &Path) -> Result<PathBuf, SeamFailure> {
    if let Ok(real) = std::fs::canonicalize(path)
        && real.is_dir()
    {
        return Ok(real);
    }
    let reason = if path.exists() {
        " is not a directory"
    } else {
        " does not exist"
    };
    Err(SeamFailure::from_message(&format!(
        "WORKSPACE_INVALID: {}{reason}. Choose an existing project directory.",
        path.display()
    )))
}

/// `PackFiles::path`.
pub fn pack_path(root: &Path, relative: &str) -> Result<PathBuf, SeamFailure> {
    let allowed = Regex::new(r"^[a-zA-Z0-9_-]+(?:[./][a-zA-Z0-9_-]+)*$").expect("path regex");
    if !allowed.is_match(relative) {
        return Err(SeamFailure::new(
            "PATH_OUTSIDE_WORKSPACE",
            "Use a relative path without hidden segments or traversal.",
            relative,
        ));
    }
    let mut path = real_directory(root)?;
    for segment in relative.split('/') {
        path.push(segment);
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(SeamFailure::new(
                "PATH_OUTSIDE_WORKSPACE",
                "Instruction files cannot pass through symbolic links.",
                relative,
            ));
        }
    }
    Ok(path)
}

/// `PackFiles::read`.
pub fn read_file(root: &Path, relative: &str, code: &str) -> Result<String, SeamFailure> {
    let path = pack_path(root, relative)?;
    let shown = text(&path);
    let bytes = if path.is_file() {
        std::fs::read(&path).ok()
    } else {
        None
    };
    let Some(bytes) = bytes else {
        return Err(SeamFailure::new(
            code,
            "A required instruction file is missing or unreadable.",
            &shown,
        )
        .expected(json!("readable regular file"))
        .observed(json!("missing")));
    };
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(SeamFailure::new(
            code,
            "The instruction file exceeds the configured byte limit.",
            &shown,
        ));
    }
    String::from_utf8(bytes).map_err(|_| {
        SeamFailure::new(
            code,
            "Instruction files must contain readable UTF-8 text.",
            &shown,
        )
    })
}

fn depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// `PackFiles::json`: a non-empty JSON object, decoded to the depth PHP allows (64).
pub fn json_object(bytes: &str, path: &str) -> Result<Value, SeamFailure> {
    let value: Value = match serde_json::from_str(bytes) {
        Ok(value) if depth(&value) <= 64 => value,
        _ => {
            return Err(SeamFailure::new(
                "INSTRUCTION_PACK_INVALID",
                "The instruction file contains invalid JSON.",
                path,
            ));
        }
    };
    match &value {
        Value::Object(map) if !map.is_empty() => Ok(value),
        _ => Err(SeamFailure::new(
            "INSTRUCTION_PACK_INVALID",
            "The instruction file must contain a JSON object.",
            path,
        )),
    }
}

/// A float as `json_encode` writes it with `JSON_PRESERVE_ZERO_FRACTION`, or `None` outside the range this port checks.
pub fn float_text(float: f64) -> Option<String> {
    if float == 0.0 {
        return Some(
            if float.is_sign_negative() {
                "-0.0"
            } else {
                "0.0"
            }
            .to_owned(),
        );
    }
    let size = float.abs();
    if !(1e-4..1e15).contains(&size) {
        return None;
    }
    let shown = format!("{float}");
    Some(if shown.contains('.') {
        shown
    } else {
        format!("{shown}.0")
    })
}

fn canonical_into(value: &Value, out: &mut String, sorted: bool) -> Result<(), SeamFailure> {
    match value {
        Value::Object(map) if map.is_empty() => out.push_str("[]"),
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            if sorted {
                keys.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            }
            out.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&php_json::encode(
                    &Value::String(key.clone()),
                    Slashes::Plain,
                ));
                out.push(':');
                canonical_into(&map[key.as_str()], out, sorted)?;
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical_into(item, out, sorted)?;
            }
            out.push(']');
        }
        Value::Number(number) if number.is_f64() => {
            let float = number.as_f64().unwrap_or(0.0);
            out.push_str(&float_text(float).ok_or_else(|| {
                SeamFailure::unavailable(
                    "canonical JSON",
                    "a float outside 0.0001 to 1e15 is not formatted like PHP.",
                )
            })?);
        }
        other => out.push_str(&php_json::encode(other, Slashes::Plain)),
    }
    Ok(())
}

/// `PackFiles::canonical`: keys sorted at every depth, `JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION`.
pub fn canonical(value: &Value) -> Result<String, SeamFailure> {
    let mut out = String::new();
    canonical_into(value, &mut out, true)?;
    Ok(out)
}

/// `json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION)`: keys keep their order.
pub fn encode_plain(value: &Value) -> Result<String, SeamFailure> {
    let mut out = String::new();
    canonical_into(value, &mut out, false)?;
    Ok(out)
}

/// One file of a loaded pack.
#[derive(Debug, Clone)]
pub struct PackFile {
    pub path: String,
    pub contents: String,
    pub sha256: String,
}

/// What `InstructionPacks::load` returns.
#[derive(Debug, Clone)]
pub struct Pack {
    pub manifest: Value,
    pub schema: Value,
    pub plan: Value,
    pub files: Vec<(String, PackFile)>,
    pub digest: String,
}

impl Pack {
    pub fn file(&self, relative: &str) -> Option<&PackFile> {
        self.files
            .iter()
            .find(|(name, _)| name == relative)
            .map(|(_, file)| file)
    }

    pub fn contents(&self, relative: &str) -> &str {
        self.file(relative)
            .map_or("", |file| file.contents.as_str())
    }

    fn files_value(&self) -> Value {
        let mut map = Map::new();
        for (name, file) in &self.files {
            map.insert(
                name.clone(),
                json!({"path": file.path, "contents": file.contents, "sha256": file.sha256}),
            );
        }
        Value::Object(map)
    }
}

/// `InstructionPacks::inspect`, before it is turned into an array.
#[derive(Debug, Clone)]
pub struct Inspected {
    pub pack: Pack,
    pub application: bool,
    pub source_path: String,
    pub published_version: Value,
    pub local_changes: Vec<String>,
}

impl Inspected {
    pub fn to_value(&self) -> Value {
        json!({
            "manifest": self.pack.manifest,
            "schema": self.pack.schema,
            "plan": self.pack.plan,
            "files": self.pack.files_value(),
            "digest": self.pack.digest,
            "source": if self.application { "application" } else { "package" },
            "source_path": self.source_path,
            "published_version": self.published_version,
            "local_changes": self.local_changes,
        })
    }
}

/// `InstructionPacks::bundledPath`.
pub fn bundled_path(config: &MollyConfig) -> PathBuf {
    config.package_root.join("resources/seams/packs")
}

fn manifest_rules(id: &str) -> Rules {
    vec![
        (
            "seam_id",
            vec![Rule::Required, Rule::InList(vec![id.to_owned()])],
        ),
        (
            "pack_version",
            vec![Rule::Required, Rule::Regex(r"\A[0-9]+\.[0-9]+\.[0-9]+\z")],
        ),
        ("template_version", vec![Rule::Required, Rule::String]),
        (
            "package",
            vec![Rule::Required, Rule::ArrayKeys(&["name", "versions"])],
        ),
        ("package.name", vec![Rule::Required, Rule::String]),
        ("package.versions", vec![Rule::Required, Rule::String]),
        (
            "source_guide_id",
            vec![Rule::Required, Rule::Regex(r"\AMME-[0-9]+\z")],
        ),
        ("guide_url", vec![Rule::Required, Rule::Url]),
        (
            "tickets",
            vec![
                Rule::Required,
                Rule::ArrayKeys(&["parent", "generator", "verification"]),
            ],
        ),
        (
            "tickets.*",
            vec![Rule::Required, Rule::Regex(r"\AMME-[0-9]+\z")],
        ),
        ("layer", vec![Rule::Required, Rule::String]),
        ("files", vec![Rule::Required, Rule::Array]),
        ("adapter", vec![Rule::Required, Rule::String]),
        (
            "capabilities",
            vec![Rule::Required, Rule::Array, Rule::Min(1)],
        ),
        ("capabilities.*", vec![Rule::Required, Rule::String]),
    ]
}

fn plan_rules() -> Rules {
    vec![
        ("schema_version", vec![Rule::Required, Rule::In(&["1"])]),
        ("steps", vec![Rule::Required, Rule::Array, Rule::Min(1)]),
        (
            "steps.*",
            vec![
                Rule::Required,
                Rule::ArrayKeys(&["id", "handler", "arguments", "after"]),
            ],
        ),
        (
            "steps.*.id",
            vec![
                Rule::Required,
                Rule::String,
                Rule::Distinct,
                Rule::Regex(r"\A[a-z][a-z0-9_-]*\z"),
            ],
        ),
        ("steps.*.handler", vec![Rule::Required, Rule::String]),
        ("steps.*.arguments", vec![Rule::Present, Rule::Array]),
        ("steps.*.after", vec![Rule::Present, Rule::Array]),
        ("steps.*.after.*", vec![Rule::Required, Rule::String]),
    ]
}

fn values_of(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    }
}

/// `InstructionPacks::load`.
pub fn load(root: &Path, id: &str, missing_code: &str) -> Result<Pack, SeamFailure> {
    let shown_root = text(root);
    if !root.is_dir() {
        return Err(SeamFailure::new(
            missing_code,
            "No complete instruction pack exists for this seam.",
            &shown_root,
        ));
    }
    let mut files: Vec<(String, PackFile)> = Vec::new();
    let mut total = 0usize;
    for file in FILES {
        let bytes = read_file(root, file, missing_code)?;
        total += bytes.len();
        if total > MAX_PACK_BYTES {
            return Err(SeamFailure::new(
                "INSTRUCTION_PACK_INVALID",
                "The pack exceeds the configured byte limit.",
                &shown_root,
            ));
        }
        let sha256 = sha256_hex(bytes.as_bytes());
        files.push((
            file.to_owned(),
            PackFile {
                path: format!("{shown_root}/{file}"),
                contents: bytes,
                sha256,
            },
        ));
    }
    let contents = |name: &str| {
        files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, f)| f.contents.clone())
            .unwrap_or_default()
    };
    let manifest_path = format!("{shown_root}/manifest.json");
    let manifest = json_object(&contents("manifest.json"), &manifest_path)?;
    if manifest.get("schema_version").and_then(Value::as_i64) != Some(1) {
        return Err(SeamFailure::new(
            "INSTRUCTION_SCHEMA_UNSUPPORTED",
            "Use instruction pack schema version 1.",
            &manifest_path,
        )
        .expected(json!(1))
        .observed(
            manifest
                .get("schema_version")
                .cloned()
                .unwrap_or(Value::Null),
        ));
    }
    let failures = validate(&manifest, &manifest_rules(id));
    if !failures.is_empty() || manifest.get("files") != Some(&json!(FILES)) {
        return Err(SeamFailure::new(
            "INSTRUCTION_PACK_INVALID",
            "The manifest must identify the seam and every versioned file.",
            &manifest_path,
        )
        .expected(json!(FILES))
        .observed(failures.to_value()));
    }
    let schema_path = format!("{shown_root}/input.schema.json");
    let schema = json_object(&contents("input.schema.json"), &schema_path)?;
    seam_schema::handle_empty_object(&schema, &schema_path)?;
    let plan_path = format!("{shown_root}/plan.json");
    let plan = json_object(&contents("plan.json"), &plan_path)?;
    let failures = validate(&plan, &plan_rules());
    let extra_keys = plan.as_object().is_some_and(|map| {
        map.keys()
            .any(|key| key != "schema_version" && key != "steps")
    });
    if !failures.is_empty() || extra_keys {
        return Err(SeamFailure::new(
            "INSTRUCTION_PACK_INVALID",
            "Plan steps select handlers, arguments and earlier prerequisites only.",
            &plan_path,
        )
        .observed(failures.to_value()));
    }
    let mut seen: Vec<String> = Vec::new();
    for step in values_of(&plan["steps"]) {
        let after = &step["after"];
        let unmet = values_of(after).iter().any(|name| {
            name.as_str()
                .is_none_or(|text| !seen.iter().any(|earlier| earlier == text))
        });
        if unmet {
            return Err(SeamFailure::new(
                "INSTRUCTION_PACK_INVALID",
                "Each prerequisite must name an earlier step. Cycles are not allowed.",
                &plan_path,
            )
            .expected(json!(seen))
            .observed(after.clone()));
        }
        seen.push(step["id"].as_str().unwrap_or_default().to_owned());
    }
    let mut hashes = Map::new();
    for (name, file) in &files {
        hashes.insert(name.clone(), Value::String(file.sha256.clone()));
    }
    let digest = sha256_hex(canonical(&Value::Object(hashes))?.as_bytes());
    Ok(Pack {
        manifest,
        schema,
        plan,
        files,
        digest,
    })
}

/// `InstructionPacks::id`.
fn check_id(id: &str) -> Result<(), SeamFailure> {
    let shape =
        Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*/[a-z0-9]+(?:-[a-z0-9]+)*$").expect("id regex");
    if shape.is_match(id) {
        Ok(())
    } else {
        Err(SeamFailure::new(
            "INPUT_INVALID",
            "Use a package/seam identifier from the seam list.",
            id,
        ))
    }
}

/// `InstructionPacks::publication`: the `publication.json` beside the pack, or `Null` when there is none.
fn publication(root: &Path) -> Result<Value, SeamFailure> {
    let path = pack_path(root, "publication.json")?;
    if !path.is_file() {
        return Ok(Value::Null);
    }
    json_object(
        &read_file(root, "publication.json", "INSTRUCTION_PACK_INVALID")?,
        &text(&path),
    )
}

/// `InstructionPacks::compatible`.
fn compatible(workspace: &Path, manifest: &Value) -> Result<(), SeamFailure> {
    let path = pack_path(workspace, "composer.lock")?;
    let shown = text(&path);
    if !path.is_file() {
        return Err(SeamFailure::new(
            "PACKAGE_UNAVAILABLE",
            "Commit composer.lock before creating a seam plan.",
            &shown,
        ));
    }
    let lock = read_lock(workspace)?;
    let name = manifest["package"]["name"].as_str().unwrap_or_default();
    let constraint = manifest["package"]["versions"].as_str().unwrap_or_default();
    let Some(version) = lock
        .iter()
        .rev()
        .find(|(package, _)| package == name)
        .map(|(_, version)| version.clone())
    else {
        return Err(SeamFailure::new(
            "PACKAGE_UNAVAILABLE",
            "The seam package is not recorded in composer.lock.",
            &shown,
        )
        .expected(json!(name))
        .observed(Value::Null));
    };
    match seam_semver::satisfies(&version, constraint) {
        Ok(true) => Ok(()),
        Ok(false) => Err(SeamFailure::new(
            "VERSION_UNSUPPORTED",
            "The locked package version is outside the pack support range.",
            &shown,
        )
        .expected(json!(constraint))
        .observed(json!(version))),
        Err(seam_semver::SemverError::Invalid(_)) => Err(SeamFailure::new(
            "INSTRUCTION_PACK_INVALID",
            "The manifest contains an invalid package version constraint.",
            "manifest.json",
        )),
        Err(seam_semver::SemverError::Unsupported(reason)) => Err(SeamFailure::unavailable(
            "inspect",
            &format!("the version check meets {reason}, which the Rust server does not evaluate."),
        )),
    }
}

/// `ComposerLock::read($workspace)['packages']`, with its `RuntimeException` messages.
fn read_lock(workspace: &Path) -> Result<Vec<(String, String)>, SeamFailure> {
    let root = workspace.to_string_lossy().replace('\\', "/");
    let lock_path = format!("{}/composer.lock", root.trim_end_matches('/'));
    let Ok(contents) = std::fs::read_to_string(&lock_path) else {
        return Err(SeamFailure::from_message(
            "COMPOSER_LOCK_MISSING: Project initialization requires composer.lock so Molly can pin graph versions.",
        ));
    };
    molly_knowledge::composer_lock::summarize(&contents)
        .map(|summary| summary.packages)
        .map_err(|message| SeamFailure::from_message(&message))
}

/// `InstructionPacks::inspect`.
pub fn inspect_pack(
    config: &MollyConfig,
    workspace: &str,
    id: &str,
    check_package: bool,
) -> Result<Inspected, SeamFailure> {
    check_id(id)?;
    let workspace = Path::new(workspace);
    let local = pack_path(workspace, &format!("{OVERRIDES}/{id}"))?;
    let override_exists = local.exists();
    if override_exists && !local.is_dir() {
        return Err(SeamFailure::new(
            "INSTRUCTION_OVERRIDE_INCOMPLETE",
            "The application pack must be a complete directory.",
            &text(&local),
        ));
    }
    let root = if override_exists {
        local
    } else {
        pack_path(&bundled_path(config), id)?
    };
    let code = if override_exists {
        "INSTRUCTION_OVERRIDE_INCOMPLETE"
    } else {
        "INSTRUCTION_PACK_INVALID"
    };
    let pack = load(&root, id, code)?;
    if check_package {
        compatible(workspace, &pack.manifest)?;
    }
    let original = publication(&root)?;
    let mut changes = Vec::new();
    for (name, file) in &pack.files {
        let before = original
            .get("files")
            .and_then(|files| files.get(name.as_str()))
            .and_then(Value::as_str);
        if before.is_none_or(|bytes| sha256_hex(bytes.as_bytes()) != file.sha256) {
            changes.push(name.clone());
        }
    }
    Ok(Inspected {
        pack,
        application: override_exists,
        source_path: text(&root),
        published_version: original.get("pack_version").cloned().unwrap_or(Value::Null),
        local_changes: changes,
    })
}

/// `InstructionPacks::inspect` as the array the tools return.
pub fn inspect(
    config: &MollyConfig,
    workspace: &str,
    id: &str,
    check_package: bool,
) -> Result<Value, SeamFailure> {
    inspect_pack(config, workspace, id, check_package).map(|inspected| inspected.to_value())
}

/// `glob($directory.'/*/*/manifest.json')`: sorted by full path, without dot entries.
fn glob_manifests(directory: &Path) -> Vec<PathBuf> {
    let children = |path: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(path)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
                    .map(|entry| entry.path())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut found = Vec::new();
    for package in children(directory) {
        if !package.is_dir() {
            continue;
        }
        for seam in children(&package) {
            let manifest = seam.join("manifest.json");
            if std::fs::symlink_metadata(&manifest).is_ok() {
                found.push(manifest);
            }
        }
    }
    found.sort_by(|a, b| text(a).as_bytes().cmp(text(b).as_bytes()));
    found
}

fn seam_id_of(manifest_path: &Path) -> String {
    let seam = manifest_path.parent().unwrap_or(manifest_path);
    let package = seam.parent().unwrap_or(seam);
    let name = |path: &Path| {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    format!("{}/{}", name(package), name(seam))
}

/// `InstructionPacks::list`.
pub fn list(config: &MollyConfig, workspace: &str) -> Result<Value, SeamFailure> {
    let mut paths = glob_manifests(&bundled_path(config));
    let overrides = pack_path(Path::new(workspace), OVERRIDES)?;
    paths.extend(glob_manifests(&overrides));
    let mut seen: HashSet<String> = HashSet::new();
    let mut rows = Vec::new();
    for path in paths {
        let id = seam_id_of(&path);
        if !seen.insert(id.clone()) {
            continue;
        }
        match inspect_pack(config, workspace, &id, true) {
            Ok(pack) => {
                let value = pack.to_value();
                rows.push(json!({
                    "id": id, "manifest": value["manifest"], "source": value["source"], "digest": value["digest"],
                }));
            }
            Err(error) => rows.push(json!({"id": id, "error": error.to_value()})),
        }
    }
    Ok(Value::Array(rows))
}

/// `InstructionPacks::compare`.
pub fn compare(config: &MollyConfig, workspace: &str, id: &str) -> Result<Value, SeamFailure> {
    check_id(id)?;
    let mut root = pack_path(Path::new(workspace), &format!("{OVERRIDES}/{id}"))?;
    if !root.is_dir() {
        root = pack_path(&bundled_path(config), id)?;
    }
    let mut local: Vec<(&str, Option<String>)> = Vec::new();
    for file in FILES {
        let present = pack_path(&root, file)?.is_file();
        local.push((
            file,
            if present {
                Some(read_file(&root, file, "INSTRUCTION_PACK_INVALID")?)
            } else {
                None
            },
        ));
    }
    let local_manifest = local
        .iter()
        .find(|(name, _)| *name == "manifest.json")
        .and_then(|(_, contents)| contents.as_deref())
        .and_then(|contents| json_object(contents, &format!("{}/manifest.json", text(&root))).ok())
        .unwrap_or(Value::Null);
    let new = load(
        &pack_path(&bundled_path(config), id)?,
        id,
        "INSTRUCTION_PACK_INVALID",
    )?;
    let original = publication(&root)?;
    let mut rows = Map::new();
    let mut conflicts = Vec::new();
    for path in FILES {
        let base = original
            .get("files")
            .and_then(|files| files.get(path))
            .cloned()
            .unwrap_or(Value::Null);
        let ours = local
            .iter()
            .find(|(name, _)| *name == path)
            .and_then(|(_, contents)| contents.clone())
            .map_or(Value::Null, Value::String);
        let theirs = Value::String(new.contents(path).to_owned());
        let conflict = base.is_null() || (ours != base && theirs != base && ours != theirs);
        if conflict {
            conflicts.push(path);
        }
        rows.insert(
            path.to_owned(),
            json!({
                "original": base, "local": ours, "package": theirs,
                "local_changed": ours != base, "package_changed": theirs != base,
                "conflict": conflict,
            }),
        );
    }
    Ok(json!({
        "id": id,
        "original_version": original.get("pack_version").cloned().unwrap_or(Value::Null),
        "local_version": local_manifest.get("pack_version").cloned().unwrap_or(Value::Null),
        "package_version": new.manifest["pack_version"],
        "files": rows,
        "conflicts": conflicts,
        "error": if conflicts.is_empty() { Value::Null } else { json!("INSTRUCTION_UPGRADE_CONFLICT") },
        "next_action": "Review all three versions, edit the complete application pack, then create a new plan revision. This comparison does not write files.",
    }))
}

fn package_file(config: &MollyConfig, relative: &str) -> Result<String, SeamFailure> {
    read_file(&config.package_root, relative, "INSTRUCTION_PACK_INVALID")
}

/// `InstructionPacks::catalogue`.
pub fn catalogue(config: &MollyConfig) -> Result<Value, SeamFailure> {
    json_object(
        &package_file(config, "resources/seams/catalogue.json")?,
        "catalogue.json",
    )
}

/// `InstructionPacks::coverage`: the recorded cross-language adjudications.
pub fn coverage(config: &MollyConfig) -> Result<Value, SeamFailure> {
    json_object(
        &package_file(config, "resources/seams/coverage.json")?,
        "coverage.json",
    )
}

/// The SHA-1 of `data`, for the Git blob hash.
fn sha1(data: &[u8]) -> String {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut words = [0u32; 80];
        for (index, chunk) in block.chunks(4).enumerate() {
            words[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for index in 16..80 {
            words[index] =
                (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16])
                    .rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (index, word) in words.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = next;
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(value);
        }
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

/// `InstructionPacks::catalogueBlob`: the Git blob hash of the catalogue file's bytes.
pub fn catalogue_blob(config: &MollyConfig) -> Result<String, SeamFailure> {
    let bytes = package_file(config, "resources/seams/catalogue.json")?;
    let mut blob = format!("blob {}\0", bytes.len()).into_bytes();
    blob.extend_from_slice(bytes.as_bytes());
    Ok(sha1(&blob))
}

/// `InstructionPacks::bundledManifests`.
pub fn bundled_manifests(config: &MollyConfig) -> Result<Vec<Value>, SeamFailure> {
    let mut rows = Vec::new();
    for path in glob_manifests(&bundled_path(config)) {
        let root = path.parent().unwrap_or(&path).to_path_buf();
        let pack = load(&root, &seam_id_of(&path), "INSTRUCTION_PACK_INVALID")?;
        let conformance = if root.join("conformance.json").is_file() {
            let file = format!("{}/conformance.json", text(&root));
            read_file(&root, "conformance.json", "INSTRUCTION_PACK_INVALID")
                .and_then(|bytes| json_object(&bytes, &file))
        } else {
            Ok(Value::Null)
        };
        let (conformance, error) = match conformance {
            Ok(value) => (value, Value::Null),
            Err(error) => (Value::Null, Value::String(error.full_message())),
        };
        let manifest = &pack.manifest;
        let steps: Vec<Value> = values_of(&pack.plan["steps"])
            .iter()
            .map(|step| step["id"].clone())
            .collect();
        rows.push(json!({
            "id": manifest["seam_id"], "source_guide_id": manifest["source_guide_id"],
            "package": manifest["package"]["name"], "versions": manifest["package"]["versions"],
            "pack_version": manifest["pack_version"], "steps": steps, "digest": pack.digest,
            "conformance": conformance, "conformance_error": error,
        }));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_git_blob_hashes() {
        assert_eq!(sha1(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        // `printf 'hello\n' | git hash-object --stdin`
        assert_eq!(
            sha1(b"blob 6\0hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
    }

    #[test]
    fn canonical_sorts_keys_and_keeps_zero_fractions() {
        let value = json!({"b": 1.0, "a": {"z": [1, {"y": 2, "x": "é/"}], "e": {}}});
        assert_eq!(
            canonical(&value).expect("canonical"),
            r#"{"a":{"e":[],"z":[1,{"x":"é/","y":2}]},"b":1.0}"#
        );
    }

    #[test]
    fn json_object_rejects_lists_empty_objects_and_deep_nesting() {
        assert!(json_object("[1]", "p").is_err());
        assert!(json_object("{}", "p").is_err());
        assert!(json_object("{\"a\":1}", "p").is_ok());
        let deep = format!("{}1{}", "[".repeat(65), "]".repeat(65));
        assert!(json_object(&format!("{{\"a\":{deep}}}"), "p").is_err());
        assert_eq!(
            json_object("{", "p").expect_err("invalid").message,
            "The instruction file contains invalid JSON."
        );
    }

    #[test]
    fn paths_refuse_traversal_and_missing_roots() {
        let root = std::env::temp_dir();
        assert_eq!(
            pack_path(&root, "../x").expect_err("outside").code,
            "PATH_OUTSIDE_WORKSPACE"
        );
        assert_eq!(
            pack_path(&root, ".hidden/x").expect_err("hidden").code,
            "PATH_OUTSIDE_WORKSPACE"
        );
        let missing = root.join("molly-no-such-directory-9516");
        let failure = pack_path(&missing, "a/b").expect_err("missing root");
        assert_eq!(failure.code, "WORKSPACE_INVALID");
        assert!(
            failure
                .message
                .ends_with("does not exist. Choose an existing project directory.")
        );
    }

    #[test]
    fn ids_name_one_package_and_one_seam() {
        assert!(check_id("laravel-framework/commands").is_ok());
        assert!(check_id("Laravel/commands").is_err());
        assert!(check_id("a/b/c").is_err());
        assert!(check_id("a/b\n").is_err());
    }
}
