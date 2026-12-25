//! The RED baseline classifier: `src/Actions/RecordRedBaseline.php` `classify`.
//!
//! A locked test is run once before any implementation. Only a failure for missing behavior is
//! a usable RED baseline; a test that already passes, or one that cannot run, is not. The input
//! is the Pest verification document in the shape `src/Actions/VerifyChanges.php` returns, and
//! the output is the same document the PHP writes, byte for byte through [`crate::php_json`]
//! (`resources/parity/gate`). The workspace facts the classifier asks for (whether the test
//! migrates the database, which Composer packages are installed) come through [`Probe`], so the
//! classifier itself reads nothing.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};

use regex::bytes::Regex;
use serde_json::{Map, Value, json};

use crate::php_lexer::names_database_trait;

/// `missing_behavior`: the one classification that lets an implementation start.
pub const MISSING_BEHAVIOR: &str = "missing_behavior";
/// The test passed before any implementation existed, so it proves nothing.
pub const ALREADY_PASSING: &str = "already_passing";
/// The test could not run, or Pest did not finish a usable run.
pub const BOOTSTRAP_ERROR: &str = "bootstrap_error";

/// Causes a rewrite of the test file can fix: a plain explanation, then guidance for the model.
const TEST_CAUSES: &[(&str, &str, &str)] = &[
    (
        "database_not_migrated",
        "The tests query the database, but neither the test file nor tests/Pest.php applies RefreshDatabase, so the tables were never created.",
        "Tests query the database but the file does not use RefreshDatabase and tests/Pest.php does not apply it. Add `use Illuminate\\Foundation\\Testing\\RefreshDatabase;` and `uses(RefreshDatabase::class);` to the test file.",
    ),
    (
        "test_case_not_bound",
        "The tests call Laravel test helpers such as get(), post(), or actingAs(), but the file is not bound to Tests\\TestCase and tests/Pest.php does not extend it.",
        "tests/Pest.php does not apply `pest()->extend(Tests\\TestCase::class)` to this file, so Laravel test helpers such as get() are undefined. tests/Pest.php is read-only for you. Add `uses(Tests\\TestCase::class);` to the test file, combined with any trait it needs, for example `uses(Tests\\TestCase::class, RefreshDatabase::class);`.",
    ),
    (
        "test_support_missing",
        "The tests use a test helper class or function that is not loaded.",
        "A test support class or function is not loaded. Import it with a `use` statement at the top of the test file, or stop depending on it. Do not reference test helpers that do not exist in the workspace.",
    ),
    (
        "test_helper_not_imported",
        "The tests call Pest plugin helpers that the test file does not import.",
        "Import each Pest plugin helper the file calls, for example `use function Pest\\Laravel\\{get, post};`, or call the Laravel helpers on the test case, such as `$this->get('/')`.",
    ),
    (
        "test_plugin_missing",
        "The tests call helpers from a Pest plugin that is not installed in the workspace.",
        "The Pest plugin that defines these helpers is not installed. Call the Laravel helpers on the test case, such as `$this->get('/')` and `$this->actingAs($user)`, and test Livewire components with `Livewire::test()`.",
    ),
    (
        "test_class_not_imported",
        "The tests use a Laravel testing class that the test file does not import.",
        "Import each Laravel testing class the file uses with a `use` statement at the top of the file.",
    ),
    (
        "parse_error",
        "The test file has a PHP syntax or fatal error.",
        "The test file does not parse. Return one complete PHP file that starts with <?php and has balanced brackets, parentheses, and quotes.",
    ),
    (
        "no_tests",
        "Pest found no tests in the test file.",
        "Pest found no tests in the file. Declare each case with it() or test() at the top level of the file.",
    ),
    (
        "no_assertions",
        "The tests ran without making an assertion.",
        "The tests made no assertions. Each test must assert the expected behavior with expect() or a response assertion.",
    ),
    (
        "tests_skipped",
        "Pest skipped the tests or marked them incomplete.",
        "Pest skipped the tests or marked them incomplete. Remove skip(), todo(), and markTestIncomplete() calls.",
    ),
];

/// Pest plugin namespaces, their Composer package and the functions they declare.
const PLUGIN_HELPERS: &[(&str, &str, &[&str])] = &[
    (
        "Pest\\Laravel",
        "pestphp/pest-plugin-laravel",
        &[
            "actingAs",
            "artisan",
            "assertAuthenticated",
            "assertAuthenticatedAs",
            "assertCredentials",
            "assertDatabaseCount",
            "assertDatabaseEmpty",
            "assertDatabaseHas",
            "assertDatabaseMissing",
            "assertGuest",
            "assertInvalidCredentials",
            "assertModelExists",
            "assertModelMissing",
            "assertNotSoftDeleted",
            "assertSoftDeleted",
            "be",
            "call",
            "castAsJson",
            "delete",
            "deleteJson",
            "disableCookieEncryption",
            "expectsDatabaseQueryCount",
            "flushHeaders",
            "flushSession",
            "followingRedirects",
            "forgetMock",
            "freezeSecond",
            "freezeTime",
            "from",
            "get",
            "getJson",
            "handleExceptions",
            "handleValidationExceptions",
            "head",
            "instance",
            "json",
            "mock",
            "options",
            "optionsJson",
            "partialMock",
            "patch",
            "patchJson",
            "post",
            "postJson",
            "put",
            "putJson",
            "seed",
            "spy",
            "startSession",
            "swap",
            "travel",
            "travelBack",
            "travelTo",
            "withBasicAuth",
            "withCookie",
            "withCookies",
            "withCredentials",
            "withDefer",
            "withExceptionHandling",
            "withHeader",
            "withHeaders",
            "withMiddleware",
            "withMix",
            "withServerVariables",
            "withSession",
            "withToken",
            "withUnencryptedCookie",
            "withUnencryptedCookies",
            "withVite",
            "withoutDefer",
            "withoutExceptionHandling",
            "withoutMiddleware",
            "withoutMix",
            "withoutMockingConsoleOutput",
            "withoutToken",
            "withoutVite",
        ],
    ),
    (
        "Pest\\Livewire",
        "pestphp/pest-plugin-livewire",
        &["livewire"],
    ),
];

/// Laravel testing classes a test names without a namespace, with the class to import.
const TESTING_CLASSES: &[(&str, &str)] = &[
    (
        "DatabaseMigrations",
        "Illuminate\\Foundation\\Testing\\DatabaseMigrations",
    ),
    (
        "DatabaseTransactions",
        "Illuminate\\Foundation\\Testing\\DatabaseTransactions",
    ),
    (
        "DatabaseTruncation",
        "Illuminate\\Foundation\\Testing\\DatabaseTruncation",
    ),
    (
        "LazilyRefreshDatabase",
        "Illuminate\\Foundation\\Testing\\LazilyRefreshDatabase",
    ),
    ("Livewire", "Livewire\\Livewire"),
    (
        "RefreshDatabase",
        "Illuminate\\Foundation\\Testing\\RefreshDatabase",
    ),
    ("TestCase", "Tests\\TestCase"),
    ("WithFaker", "Illuminate\\Foundation\\Testing\\WithFaker"),
    (
        "WithoutMiddleware",
        "Illuminate\\Foundation\\Testing\\WithoutMiddleware",
    ),
];

/// The workspace facts the classifier needs. Both are asked lazily and at most once.
pub trait Probe {
    /// Whether the test file or `tests/Pest.php` applies a trait that migrates the database.
    fn migrated(&self) -> bool;
    /// Whether the workspace has the Composer package installed.
    fn installed(&self, package: &str) -> bool;
}

/// [`Probe`] over a workspace directory, as `appliesDatabaseTrait` and `installedPackages`.
pub struct WorkspaceProbe {
    root: PathBuf,
    test_path: String,
    migrated: OnceCell<bool>,
    packages: OnceCell<Vec<String>>,
}

impl WorkspaceProbe {
    pub fn new(root: &Path, test_path: &str) -> Self {
        Self {
            root: root.to_path_buf(),
            test_path: test_path.to_owned(),
            migrated: OnceCell::new(),
            packages: OnceCell::new(),
        }
    }

    /// `Workspace::readProtectedTest`: a PHP file under `tests/`, at most 64 KiB, reached
    /// without a symbolic link. Anything else is skipped, as the PHP skips on its exception.
    fn read_test(&self, path: &str) -> Option<Vec<u8>> {
        if !path.starts_with("tests/") || !path.ends_with(".php") {
            return None;
        }
        let pattern = Regex::new(r"\A(?:app|routes|resources|tests)/[A-Za-z0-9_./-]+\z")
            .expect("the path pattern compiles");
        if !pattern.is_match(path.as_bytes()) {
            return None;
        }
        let mut absolute = self.root.clone();
        for segment in path.split('/') {
            if segment.is_empty() || segment.starts_with('.') {
                return None;
            }
            absolute.push(segment);
            if std::fs::symlink_metadata(&absolute)
                .map(|meta| meta.file_type().is_symlink())
                .unwrap_or(false)
            {
                return None;
            }
        }
        match std::fs::metadata(&absolute) {
            Ok(meta) if meta.is_file() && meta.len() > 65536 => None,
            Ok(meta) if meta.is_file() => std::fs::read(&absolute).ok(),
            Ok(_) => None,
            // A missing file reads as null, which tokenizes to nothing.
            Err(_) => Some(Vec::new()),
        }
    }

    fn packages(&self) -> &Vec<String> {
        self.packages.get_or_init(|| {
            let mut packages = composer_lock_packages(&self.root);
            for (_, package, _) in PLUGIN_HELPERS {
                if self.root.join("vendor").join(package).is_dir() {
                    packages.push((*package).to_owned());
                }
            }
            packages
        })
    }
}

impl Probe for WorkspaceProbe {
    fn migrated(&self) -> bool {
        *self.migrated.get_or_init(|| {
            let mut paths = vec![self.test_path.clone()];
            if self.test_path != "tests/Pest.php" {
                paths.push("tests/Pest.php".to_owned());
            }
            paths.iter().any(|path| {
                self.read_test(path)
                    .is_some_and(|contents| names_database_trait(&contents))
            })
        })
    }

    fn installed(&self, package: &str) -> bool {
        self.packages().iter().any(|name| name == package)
    }
}

/// `ComposerLock::read` packages: every name with a non-empty version, or none on any error.
fn composer_lock_packages(root: &Path) -> Vec<String> {
    let Ok(bytes) = std::fs::read(root.join("composer.lock")) else {
        return Vec::new();
    };
    let Ok(lock) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for bucket in ["packages", "packages-dev"] {
        let Some(list) = lock.get(bucket).and_then(Value::as_array) else {
            continue;
        };
        for package in list {
            let name = package.get("name").and_then(Value::as_str).unwrap_or("");
            let version = package.get("version").and_then(Value::as_str).unwrap_or("");
            if !name.is_empty() && !version.is_empty() {
                names.push(name.to_owned());
            }
        }
    }
    names
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a classifier pattern compiles")
}

/// PHP's `(string)` of an array value: strings as they are, numbers printed, anything else empty.
fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(true)) => "1".to_owned(),
        _ => String::new(),
    }
}

/// An ordered `cause => tests` map, as the PHP array keeps insertion order.
type Causes = Vec<(String, Vec<String>)>;

fn add_cause(causes: &mut Causes, cause: &str, test: Option<String>) {
    match causes.iter_mut().find(|(name, _)| name == cause) {
        Some((_, tests)) => tests.extend(test),
        None => causes.push((cause.to_owned(), test.into_iter().collect())),
    }
}

/// Classify a Pest run of the required test. See the module header.
pub fn classify(verification: &Value, probe: &dyn Probe) -> Value {
    let reason = verification
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if verification.get("status").and_then(Value::as_str) == Some("passed") {
        return result(
            ALREADY_PASSING,
            "The locked test passed before implementation.",
            &[],
            None,
            &[],
        );
    }
    let output = text(verification.get("output"));
    let fatal = regex(r"(?im-u)PHP (Parse|Fatal) error|^\s*(ParseError|CompileError)\s*$")
        .is_match(output.as_bytes());
    if reason.as_deref() != Some("tests_failed") {
        let cause = if fatal {
            Some("parse_error")
        } else {
            match reason.as_deref() {
                Some("no_tests") => Some("no_tests"),
                Some("no_assertions") => Some("no_assertions"),
                Some("tests_skipped_or_incomplete") => Some("tests_skipped"),
                _ => None,
            }
        };
        let reason = reason.unwrap_or_else(|| "unknown".to_owned());
        let causes: Causes = cause
            .map(|cause| vec![(cause.to_owned(), Vec::new())])
            .unwrap_or_default();
        let environment = cause.is_none().then_some(reason.as_str());
        return result(BOOTSTRAP_ERROR, &reason, &causes, environment, &[]);
    }
    if verification.get("identified_required_test") != Some(&Value::Bool(true)) {
        return result(
            BOOTSTRAP_ERROR,
            "required_test_not_identified",
            &[("no_tests".to_owned(), Vec::new())],
            None,
            &[],
        );
    }
    if fatal {
        return result(
            BOOTSTRAP_ERROR,
            "php_fatal_error",
            &[("parse_error".to_owned(), Vec::new())],
            None,
            &[],
        );
    }

    let mut causes: Causes = Vec::new();
    let mut missing: Causes = Vec::new();
    let mut tests: Vec<(String, &'static str, Option<String>)> = Vec::new();
    let failing = verification
        .get("failing_tests")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for test in &failing {
        if !test.is_object() {
            continue;
        }
        let (cause, symbol) = bootstrap_cause(test, probe);
        let name = text(test.get("name"));
        tests.push((
            name.clone(),
            if cause.is_none() {
                MISSING_BEHAVIOR
            } else {
                BOOTSTRAP_ERROR
            },
            cause.clone(),
        ));
        if let Some(cause) = &cause {
            add_cause(&mut causes, cause, Some(name));
            if let Some(symbol) = symbol {
                match missing.iter_mut().find(|(name, _)| name == cause) {
                    Some((_, symbols)) => {
                        if !symbols.contains(&symbol) {
                            symbols.push(symbol);
                        }
                    }
                    None => missing.push((cause.clone(), vec![symbol])),
                }
            }
        }
    }
    let skipped = match verification.get("skipped") {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0) as i64,
        Some(Value::String(text)) => text.trim().parse::<i64>().unwrap_or(0),
        Some(Value::Bool(true)) => 1,
        _ => 0,
    };
    if skipped > 0 {
        match causes.iter_mut().find(|(name, _)| name == "tests_skipped") {
            Some((_, tests)) => tests.clear(),
            None => causes.push(("tests_skipped".to_owned(), Vec::new())),
        }
    }
    let classified = unique_tests(tests);
    let mut document = if causes.is_empty() {
        result(MISSING_BEHAVIOR, "tests_failed", &[], None, &[])
    } else {
        let first = causes[0].0.clone();
        result(BOOTSTRAP_ERROR, &first, &causes, None, &missing)
    };
    document["classified_tests"] = Value::Array(classified);
    document
}

/// `array_slice(array_values(array_unique($tests, SORT_REGULAR)), 0, 50)`.
fn unique_tests(tests: Vec<(String, &'static str, Option<String>)>) -> Vec<Value> {
    let mut kept: Vec<(String, &'static str, Option<String>)> = Vec::new();
    for test in tests {
        let duplicate = kept.iter().any(|other| {
            other.1 == test.1 && other.2 == test.2 && loosely_equal(&other.0, &test.0)
        });
        if !duplicate {
            kept.push(test);
        }
    }
    kept.into_iter()
        .take(50)
        .map(|(name, classification, cause)| {
            json!({"name": name, "classification": classification, "cause": cause})
        })
        .collect()
}

/// PHP 8 `==` between two strings: equal text, or two numeric strings with the same value.
fn loosely_equal(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    match (numeric(left), numeric(right)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// A PHP numeric string: optional surrounding whitespace around a decimal or float literal.
fn numeric(text: &str) -> Option<f64> {
    let trimmed = text.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let pattern = regex(r"\A[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?\z");
    if !pattern.is_match(trimmed.as_bytes()) {
        return None;
    }
    trimmed.parse::<f64>().ok()
}

fn test_cause(cause: &str) -> (&'static str, &'static str) {
    TEST_CAUSES
        .iter()
        .find(|(name, _, _)| *name == cause)
        .map(|(_, explanation, guidance)| (*explanation, *guidance))
        .expect("every cause the classifier names has an explanation")
}

/// `RecordRedBaseline::result`.
fn result(
    classification: &str,
    reason: &str,
    causes: &[(String, Vec<String>)],
    environment: Option<&str>,
    missing: &[(String, Vec<String>)],
) -> Value {
    let mut listed = Vec::new();
    for (cause, tests) in causes {
        let (explanation, guidance) = match missing.iter().find(|(name, _)| name == cause) {
            Some((_, symbols)) => helper_cause(cause, symbols),
            None => {
                let (explanation, guidance) = test_cause(cause);
                (explanation.to_owned(), guidance.to_owned())
            }
        };
        let mut unique: Vec<String> = Vec::new();
        for test in tests {
            if !unique.contains(test) {
                unique.push(test.clone());
            }
        }
        unique.truncate(20);
        listed.push(json!({
            "cause": cause,
            "explanation": explanation,
            "guidance": guidance,
            "tests": unique,
        }));
    }
    if let Some(environment) = environment {
        listed.push(json!({
            "cause": "pest_run_failed",
            "explanation": format!("Pest did not finish a usable run of the test ({environment})."),
            "guidance": Value::Null,
            "tests": [],
        }));
    }
    let mut document = Map::new();
    document.insert("classification".into(), json!(classification));
    document.insert("reason".into(), json!(reason));
    document.insert(
        "test_broken".into(),
        json!(environment.is_none() && !causes.is_empty()),
    );
    document.insert("causes".into(), Value::Array(listed));
    document.insert("classified_tests".into(), json!([]));
    Value::Object(document)
}

/// `RecordRedBaseline::bootstrapCause`: why one failing test cannot run, or `None` when it
/// failed for missing behavior, with the helper function or class the test could not find.
fn bootstrap_cause(test: &Value, probe: &dyn Probe) -> (Option<String>, Option<String>) {
    if test.get("kind").and_then(Value::as_str) != Some("error") {
        return (None, None);
    }
    let type_name = text(test.get("type"));
    let type_name = type_name.trim_start_matches('\\');
    let message = text(test.get("message"));
    let bytes = message.as_bytes();

    let call =
        regex(r"(?-u)Call to undefined function \\?(?:(Pest\\(?:Laravel|Livewire))\\)?(\w+)\(\)");
    if let Some(found) = call.captures(bytes) {
        let namespace = found
            .get(1)
            .map(|m| String::from_utf8_lossy(m.as_bytes()).into_owned())
            .unwrap_or_default();
        let function = String::from_utf8_lossy(&found[2]).into_owned();
        for (plugin, package, functions) in PLUGIN_HELPERS {
            if (namespace.is_empty() || namespace == *plugin)
                && functions.contains(&function.as_str())
            {
                let symbol = format!("{plugin}\\{function}");
                let cause = if namespace.is_empty() && probe.installed(package) {
                    "test_helper_not_imported"
                } else {
                    "test_plugin_missing"
                };
                return (Some(cause.to_owned()), Some(symbol));
            }
        }
    }
    let names: Vec<&str> = TESTING_CLASSES.iter().map(|(name, _)| *name).collect();
    let class = regex(&format!(
        r#"(?-u)(?:Class|Interface|Trait) "({})" not found"#,
        names.join("|")
    ));
    if let Some(found) = class.captures(bytes) {
        let short = String::from_utf8_lossy(&found[1]).into_owned();
        let full = TESTING_CLASSES
            .iter()
            .find(|(name, _)| *name == short)
            .map(|(_, full)| (*full).to_owned());
        return (Some("test_class_not_imported".to_owned()), full);
    }

    let cause = if matches!(type_name, "ParseError" | "CompileError")
        || regex(r"(?i-u)syntax error|Cannot redeclare").is_match(bytes)
    {
        Some("parse_error")
    } else if regex(
        r"(?i-u)Call to undefined function (it|test|expect|describe|beforeEach|uses|pest)\(",
    )
    .is_match(bytes)
        || regex(
            r#"(?-u)(Class|Interface|Trait) "\\?(Tests|PHPUnit|Pest|Illuminate\\Foundation\\Testing|Illuminate\\Testing)\\[^"]*" not found"#,
        )
        .is_match(bytes)
    {
        Some("test_support_missing")
    } else if message.contains("A facade root has not been set")
        || message.contains("Did you forget to use the [pest()->extend()] function")
        || regex(r"(?-u)Call to undefined method PHPUnit\\Framework\\TestCase::\w+\(\)")
            .is_match(bytes)
    {
        Some("test_case_not_bound")
    } else if regex(
        r#"(?i-u)no such table|Base table or view not found|relation "[^"]+" does not exist|Undefined table"#,
    )
    .is_match(bytes)
        && !probe.migrated()
    {
        Some("database_not_migrated")
    } else {
        None
    };
    (cause.map(str::to_owned), None)
}

fn short_name(symbol: &str) -> &str {
    symbol.rsplit_once('\\').map_or(symbol, |(_, name)| name)
}

fn namespace_of(symbol: &str) -> &str {
    symbol
        .rsplit_once('\\')
        .map_or("", |(namespace, _)| namespace)
}

/// PHP's list in prose: `a and b`, or `a, b, and c`.
fn listed(items: &[String]) -> String {
    if items.len() < 3 {
        return items.join(" and ");
    }
    let (last, rest) = items.split_last().expect("three or more items");
    format!("{}, and {}", rest.join(", "), last)
}

fn ucfirst(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
        }
        _ => text.to_owned(),
    }
}

/// `RecordRedBaseline::helperCause`: the explanation and guidance naming each missing helper.
fn helper_cause(cause: &str, symbols: &[String]) -> (String, String) {
    let mut symbols = symbols.to_vec();
    symbols.sort();
    symbols.truncate(12);
    let one = symbols.len() == 1;
    let mut by_namespace: Vec<(String, Vec<String>)> = Vec::new();
    for symbol in &symbols {
        let namespace = namespace_of(symbol).to_owned();
        let name = short_name(symbol).to_owned();
        match by_namespace.iter_mut().find(|(key, _)| *key == namespace) {
            Some((_, names)) => names.push(name),
            None => by_namespace.push((namespace, vec![name])),
        }
    }
    let calls = listed(
        &symbols
            .iter()
            .map(|symbol| format!("{}()", short_name(symbol)))
            .collect::<Vec<_>>(),
    );

    if cause == "test_class_not_imported" {
        let names = listed(
            &symbols
                .iter()
                .map(|symbol| short_name(symbol).to_owned())
                .collect::<Vec<_>>(),
        );
        let imports = symbols
            .iter()
            .map(|symbol| format!("`use {symbol};`"))
            .collect::<Vec<_>>()
            .join(" ");
        return (
            format!(
                "The tests use {names} without importing {}.",
                if one { "it" } else { "them" }
            ),
            format!(
                "The test file names {names} without a `use` statement, so PHP looks for a class with no namespace. Add {imports} at the top of the file."
            ),
        );
    }
    if cause == "test_helper_not_imported" {
        let imports: Vec<String> = by_namespace
            .iter()
            .map(|(namespace, functions)| {
                let list = if functions.len() == 1 {
                    functions[0].clone()
                } else {
                    format!("{{{}}}", functions.join(", "))
                };
                format!("`use function {namespace}\\{list};`")
            })
            .collect();
        let laravel = by_namespace
            .iter()
            .find(|(namespace, _)| namespace == "Pest\\Laravel")
            .map(|(_, functions)| {
                format!(
                    " You can call the Pest\\Laravel helpers on the test case instead, such as `$this->{}(...)`.",
                    functions[0]
                )
            })
            .unwrap_or_default();
        return (
            format!(
                "The tests call {calls}, {} that the test file does not import.",
                if one {
                    "a Pest plugin helper"
                } else {
                    "Pest plugin helpers"
                }
            ),
            format!(
                "The test file calls {calls} without importing {}, so PHP reports \"Call to undefined function\". Add {} after the other `use` statements at the top of the file.{laravel} Do not declare these functions in the test file.",
                if one { "it" } else { "them" },
                imports.join(" and ")
            ),
        );
    }
    let mut packages = Vec::new();
    let mut replacements = Vec::new();
    for (namespace, functions) in &by_namespace {
        let package = PLUGIN_HELPERS
            .iter()
            .find(|(plugin, _, _)| plugin == namespace)
            .map(|(_, package, _)| *package)
            .unwrap_or("");
        packages.push(package.to_owned());
        replacements.push(if namespace == "Pest\\Livewire" {
            "test Livewire components with `Livewire::test(Component::class)` and `use Livewire\\Livewire;`".to_owned()
        } else {
            format!(
                "call the Laravel helpers on the test case, such as `$this->{}(...)`",
                functions[0]
            )
        });
    }
    let missing_packages = format!(
        "{}{} not installed in the workspace",
        packages.join(" and "),
        if packages.len() == 1 { " is" } else { " are" }
    );
    (
        format!("The tests call {calls}, but {missing_packages}."),
        format!(
            "{}, so {calls}{} not exist, even with `use function`. Do not import {}. Instead, {}.",
            ucfirst(&missing_packages),
            if one { " does" } else { " do" },
            if one { "it" } else { "them" },
            replacements.join(", and ")
        ),
    )
}
