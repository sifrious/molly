//! `validate`, ported from `src/Actions/PreviewSeamTests.php` with the `Workspace` reads it uses
//! (`taskPaths`, `read`, `resolve`) and the two test adapters of `src/Seams`.

use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::php_json::php_assoc;
use crate::seam_error::SeamFailure;
use crate::seam_packs::{
    self, Pack, canonical, json_object, read_file, real_directory, sha256_hex,
};
use crate::seam_schema;
use crate::server::MollyConfig;

/// `config('molly.max_files')`.
const MAX_FILES: usize = 8;
/// `config('molly.max_file_bytes')`.
const MAX_FILE_BYTES: u64 = 65_536;

/// `PreviewSeamTests::ADAPTERS`: the adapter name and the core input schema each one requires.
fn adapter_core(adapter: &str) -> Option<&'static str> {
    match adapter {
        "http" => Some("laravel-framework/controllers/input.schema.json"),
        "console" => Some("laravel-framework/commands/input.schema.json"),
        _ => None,
    }
}

fn runtime(message: &str) -> SeamFailure {
    SeamFailure::from_message(message)
}

/// `PreviewSeamTests::handle`.
pub fn validate(
    config: &MollyConfig,
    workspace: &str,
    seam: &str,
    contract: &Value,
) -> Result<Value, SeamFailure> {
    let inspected = seam_packs::inspect_pack(config, workspace, seam, true)?;
    from_pack(config, workspace, &inspected.pack, contract)
}

/// `PreviewSeamTests::template`: the pack's test template once it passes the rules every preview applies.
pub fn template(pack: &Pack) -> Result<String, SeamFailure> {
    let template = pack.contents("templates/feature.pest.stub");
    let invalid = |message: &str| {
        SeamFailure::new(
            "INSTRUCTION_PACK_INVALID",
            message,
            "templates/feature.pest.stub",
        )
    };
    if template.matches("{{cases}}").count() != 1 {
        return Err(invalid(
            "The template must contain exactly one {{cases}} placeholder.",
        ));
    }
    if !only_tag_whitespace_and_comments(&template.replace("{{cases}}", "")) {
        return Err(invalid(
            "Keep PHP setup in registered handlers. Templates contain the PHP opening tag, comments and {{cases}}.",
        ));
    }
    Ok(template.to_owned())
}

/// True when `token_get_all` yields only `T_OPEN_TAG`, `T_WHITESPACE`, `T_COMMENT` and `T_DOC_COMMENT`.
fn only_tag_whitespace_and_comments(source: &str) -> bool {
    let Some(rest) = source.strip_prefix("<?php") else {
        return source.is_empty();
    };
    let bytes = rest.as_bytes();
    let mut index = 0;
    // `<?php` takes one whitespace character, or `\r\n`, into the same token. Any other next byte
    // would make the tag part of a longer word, which PHP lexes as inline HTML after a bare tag.
    if let Some(first) = bytes.first() {
        if !matches!(first, b' ' | b'\t' | b'\n' | b'\r') {
            return false;
        }
        index = 1;
    }
    while index < bytes.len() {
        match bytes[index] {
            b' ' | b'\t' | b'\n' | b'\r' => index += 1,
            b'#' if bytes.get(index + 1) == Some(&b'[') => return false,
            b'#' => index = line_comment_end(bytes, index),
            b'/' if bytes.get(index + 1) == Some(&b'/') => index = line_comment_end(bytes, index),
            b'/' if bytes.get(index + 1) == Some(&b'*') => match rest[index + 2..].find("*/") {
                Some(end) => index += 2 + end + 2,
                None => return true,
            },
            _ => return false,
        }
        if index == usize::MAX {
            return false;
        }
    }
    true
}

/// The end of a `//` or `#` comment. A `?>` ends it as a close tag, which is not allowed.
fn line_comment_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
        if bytes[index] == b'?' && bytes.get(index + 1) == Some(&b'>') {
            return usize::MAX;
        }
        index += 1;
    }
    index
}

/// `Workspace` for one directory: the reads a seam preview needs.
struct Workspace {
    path: PathBuf,
}

impl Workspace {
    fn open(path: &str) -> Result<Self, SeamFailure> {
        Ok(Self {
            path: real_directory(Path::new(path))?,
        })
    }

    /// `Workspace::resolve`.
    fn resolve(&self, path: &str) -> Result<PathBuf, SeamFailure> {
        let allowed =
            Regex::new(r"^(?:app|routes|resources|tests)/[A-Za-z0-9_./-]+$").expect("path regex");
        if !allowed.is_match(path) {
            return Err(runtime(
                "PATH_INVALID: Select relative files under app, routes, resources, or tests.",
            ));
        }
        let mut absolute = self.path.clone();
        for segment in path.split('/') {
            if segment.is_empty() || segment.starts_with('.') {
                return Err(runtime(
                    "PATH_INVALID: Hidden files and relative traversal are not allowed.",
                ));
            }
            absolute.push(segment);
            if std::fs::symlink_metadata(&absolute).is_ok_and(|meta| meta.file_type().is_symlink())
            {
                return Err(runtime(
                    "PATH_INVALID: Selected files must not pass through symbolic links.",
                ));
            }
        }
        if absolute.exists() && !absolute.is_file() {
            return Err(runtime(
                "PATH_INVALID: Select regular files, not directories or special files.",
            ));
        }
        Ok(absolute)
    }

    /// `Workspace::read`: each file's bytes, or `None` for a file that does not exist.
    fn read(&self, paths: &[String]) -> Result<Vec<Option<Vec<u8>>>, SeamFailure> {
        let mut unique: Vec<&String> = paths.iter().collect();
        unique.sort();
        unique.dedup();
        if paths.is_empty() || paths.len() > MAX_FILES || unique.len() != paths.len() {
            return Err(runtime(&format!(
                "FILES_INVALID: Choose between 1 and {MAX_FILES} different files."
            )));
        }
        let mut files = Vec::new();
        for path in paths {
            let absolute = self.resolve(path)?;
            if absolute.is_file()
                && absolute
                    .metadata()
                    .is_ok_and(|meta| meta.len() > MAX_FILE_BYTES)
            {
                return Err(runtime(&format!(
                    "FILE_TOO_LARGE: {path} exceeds the context limit."
                )));
            }
            let contents = if absolute.exists() {
                std::fs::read(&absolute).ok()
            } else {
                None
            };
            if contents
                .as_ref()
                .is_some_and(|bytes| bytes.len() as u64 > MAX_FILE_BYTES)
            {
                return Err(runtime(&format!(
                    "FILE_TOO_LARGE: {path} exceeds the context limit."
                )));
            }
            files.push(contents);
        }
        Ok(files)
    }

    /// Relative names of the files under `directory`, as `File::allFiles` lists them (no dot entries).
    fn all_files(directory: &Path, prefix: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            if path.is_dir() && !is_link {
                Self::all_files(&path, &format!("{prefix}{name}/"), out);
            } else if path.is_file() {
                out.push(format!("{prefix}{name}"));
            }
        }
    }

    /// `Workspace::sourceFiles`.
    fn source_files(&self, limit: usize) -> Vec<String> {
        let mut files = Vec::new();
        for root in ["routes", "app", "resources/views"] {
            let directory = self.path.join(root);
            if std::fs::symlink_metadata(&directory).is_ok_and(|meta| meta.file_type().is_symlink())
                || !directory.is_dir()
            {
                continue;
            }
            let mut paths = Vec::new();
            Self::all_files(&directory, &format!("{root}/"), &mut paths);
            paths.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            for path in paths {
                if self.resolve(&path).is_ok() {
                    files.push(path);
                }
                if files.len() >= limit {
                    return files;
                }
            }
        }
        files
    }

    /// `ChoiceRequired::fromList` as the exception message reads it.
    fn choice(message: &str, values: Vec<String>) -> SeamFailure {
        let mut unique: Vec<String> = Vec::new();
        for value in values {
            if !unique.contains(&value) {
                unique.push(value);
            }
        }
        let listed: Vec<&String> = unique.iter().take(20).collect();
        let tail = if unique.is_empty() {
            " Molly found nothing to offer.".to_owned()
        } else {
            let more = unique.len() - listed.len();
            let names: Vec<&str> = listed.iter().map(|name| name.as_str()).collect();
            let extra = if more > 0 {
                format!(", and {more} more")
            } else {
                String::new()
            };
            format!(" Choices: {}{extra}.", names.join(", "))
        };
        runtime(&format!("{message}{tail}"))
    }

    /// `Workspace::taskPaths` without test edits.
    fn task_paths(&self, paths: &[String], test_path: &str) -> Result<(), SeamFailure> {
        if !test_path.starts_with("tests/") || !test_path.ends_with(".php") {
            let mut tests = Vec::new();
            Self::all_files(&self.path.join("tests"), "tests/", &mut tests);
            tests.retain(|path| path.ends_with("Test.php") && self.resolve(path).is_ok());
            tests.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            tests.truncate(200);
            return Err(Self::choice(
                "TEST_PATH_INVALID: Select a PHP test file under tests/.",
                tests,
            ));
        }
        self.resolve(test_path)?;
        let mut unique: Vec<&String> = Vec::new();
        for path in paths {
            if !unique.contains(&path) {
                unique.push(path);
            }
        }
        if unique.len() != paths.len() {
            return Err(runtime("FILES_INVALID: Select a list of file paths."));
        }
        if !unique.iter().any(|path| path.as_str() != test_path) {
            return Err(Self::choice(
                "TEST_PROTECTED: Choose implementation files Molly may change. The required Pest test is read-only unless test edits are explicitly allowed.",
                self.source_files(200),
            ));
        }
        Ok(())
    }
}

/// `var_export($string, true)`.
fn export_string(text: &str) -> String {
    format!(
        "'{}'",
        text.replace('\\', "\\\\")
            .replace('\'', "\\'")
            .replace('\0', "' . \"\\0\" . '")
    )
}

/// A key PHP turns into an integer array key.
fn integer_key(key: &str) -> Option<i64> {
    let parsed: i64 = key.parse().ok()?;
    (parsed.to_string() == key).then_some(parsed)
}

fn export_float(float: f64) -> Result<String, SeamFailure> {
    seam_packs::float_text(float).ok_or_else(|| {
        SeamFailure::unavailable(
            "validate",
            "a float outside 0.0001 to 1e15 is not exported like PHP.",
        )
    })
}

/// `var_export($value, true)` for a decoded JSON value. `level` is PHP's nesting level, 1 at the top.
fn export_value(value: &Value, level: usize, out: &mut String) -> Result<(), SeamFailure> {
    match value {
        Value::Null => out.push_str("NULL"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) if number.is_f64() => {
            out.push_str(&export_float(number.as_f64().unwrap_or(0.0))?)
        }
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => out.push_str(&export_string(text)),
        Value::Array(items) => export_array(
            items.iter().enumerate().map(|(i, v)| (i.to_string(), v)),
            level,
            out,
        )?,
        Value::Object(map) => export_array(map.iter().map(|(k, v)| (k.clone(), v)), level, out)?,
    }
    Ok(())
}

fn export_array<'a>(
    entries: impl Iterator<Item = (String, &'a Value)>,
    level: usize,
    out: &mut String,
) -> Result<(), SeamFailure> {
    if level > 1 {
        out.push('\n');
        out.push_str(&" ".repeat(level - 1));
    }
    out.push_str("array (\n");
    for (key, value) in entries {
        out.push_str(&" ".repeat(level + 1));
        match integer_key(&key) {
            Some(index) => out.push_str(&index.to_string()),
            None => out.push_str(&export_string(&key)),
        }
        out.push_str(" => ");
        export_value(value, level + 2, out)?;
        out.push_str(",\n");
    }
    if level > 1 {
        out.push_str(&" ".repeat(level - 1));
    }
    out.push(')');
    Ok(())
}

fn export(value: &Value) -> Result<String, SeamFailure> {
    let mut out = String::new();
    export_value(value, 1, &mut out)?;
    Ok(out)
}

/// `HttpTestAdapter::renderCase` and `ConsoleTestAdapter::renderCase`.
fn render_case(adapter: &str, case: &Value, baseline: bool) -> Result<String, SeamFailure> {
    let field = |name: &str| case.get(name).cloned().unwrap_or(Value::Null);
    let name = export_string(&format!(
        "seam {}: {}",
        field("id").as_str().unwrap_or_default(),
        field("description").as_str().unwrap_or_default()
    ));
    let expected = field(if baseline { "before" } else { "expected" });
    let part = |name: &str| expected.get(name).cloned().unwrap_or(Value::Null);
    if adapter == "http" {
        let json = match expected.get("json") {
            Some(json) => format!("\n    $response->assertExactJson({});", export(json)?),
            None => String::new(),
        };
        return Ok(format!(
            "it({name}, function () {{\n    $response = $this->json({}, {}, {});\n    $response->assertStatus({});{json}\n}});",
            export(&field("method"))?,
            export(&field("uri"))?,
            export(&field("input"))?,
            export(&part("status"))?,
        ));
    }
    Ok(format!(
        "it({name}, function () {{\n    $this->artisan({}, {})->expectsOutput({})->assertExitCode({});\n}});",
        export(&field("command"))?,
        export(&field("arguments"))?,
        export(&part("output"))?,
        export(&part("exit"))?,
    ))
}

fn text_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// `PreviewSeamTests::fromPack`.
pub fn from_pack(
    config: &MollyConfig,
    workspace: &str,
    pack: &Pack,
    contract: &Value,
) -> Result<Value, SeamFailure> {
    let adapter = pack.manifest["adapter"].as_str().unwrap_or_default();
    let Some(core) = adapter_core(adapter) else {
        return Err(SeamFailure::new(
            "HANDLER_UNAVAILABLE",
            "No test adapter is registered for this pack.",
            "manifest.json",
        )
        .observed(json!(adapter)));
    };
    let bundled = seam_packs::bundled_path(config);
    let core_schema = json_object(
        &read_file(&bundled, core, "INSTRUCTION_PACK_INVALID")?,
        core,
    )?;
    let required = seam_schema::handle(contract, &core_schema, core)?;
    if !required.is_empty() {
        return Err(SeamFailure::new(
            "CONTRACT_INCOMPLETE",
            "Instruction edits cannot remove the adapter input requirements.",
            core,
        )
        .observed(Value::Object(required)));
    }
    let errors = seam_schema::handle(contract, &pack.schema, "input.schema.json")?;
    if !errors.is_empty() {
        return Err(SeamFailure::new(
            "CONTRACT_INCOMPLETE",
            "Supply the required state and explicit behavior outcomes.",
            "input.schema.json",
        )
        .observed(Value::Object(errors)));
    }
    let canonical_text = canonical(&php_assoc(contract))?;
    let contract: Value = serde_json::from_str(&canonical_text).map_err(|_| {
        SeamFailure::unavailable("validate", "the canonical contract could not be decoded.")
    })?;
    let files = Workspace::open(workspace)?;
    let production = text_list(&contract["production_paths"]);
    let test_path = contract["test_path"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    files.task_paths(&production, &test_path)?;
    files.read(&production)?;
    let target_path = contract["path"].as_str().unwrap_or_default().to_owned();
    let target = files.read(std::slice::from_ref(&target_path))?.remove(0);
    if target.is_none() && contract["target_state"].as_str() != Some("planned") {
        return Err(SeamFailure::new(
            "TARGET_UNRESOLVED",
            "The named target is missing. Declare a planned target or correct its path.",
            &target_path,
        ));
    }
    if !production.contains(&target_path) {
        return Err(SeamFailure::new(
            "INPUT_INVALID",
            "The target must be inside the declared production scope.",
            &target_path,
        ));
    }
    let control = &contract["negative_control"];
    let control_path = control["path"].as_str().unwrap_or_default();
    if !production.iter().any(|path| path == control_path) || control["find"] == control["replace"]
    {
        return Err(SeamFailure::new(
            "INPUT_INVALID",
            "The negative control must change one approved production file.",
            control_path,
        ));
    }
    let cases: Vec<Value> = contract["cases"].as_array().cloned().unwrap_or_default();
    let ids: Vec<String> = cases
        .iter()
        .map(|case| case["id"].as_str().unwrap_or_default().to_owned())
        .collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    let case_id = control["case_id"].as_str().unwrap_or_default();
    if unique.len() != ids.len() || !ids.iter().any(|id| id == case_id) {
        return Err(SeamFailure::new(
            "CONTRACT_INCOMPLETE",
            "Cases need unique IDs and the control must name one of them.",
            "cases",
        ));
    }
    let template = template(pack)?;
    let render = |baseline: bool| -> Result<String, SeamFailure> {
        let rendered: Result<Vec<String>, SeamFailure> = cases
            .iter()
            .map(|case| render_case(adapter, case, baseline))
            .collect();
        Ok(template.replace("{{cases}}", &rendered?.join("\n\n")))
    };
    let contents = render(false)?;
    let before = files.read(std::slice::from_ref(&test_path))?.remove(0);
    let change = match &before {
        None => "create",
        Some(bytes) if bytes.as_slice() == contents.as_bytes() => "unchanged",
        Some(_) => "conflict",
    };
    let mut ordered = Map::new();
    ordered.insert("schema_version".to_owned(), json!(1));
    ordered.insert("seam_id".to_owned(), pack.manifest["seam_id"].clone());
    ordered.insert("pack_digest".to_owned(), json!(pack.digest));
    ordered.insert("contract".to_owned(), contract.clone());
    ordered.insert(
        "contract_digest".to_owned(),
        json!(sha256_hex(canonical(&contract)?.as_bytes())),
    );
    ordered.insert("path".to_owned(), json!(test_path));
    ordered.insert(
        "before_digest".to_owned(),
        before
            .as_ref()
            .map_or(Value::Null, |bytes| json!(sha256_hex(bytes))),
    );
    ordered.insert("contents".to_owned(), json!(contents));
    ordered.insert("sha256".to_owned(), json!(sha256_hex(contents.as_bytes())));
    ordered.insert("baseline_contents".to_owned(), json!(render(true)?));
    ordered.insert("cases".to_owned(), json!(ids));
    ordered.insert("change".to_owned(), json!(change));
    Ok(Value::Object(ordered))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn var_export_matches_php_layout() {
        let value = json!({"a": [1, 2], "b": true, "c": null, "d": "it's", "e": {}, "7": 1.0, "f": {"g": "x"}});
        let expected = "array (\n  'a' => \n  array (\n    0 => 1,\n    1 => 2,\n  ),\n  'b' => true,\n  'c' => NULL,\n  'd' => 'it\\'s',\n  'e' => \n  array (\n  ),\n  7 => 1.0,\n  'f' => \n  array (\n    'g' => 'x',\n  ),\n)";
        assert_eq!(export(&value).expect("export"), expected);
        assert_eq!(export(&json!([])).expect("export"), "array (\n)");
        assert_eq!(export(&json!("a\\b")).expect("export"), "'a\\\\b'");
    }

    #[test]
    fn templates_allow_only_the_open_tag_whitespace_and_comments() {
        assert!(only_tag_whitespace_and_comments(
            "<?php\n\n// note\n/* a */\n/** b */\n# c\n"
        ));
        assert!(only_tag_whitespace_and_comments("<?php\n"));
        assert!(!only_tag_whitespace_and_comments("\n<?php\n"));
        assert!(!only_tag_whitespace_and_comments("<?php\necho 1;\n"));
        assert!(!only_tag_whitespace_and_comments("<?php\n// done ?>\nhtml"));
        assert!(!only_tag_whitespace_and_comments("<?php\n#[Attr]\n"));
        assert!(!only_tag_whitespace_and_comments("<?phpx\n"));
        assert!(!only_tag_whitespace_and_comments("plain text"));
    }

    #[test]
    fn adapters_render_the_expected_and_baseline_cases() {
        let case = json!({
            "id": "ok", "description": "It works", "method": "GET", "uri": "/ping", "input": {},
            "expected": {"status": 200, "json": {"ok": true}}, "before": {"status": 404},
        });
        let rendered = render_case("http", &case, false).expect("render");
        assert_eq!(
            rendered,
            "it('seam ok: It works', function () {\n    $response = $this->json('GET', '/ping', array (\n));\n    $response->assertStatus(200);\n    $response->assertExactJson(array (\n  'ok' => true,\n));\n});"
        );
        let baseline = render_case("http", &case, true).expect("render");
        assert!(baseline.contains("assertStatus(404);\n});"));
    }
}
