//! `TaskContract` against PHP. `fixtures/task_contract_cases.jsonl` holds one request per line
//! and the answer `tests/support/contract_oracle.php` gave for it: the `toJson()` bytes, or the
//! exception message. The offline tests compare the port with those answers. When `php` is on
//! PATH, `the_fixture_answers_are_what_php_answers_now` asks PHP again, so the fixture cannot
//! drift from `src/Contracts`. To regenerate an answer, pipe its request line to
//! `php crates/molly-bloom/tests/support/contract_oracle.php .` from the repository root.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use molly_bloom::acceptance_test::AcceptanceTest;
use molly_bloom::approval_requirements::ApprovalRequirements;
use molly_bloom::execution_target::{ExecutionTargetKind, ExecutionTargetRequest};
use molly_bloom::json_lists::is_list;
use molly_bloom::repository_identity::RepositoryIdentity;
use molly_bloom::task_contract::TaskContract;
use molly_bloom::verifier_policy_map::VerifierPolicyMap;
use serde_json::{Value, json};

const CASES: &str = include_str!("fixtures/task_contract_cases.jsonl");

fn cases() -> Vec<(Value, Value)> {
    CASES
        .lines()
        .map(|line| {
            let case: Value = serde_json::from_str(line).expect("a case line");
            (case["request"].clone(), case["answer"].clone())
        })
        .collect()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// `ExportBloomContract::handle` from `new TaskContract(` on, with PHP's argument order: the
/// repository, then the acceptance test, then the constructor's checks.
fn export(input: &Value) -> Result<TaskContract, String> {
    let workspace = text(input, "workspace");
    let repository = RepositoryIdentity::new(
        "git",
        text(input, "owner"),
        text(input, "name"),
        Some(workspace),
    )?;
    let test_path = text(input, "test_path");
    let test = AcceptanceTest::new(
        text(input, "acceptance_test_id"),
        test_path,
        text(input, "test_digest"),
    )?;
    let paths = input["paths"]
        .as_array()
        .map(|paths| {
            paths
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    TaskContract {
        task_id: text(input, "task_id").to_owned(),
        request: text(input, "request").to_owned(),
        repository,
        bloom_workspace_id: text(input, "bloom_workspace_id").to_owned(),
        workspace_path: workspace.to_owned(),
        branch: text(input, "branch").to_owned(),
        base_sha: text(input, "base_sha").to_owned(),
        allowed_write_paths: paths,
        protected_paths: vec![test_path.to_owned()],
        acceptance_tests: vec![test],
        attempt_budget: input["attempt_budget"].as_i64().unwrap_or_default(),
        verifier_policies: VerifierPolicyMap::defaults(),
        execution_target: ExecutionTargetRequest::local(Some(
            "Bloom selected the existing local workspace.",
        )),
        approval: ApprovalRequirements::defaults(),
    }
    .validated()
}

/// The port's answer to one request, in the oracle's shape without `pretty`.
fn answer(request: &Value) -> Value {
    let contract = match request.get("from_json") {
        Some(text) => TaskContract::from_json(text.as_str().unwrap_or_default()),
        None => export(&request["export"]),
    };

    match contract {
        Ok(contract) => json!({"json": contract.to_json()}),
        Err(error) => json!({"error": error}),
    }
}

fn without_pretty(answer: &Value) -> Value {
    let mut answer = answer.clone();
    if let Some(map) = answer.as_object_mut() {
        map.remove("pretty");
    }
    answer
}

#[test]
fn from_json_and_to_json_match_php_byte_for_byte() {
    let mut checked = 0;
    for (request, want) in cases()
        .iter()
        .filter(|(request, _)| request.get("from_json").is_some())
    {
        assert_eq!(answer(request), *want, "{request}");
        checked += 1;
    }
    assert!(checked > 100, "only {checked} from_json cases");
}

#[test]
fn the_contract_export_builds_matches_php_byte_for_byte() {
    let mut checked = 0;
    for (request, want) in cases()
        .iter()
        .filter(|(request, _)| request.get("export").is_some())
    {
        assert_eq!(answer(request), without_pretty(want), "{request}");
        checked += 1;
    }
    assert!(checked > 10, "only {checked} export cases");
}

#[test]
fn the_fixture_covers_every_constructor_rule() {
    let errors: Vec<String> = cases()
        .iter()
        .filter_map(|(_, answer)| answer["error"].as_str().map(str::to_owned))
        .collect();
    for rule in [
        "task_id must be a UUID.",
        "bloom_workspace_id must be a UUID.",
        "request must be 1 to 8192 bytes.",
        "workspace_path and branch are required.",
        "base_sha must be a 40-character Git SHA.",
        "attempt_budget must be between 1 and 10.",
        "allowed_write_paths must contain 1 to 8 paths.",
        "At least one acceptance test is required.",
        "allowed_write_paths cannot contain duplicates.",
        "protected_paths cannot contain duplicates.",
        "allowed_write_paths must be a relative path.",
        "Each acceptance test path must also be protected.",
        "An acceptance test cannot also be writable.",
        "Allowed write paths and protected paths cannot overlap.",
        "acceptance_tests.path must be a PHP file under tests/.",
        "acceptance_tests.digest must be a SHA-256 hex digest.",
        "acceptance_tests.id must be a UUID.",
        "repository.provider must be github or git.",
        "repository.owner and repository.name are required.",
        "verifier_policies must map names to policy objects.",
        "verifier_policies.x needs a known policy and failure_action.",
        "execution_target.kind must be local or orb.",
        "An Orb execution target needs a target_id. Name an Orb, or require a runtime or model.",
        "A local execution target cannot name a remote target_id.",
        "A local execution target cannot require an Orb runtime or model.",
        "execution_target.runtime must be ollama or amp.",
        "execution_target.model cannot be empty.",
    ] {
        let message = format!("CONTRACT_FIELD_INVALID: {rule}");
        assert!(errors.contains(&message), "no case for {message}");
    }
}

/// `fromJson` lowercases the IDs, so a contract built with uppercase IDs reads back lowercased.
#[test]
fn a_valid_contract_reads_back_as_itself() {
    for (request, want) in cases() {
        let Some(json) = want["json"].as_str() else {
            continue;
        };
        let contract = TaskContract::from_json(json).expect("PHP's own output reads back");
        let lowered = json
            .replace(
                "AAAAAAAA-1111-4111-8111-00000000000A",
                "aaaaaaaa-1111-4111-8111-00000000000a",
            )
            .replace(
                "CCCCCCCC-3333-4333-8333-00000000000C",
                "cccccccc-3333-4333-8333-00000000000c",
            );
        assert_eq!(contract.to_json(), lowered, "{request}");
    }
}

#[test]
fn an_empty_policy_map_is_written_as_php_writes_an_empty_array() {
    let case = cases()
        .into_iter()
        .find(|(request, _)| {
            request["from_json"]
                .as_str()
                .is_some_and(|text| text.contains("\"verifier_policies\":{}"))
        })
        .expect("a case with no verifier policies");
    let json = case.1["json"].as_str().expect("PHP accepts it");
    assert!(json.contains("\"verifier_policies\":[]"), "{json}");
}

#[test]
fn the_defaults_are_the_php_defaults() {
    let defaults = VerifierPolicyMap::defaults();
    let names: Vec<&str> = defaults
        .entries()
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "pest",
            "protected_test_integrity",
            "allowed_file_integrity",
            "sandbox_integrity",
            "parallel_join",
            "tarpit",
            "clever",
            "typesafe"
        ]
    );
    let local = ExecutionTargetRequest::local(None);
    assert_eq!(local.kind, ExecutionTargetKind::Local);
    assert_eq!(
        local.to_value(),
        json!({"kind": "local", "target_id": null, "reason": "Local execution is the default."})
    );
    assert_eq!(
        ApprovalRequirements::defaults().to_value(),
        json!({"before_pull_request": true, "before_merge": true, "before_remote_dispatch": true})
    );
}

#[test]
fn is_list_follows_array_is_list() {
    for (text, want) in [
        ("[]", true),
        ("[1]", true),
        ("{}", true),
        ("{\"0\":1,\"1\":2}", true),
        ("{\"1\":1,\"0\":2}", false),
        ("{\"1\":1}", false),
        ("{\"00\":1}", false),
        ("{\"a\":1}", false),
        ("\"s\"", false),
        ("null", false),
    ] {
        let value: Value = serde_json::from_str(text).expect("json");
        assert_eq!(is_list(&value), want, "{text}");
    }
}

/// The repository root, when `php` runs.
fn php_root() -> Option<PathBuf> {
    let ran = Command::new("php").arg("-v").output();
    if !ran.is_ok_and(|output| output.status.success()) {
        eprintln!("SKIPPED the live PHP check: php is not on PATH");
        return None;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");

    Some(root.canonicalize().unwrap_or(root))
}

#[test]
fn the_fixture_answers_are_what_php_answers_now() {
    let Some(root) = php_root() else {
        return;
    };
    let mut php = Command::new("php")
        .arg(root.join("crates/molly-bloom/tests/support/contract_oracle.php"))
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("php starts");
    let requests: String = cases()
        .iter()
        .map(|(request, _)| format!("{request}\n"))
        .collect();
    // Write on another thread: PHP answers while it reads, and both pipes have small buffers.
    let mut stdin = php.stdin.take().expect("stdin");
    let writer = std::thread::spawn(move || stdin.write_all(requests.as_bytes()));
    let output = php.wait_with_output().expect("php finishes");
    writer
        .join()
        .expect("the writer thread")
        .expect("requests written");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let answers: Vec<Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("an answer line"))
        .collect();
    let cases = cases();
    assert_eq!(answers.len(), cases.len());
    for ((request, want), got) in cases.iter().zip(&answers) {
        let got = if request.get("from_json").is_some() {
            without_pretty(got)
        } else {
            got.clone()
        };
        assert_eq!(got, *want, "PHP answers {request} differently now");
        assert_eq!(answer(request), without_pretty(&got), "{request}");
    }
}
