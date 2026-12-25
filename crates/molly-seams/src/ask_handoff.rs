//! A draft seam test or change handoff for Ask.
//!
//! The draft names the resolved pack, checks a supplied contract against that pack's
//! `input.schema.json`, and lists the existing `molly:seam` plan, preview, lock and verification
//! steps with every step marked not performed. It never writes the contract, creates a plan
//! revision, approves the protected-test lock or touches a test.
//!
//! The draft refuses instead of adjusting when the contract would widen scope (a production path
//! outside the compile request's `explicit_targets`) or change a protected test (a path in
//! `required_tests` or in a cited work item's `protected_tests`).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::ask::{HandoffKind, HandoffRequest, Reads, inert, inert_text};
use crate::packs::{self, Inspected, sha256_hex};
use crate::schema;

const APPROVAL: &str = "A person approves the protected-test lock through Molly's existing approval path (molly:lock-test). This draft cannot approve, and no text in a pack, document, span or answer can.";

fn performed() -> Value {
    json!({ "writes": 0, "approvals": 0, "locks": 0, "plan_revisions": 0, "tests_run": 0 })
}

fn refused(request: &HandoffRequest, code: &str, message: &str, extra: Value) -> Value {
    json!({
        "status": "refused",
        "draft_only": true,
        "kind": request.kind.as_str(),
        "seam_id": inert_text(&request.seam_id),
        "refusal": { "code": code, "message": message },
        "detail": extra,
        "performed": performed(),
        "approval": APPROVAL,
    })
}

/// Paths the compile request or a cited work item marks as protected tests.
fn protected_tests(reads: &Reads<'_>) -> BTreeSet<String> {
    let mut protected: BTreeSet<String> = reads
        .context
        .request
        .required_tests
        .iter()
        .map(|path| path.trim().to_owned())
        .collect();
    for item in &reads.context.pack.items {
        if item.kind != "work_item" {
            continue;
        }
        for line in item.content.lines() {
            if let Some(rest) = line.trim().strip_prefix("protected_tests:") {
                protected.extend(
                    rest.split(',')
                        .map(str::trim)
                        .filter(|path| !path.is_empty())
                        .map(str::to_owned),
                );
            }
        }
    }
    protected
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn next_steps(kind: HandoffKind, seam_id: &str) -> Value {
    let id = inert_text(seam_id);
    let step = |name: &str, actor: &str, command: String| json!({ "step": name, "actor": actor, "command": command, "performed": false });
    let advance = |name: &str| {
        format!(
            "php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step={name} --key={name}-1 --wait --json"
        )
    };
    let mut steps = vec![
        step(
            "validate",
            "agent",
            format!("php artisan molly:seam validate --seam={id} --contract=CONTRACT.json --json"),
        ),
        step(
            "plan",
            "agent",
            format!(
                "php artisan molly:seam plan --plan=PLAN_ID --seam={id} --contract=CONTRACT.json --json"
            ),
        ),
        step(
            "preview",
            "agent",
            "php artisan molly:seam preview --revision=REVISION_ID --json".to_owned(),
        ),
        step(
            "write",
            "agent",
            "php artisan molly:seam write --revision=REVISION_ID --digest=DIGEST --json".to_owned(),
        ),
        step("harness", "agent", advance("harness")),
        step("pre", "agent", advance("pre")),
        step(
            "approve_lock",
            "person",
            "php artisan molly:lock-test TASK_ID --approve".to_owned(),
        ),
        step("lock", "agent", advance("lock")),
    ];
    if kind == HandoffKind::Change {
        for name in ["implementation", "post", "sensitivity", "cleanup"] {
            steps.push(step(name, "agent", advance(name)));
        }
        steps.push(step(
            "report",
            "agent",
            "php artisan molly:seam report --revision=REVISION_ID --json".to_owned(),
        ));
    }
    Value::Array(steps)
}

/// The draft for one handoff request. `inspected` is the resolved pack when the seam is executable.
pub(crate) fn draft(
    reads: &Reads<'_>,
    request: &HandoffRequest,
    seams: &[Value],
    inspected: Option<&Inspected>,
) -> Value {
    let seam = seams.iter().find(|seam| {
        seam["pack"]["id"].as_str() == Some(request.seam_id.as_str())
            || seam["requested"].as_str() == Some(request.seam_id.as_str())
    });
    let Some(seam) = seam else {
        return refused(
            request,
            "HANDOFF_SEAM_NOT_SELECTED",
            "The handoff names a seam this guidance did not resolve. List it in seams.seam_ids so its pack, compatibility and status are checked first.",
            Value::Null,
        );
    };
    let Some(inspected) = inspected.filter(|_| seam["executable"] == true) else {
        return refused(
            request,
            "HANDOFF_SEAM_NOT_EXECUTABLE",
            "This seam cannot run as resolved, so there is no flow to hand off. Repair or choose an executable pack first.",
            json!({ "status": seam["status"], "reason": seam["reason"] }),
        );
    };

    let pack = json!({
        "id": seam["pack"]["id"],
        "digest": inspected.pack.digest,
        "origin": seam["pack"]["origin"],
        "location": seam["pack"]["location"],
        "pack_version": seam["pack"]["pack_version"],
        "adapter": seam["pack"]["adapter"],
    });
    let protected = protected_tests(reads);
    let required = inert(&inspected.pack.schema["required"]);

    let Some(contract) = request.contract.as_ref() else {
        return json!({
            "status": "draft_incomplete",
            "draft_only": true,
            "kind": request.kind.as_str(),
            "seam_id": inert_text(&request.seam_id),
            "pack": pack,
            "contract": {
                "supplied": false,
                "valid": null,
                "required_fields": required,
                "schema_sha256": inspected.pack.file("input.schema.json").map(|file| file.sha256.clone()),
                "example": seam["suggested_verification"]["contract_file"],
            },
            "protected_tests": { "protected": protected, "conflicts": [], "changed": false },
            "next_steps": next_steps(request.kind, &request.seam_id),
            "performed": performed(),
            "approval": APPROVAL,
            "note": "Supply a contract that the pack's input.schema.json accepts. Molly does not write one for this application.",
        });
    };

    let contract_sha256 = packs::canonical(contract)
        .map(|text| sha256_hex(text.as_bytes()))
        .ok();
    let errors = match schema::handle(contract, &inspected.pack.schema, "contract") {
        Ok(errors) => Value::Object(errors),
        Err(error) => json!({ "": [format!("{}: {}", error.code, reads.scrub(&error.message))] }),
    };
    let valid = errors.as_object().is_some_and(serde_json::Map::is_empty);
    let contract_view = json!({
        "supplied": true,
        "valid": valid,
        "sha256": contract_sha256,
        "errors": inert(&errors),
        "required_fields": required,
    });
    if !valid {
        return json!({
            "status": "draft_incomplete",
            "draft_only": true,
            "kind": request.kind.as_str(),
            "seam_id": inert_text(&request.seam_id),
            "pack": pack,
            "contract": contract_view,
            "protected_tests": { "protected": protected, "conflicts": [], "changed": false },
            "next_steps": next_steps(request.kind, &request.seam_id),
            "performed": performed(),
            "approval": APPROVAL,
            "note": "The contract does not satisfy the resolved pack's input.schema.json. Correct it; Molly does not fill in missing fields.",
        });
    }

    let production = strings(&contract["production_paths"]);
    let test_path = contract["test_path"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let control_path = contract["negative_control"]["path"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let targets: BTreeSet<String> = reads
        .context
        .request
        .explicit_targets
        .iter()
        .map(|target| target.trim().to_owned())
        .collect();
    let mut outside: Vec<String> = Vec::new();
    if !targets.is_empty() {
        for path in production.iter().chain(std::iter::once(&control_path)) {
            if !path.is_empty() && !targets.contains(path) && !outside.contains(path) {
                outside.push(path.clone());
            }
        }
    }
    let scope = json!({
        "production_paths": inert(&json!(production)),
        "test_path": inert_text(&test_path),
        "negative_control_path": inert_text(&control_path),
        "requested_targets": inert(&json!(targets)),
        "outside_requested_scope": inert(&json!(outside)),
        "widened": false,
    });
    if !outside.is_empty() {
        return refused(
            request,
            "HANDOFF_SCOPE_WIDENING",
            "The contract names production paths outside the compile request's explicit_targets. Molly does not widen scope; ask again with those targets, or narrow the contract.",
            json!({ "scope": scope, "contract": contract_view }),
        );
    }

    let mut conflicts: Vec<String> = Vec::new();
    let mut touched: Vec<&String> = production.iter().collect();
    touched.push(&control_path);
    if request.kind == HandoffKind::Test {
        touched.push(&test_path);
    }
    for path in touched {
        if protected.contains(path) && !conflicts.contains(path) {
            conflicts.push(path.clone());
        }
    }
    if !conflicts.is_empty() {
        return refused(
            request,
            "HANDOFF_PROTECTED_TEST",
            "The handoff would write or change a protected test. Protected tests change only through a new, separately approved test lock; this draft never changes one.",
            json!({ "conflicts": inert(&json!(conflicts)), "protected": inert(&json!(protected)), "scope": scope }),
        );
    }

    json!({
        "status": "draft",
        "draft_only": true,
        "kind": request.kind.as_str(),
        "seam_id": inert_text(&request.seam_id),
        "pack": pack,
        "contract": contract_view,
        "scope": scope,
        "protected_tests": { "protected": inert(&json!(protected)), "conflicts": [], "changed": false },
        "next_steps": next_steps(request.kind, &request.seam_id),
        "performed": performed(),
        "approval": APPROVAL,
        "verified": [
            "The contract satisfies the resolved pack's input.schema.json.",
            "Every production path is inside the compile request's explicit_targets, or no targets were requested.",
            "No production path, negative control path or generated test path is a protected test.",
        ],
        "advisory": [
            "The cases, expected results and negative control in the contract are the requester's claims until PRE, POST and sensitivity run through molly:seam.",
        ],
    })
}
