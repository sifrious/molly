//! `molly-core bloom-contract <task> [--workspace <dir>] [--database <sqlite>] --workspace-id <uuid>
//! --branch <branch> --base-sha <sha> [--owner <owner>] [--name <name>] [--acceptance-test-id <uuid>]
//! [--json]`: what `php artisan molly:bloom-contract` prints and writes (MME-9515), from
//! `src/Console/MollyBloomContractCommand.php` and `src/Actions/ExportBloomContract.php`.
//!
//! The task comes from the application's SQLite database when one is found and holds it, and
//! otherwise from the standalone record `molly-core demo` saves under `.molly/tasks`. The
//! contract is written to `<task workspace>/.molly/bloom-contract.json` with the bytes of
//! `TaskContract::toJson()`.

use std::path::Path;

use molly_bloom::acceptance_test::AcceptanceTest;
use molly_bloom::approval_requirements::ApprovalRequirements;
use molly_bloom::execution_target::ExecutionTargetRequest;
use molly_bloom::repository_identity::RepositoryIdentity;
use molly_bloom::task_contract::TaskContract;
use molly_bloom::verifier_policy_map::VerifierPolicyMap;
use molly_phpjson::{Array, Options, Value as Php, key_from_str};
use molly_settings::directory::{dirname, ensure, molly, replace_file};
use molly_settings::{CodedError, SettingsStore, actions};
use serde_json::Value;

use crate::command_options::{Parsed, parse};
use crate::command_output::{encode, notes, report_failure};
use crate::standalone_task::{self, TaskRecord, new_uuid};
use crate::task_journal::redaction::Redaction;
use crate::task_journal::store::Store;
use crate::task_journal::{find_database, workspace_root};

/// `Task::NOT_FOUND`.
const NOT_FOUND: &str = "TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.";

/// `molly-core bloom-contract`. The `Ok` pair is stdout and the exit code.
pub fn run(args: &[&str]) -> Result<(String, u8), String> {
    let parsed = parse(
        args,
        &[
            "workspace",
            "database",
            "workspace-id",
            "branch",
            "base-sha",
            "owner",
            "name",
            "acceptance-test-id",
        ],
        &["json"],
        1,
    )?;
    let json = parsed.flag("json");
    let reference = parsed
        .positional
        .first()
        .cloned()
        .ok_or("bloom-contract needs a saved task name or ID, such as demo-greeting.")?;

    Ok(match export(&parsed, &reference) {
        Ok(contract) if json => (encode(&contract.to_value()), 0),
        Ok(contract) => (text(&contract), 0),
        Err(error) => report_failure(&error.0, None, json),
    })
}

/// The three notes and the pretty document `MollyBloomContractCommand` prints without `--json`,
/// without the final newline `main` adds.
fn text(contract: &TaskContract) -> String {
    let pretty = molly_phpjson::encode(
        &molly_seams::value::to_php(&contract.to_value()),
        Options {
            escape_unicode: true,
            pretty_print: true,
            ..Options::default()
        },
    )
    .unwrap_or_default();
    let notes = notes(&[
        format!("Bloom workspace: {}", contract.bloom_workspace_id),
        format!("Branch: {}", contract.branch),
        format!(
            "Protected test: {}",
            contract.protected_paths.first().map_or("", String::as_str)
        ),
    ]);

    format!("{notes}{pretty}")
}

/// `ExportBloomContract::handle`, then the write.
fn export(parsed: &Parsed, reference: &str) -> Result<TaskContract, CodedError> {
    let current = std::env::current_dir().map_or_else(
        |_| ".".to_owned(),
        |path| path.to_string_lossy().into_owned(),
    );
    let workspace = parsed
        .value("workspace")
        .filter(|path| !path.is_empty())
        .map_or(current, str::to_owned);
    let root = workspace_root(&workspace)?;
    let redaction = Redaction::new();
    let (task, overrides) = find_task(reference, &root, parsed.value("database"), &redaction)?;

    if task.test_digest.as_deref().is_none_or(str::is_empty) {
        return Err(CodedError::new(
            "PROTECTED_TEST_MISSING: Export a Bloom contract only after the required Pest test is approved.",
        ));
    }
    if task.allow_test_edits {
        return Err(CodedError::new(
            "TEST_PROTECTED: Export a Bloom contract only for the default protected-test workflow.",
        ));
    }

    // The arguments of `new TaskContract(...)`, in PHP's order.
    let request =
        String::from_utf8_lossy(&redaction.text(task.prompt.as_bytes(), Some(&task.workspace))?)
            .into_owned();
    let repository = RepositoryIdentity::new(
        "git",
        parsed.value("owner").unwrap_or("local"),
        parsed.value("name").unwrap_or("workspace"),
        Some(&task.workspace),
    )
    .map_err(CodedError)?;
    let test_id = match parsed.value("acceptance-test-id") {
        Some(id) => id.to_owned(),
        None => new_uuid()?,
    };
    let digest = task.test_digest.clone().unwrap_or_default();
    let test = AcceptanceTest::new(&test_id, &task.test_path, &digest).map_err(CodedError)?;
    let attempt_budget = attempt_budget(&overrides)?;

    let contract = TaskContract {
        task_id: task.id.clone(),
        request,
        repository,
        bloom_workspace_id: parsed.value("workspace-id").unwrap_or_default().to_owned(),
        workspace_path: task.workspace.clone(),
        branch: parsed.value("branch").unwrap_or_default().to_owned(),
        base_sha: parsed.value("base-sha").unwrap_or_default().to_owned(),
        allowed_write_paths: task.paths.clone(),
        protected_paths: vec![task.test_path.clone()],
        acceptance_tests: vec![test],
        attempt_budget,
        verifier_policies: VerifierPolicyMap::defaults(),
        execution_target: ExecutionTargetRequest::local(Some(
            "Bloom selected the existing local workspace.",
        )),
        approval: ApprovalRequirements::defaults(),
    }
    .validated()
    .map_err(CodedError)?;
    write(&task.workspace, &contract)?;

    Ok(contract)
}

/// The task with this name or ID and its settings overrides: from the application database when
/// one is found and holds it, else from the standalone records in `root`.
fn find_task(
    reference: &str,
    root: &str,
    database: Option<&str>,
    redaction: &Redaction,
) -> Result<(TaskRecord, Array), CodedError> {
    if let Some(path) = find_database(database, Path::new(root)) {
        let store = Store::open(&path)?;
        if let Some(task) = store.find_task(reference, redaction)? {
            let overrides = store.settings_overrides(&task.id)?;
            let paths = match &task.paths {
                Value::Array(items) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            };
            let record = TaskRecord {
                schema: TaskRecord::SCHEMA.to_owned(),
                id: task.id,
                nickname: task.nickname,
                prompt: task.prompt,
                workspace: task.workspace,
                paths,
                test_path: task.test_path,
                test_digest: task.test_digest,
                allow_test_edits: task.allow_test_edits,
            };

            return Ok((record, overrides));
        }
    }

    standalone_task::find(root, reference)?
        .map(|record| (record, Array::new()))
        .ok_or_else(|| CodedError::new(NOT_FOUND))
}

/// `(int) ResolveEffectiveRunConfig::handle($task->settingsOverrides())->maxAttempts`. The
/// application layer is `config('molly.max_attempts')`, which `config/molly.php` leaves null,
/// so the task's overrides, then the settings file, then the default of 3 decide.
fn attempt_budget(overrides: &Array) -> Result<i64, CodedError> {
    let machine = SettingsStore::new().read()?;
    let effective = actions::layer(&machine, &Array::new(), overrides, &Array::new());
    let value = match effective.get(&key_from_str("loop")) {
        Some(Php::Array(limits)) => limits.get(&key_from_str("max_iterations")).cloned(),
        _ => None,
    };

    Ok(php_int(value.as_ref().unwrap_or(&Php::Null)))
}

/// PHP's `(int)` cast. A string gives its leading number, as `(int) "4 tries"` gives 4.
fn php_int(value: &Php) -> i64 {
    match value {
        Php::Null => 0,
        Php::Bool(flag) => i64::from(*flag),
        Php::Int(number) => *number,
        Php::Float(number) if number.is_finite() => *number as i64,
        Php::Float(_) => 0,
        Php::Array(array) => i64::from(!array.is_empty()),
        Php::Str(text) => {
            let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\u{0B}', '\u{0C}']);
            let sign = usize::from(text.starts_with(['+', '-']));
            let digits = text
                .get(sign..)
                .unwrap_or_default()
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
            let whole = text.get(..sign + digits).unwrap_or_default();
            let rest = text.get(sign + digits..).unwrap_or_default();
            let fraction_or_exponent = rest.starts_with(['.', 'e', 'E']);
            match whole.parse::<i64>() {
                Ok(number) if !fraction_or_exponent => number,
                _ => php_float_prefix(text).map_or(0, |number| number as i64),
            }
        }
    }
}

/// The longest prefix of `text` that reads as a float, such as `1.5` of `1.5x` or `2e1` of `2e1y`.
fn php_float_prefix(text: &str) -> Option<f64> {
    (1..=text.len())
        .rev()
        .filter_map(|end| text.get(..end))
        .find_map(|prefix| {
            prefix
                .parse::<f64>()
                .ok()
                .filter(|number| number.is_finite())
        })
}

/// `ExportBloomContract::write`: `.molly` private, the contract readable by the owner only.
fn write(workspace: &str, contract: &TaskContract) -> Result<(), CodedError> {
    let root = workspace_root(workspace)?;
    let path = molly(&root, "bloom-contract.json")?;
    ensure(&dirname(&path), 0o700)?;
    replace_file(
        &path,
        contract.to_json().as_bytes(),
        "CONTRACT_UNWRITABLE",
        0o600,
        None,
    )
    .map_err(|_| {
        CodedError::new("CONTRACT_UNWRITABLE: Molly could not write the Bloom task contract.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_int_casts_like_php() {
        let cases = [
            (Php::Null, 0),
            (Php::Bool(true), 1),
            (Php::Int(4), 4),
            (Php::Float(3.9), 3),
            (Php::Float(f64::INFINITY), 0),
            (Php::Str("5".to_owned()), 5),
            (Php::Str(" 7 tries".to_owned()), 7),
            (Php::Str("1e1".to_owned()), 10),
            (Php::Str("2.9".to_owned()), 2),
            (Php::Str("abc".to_owned()), 0),
            (Php::Str("-3".to_owned()), -3),
            (Php::Array(Array::new()), 0),
        ];
        for (value, want) in cases {
            assert_eq!(php_int(&value), want, "{value:?}");
        }
    }

    /// The pretty document matches `json_encode(..., JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)`
    /// for the export case PHP answered in the molly-bloom fixture.
    #[test]
    fn the_pretty_document_is_the_one_php_prints() {
        let cases = include_str!("../../molly-bloom/tests/fixtures/task_contract_cases.jsonl");
        let mut checked = 0;
        for line in cases.lines() {
            let case: Value = serde_json::from_str(line).expect("a case");
            let (Some(json), Some(pretty)) = (
                case["answer"]["json"].as_str(),
                case["answer"]["pretty"].as_str(),
            ) else {
                continue;
            };
            let contract = TaskContract::from_json(json).expect("PHP's contract reads back");
            let shown = text(&contract);
            let (_, document) = shown.split_once("\n\n{").expect("notes, then the document");
            let lowered = pretty
                .replace(
                    "AAAAAAAA-1111-4111-8111-00000000000A",
                    "aaaaaaaa-1111-4111-8111-00000000000a",
                )
                .replace(
                    "CCCCCCCC-3333-4333-8333-00000000000C",
                    "cccccccc-3333-4333-8333-00000000000c",
                );
            assert_eq!(format!("{{{document}"), lowered);
            checked += 1;
        }
        assert!(checked >= 3, "{checked}");
    }
}
