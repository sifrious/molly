//! The wave 0 molly-mcp contract files against the code: `engineering-tools.json` (three tools
//! served today) and `php-tools-not-ported.json` (the answer key for this port).

use molly_mcp::engineering::tool_list;
use molly_mcp::knowledge_input::validate_knowledge;
use molly_mcp::plan_input::validate_plan;
use molly_mcp::readonly::{
    PLAN_READ_OPERATIONS, PLAN_WRITE_OPERATIONS, VERIFY_NOT_PORTED_OPERATIONS,
    VERIFY_READ_OPERATIONS, VERIFY_WRITE_OPERATIONS, tool_list as read_tool_list,
};
use molly_mcp::tool_descriptors::{descriptor, input_schema};
use molly_mcp::verify_input::validate_verify;
use serde_json::{Value, json};

fn contract(file: &str) -> Value {
    let text = match file {
        "engineering-tools.json" => {
            include_str!("../../../contracts/wave0/molly-mcp/engineering-tools.json")
        }
        _ => include_str!("../../../contracts/wave0/molly-mcp/php-tools-not-ported.json"),
    };
    serde_json::from_str(text).expect("contract json")
}

fn tool<'a>(document: &'a Value, name: &str) -> &'a Value {
    document["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == name)
        .unwrap_or_else(|| panic!("{name} is not in the contract"))
}

/// The sample calls that `contracts/wave0/validate.php` makes.
#[test]
fn contract_sample_calls_pass_the_ported_validators() {
    assert_eq!(
        validate_knowledge(
            &json!({"concept": "Queue", "namespace": "laravel", "version": "12", "depth": 2, "limit": 20})
        ),
        Ok(())
    );
    assert_eq!(
        validate_plan(&json!({"operation": "show", "id": "plan-17"})),
        Ok(())
    );
    assert_eq!(
        validate_verify(&json!({"operation": "check_evidence", "check_id": "M04.2", "attempt": 1})),
        Ok(())
    );
}

/// Every call the contract's `merry_subset` allows is accepted; each limit it states is enforced.
#[test]
fn merry_subsets_are_accepted_and_their_limits_hold() {
    let document = contract("php-tools-not-ported.json");

    let plan = &tool(&document, "molly_plan")["merry_subset"];
    assert_eq!(plan["properties"]["operation"]["const"], "show");
    assert_eq!(
        validate_plan(&json!({"operation": "show", "id": "a"})),
        Ok(())
    );
    assert_eq!(
        validate_plan(&json!({"operation": "show", "id": "a".repeat(100)})),
        Ok(())
    );
    assert!(validate_plan(&json!({"operation": "show", "id": "a".repeat(101)})).is_err());
    assert!(validate_plan(&json!({"operation": "show"})).is_err());

    let verify = &tool(&document, "molly_verify")["merry_subset"];
    let allowed: Vec<&str> = verify["properties"]["operation"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|operation| operation.as_str().unwrap())
        .collect();
    // molly-mcp-tools 1.1 dropped inspect_permissions from Merry's subset (contract issue 5):
    // the subset is exactly the operations served, and none of it is a not-ported one.
    let mut served: Vec<&str> = VERIFY_READ_OPERATIONS.to_vec();
    let mut want = allowed.clone();
    served.sort_unstable();
    want.sort_unstable();
    assert_eq!(served, want);
    assert!(
        allowed
            .iter()
            .all(|operation| !VERIFY_NOT_PORTED_OPERATIONS.contains(operation))
    );
    for operation in allowed {
        let arguments =
            json!({"operation": operation, "check_id": "M04.2", "evidence": "x", "attempt": 1});
        assert_eq!(validate_verify(&arguments), Ok(()), "{operation}");
    }
    assert!(
        validate_verify(&json!({"operation": "check_evidence", "check_id": "x".repeat(21)}))
            .is_err()
    );
    assert!(validate_verify(&json!({"operation": "latest", "evidence": "x".repeat(501)})).is_err());
    assert!(validate_verify(&json!({"operation": "latest", "attempt": 0})).is_err());

    let knowledge = &tool(&document, "molly_knowledge")["inputSchema"]["properties"];
    assert_eq!(knowledge["depth"]["maximum"], 3);
    assert!(validate_knowledge(&json!({"concept": "Queue", "depth": 4})).is_err());
    assert!(validate_knowledge(&json!({"concept": "x".repeat(201)})).is_err());
    assert_eq!(
        validate_knowledge(&json!({"concept": "x".repeat(200)})),
        Ok(())
    );
    assert!(validate_knowledge(&json!({"concept": "Queue", "namespace": "other"})).is_err());
    assert!(validate_knowledge(&json!({"concept": "Queue", "version": "11x"})).is_err());
}

/// The contract names the operations Merry must not call. This server refuses exactly those.
#[test]
fn contract_operations_split_into_served_and_refused() {
    let document = contract("php-tools-not-ported.json");
    let verify_refused: Vec<&str> = VERIFY_WRITE_OPERATIONS
        .iter()
        .chain(VERIFY_NOT_PORTED_OPERATIONS.iter())
        .copied()
        .collect();
    for (name, key, served, refused) in [
        (
            "molly_plan",
            "plan",
            &PLAN_READ_OPERATIONS[..],
            &PLAN_WRITE_OPERATIONS[..],
        ),
        (
            "molly_verify",
            "verify",
            &VERIFY_READ_OPERATIONS[..],
            &verify_refused[..],
        ),
    ] {
        let schema: Value = serde_json::from_str(input_schema(key).unwrap()).unwrap();
        let all: Vec<&str> = schema["properties"]["operation"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|operation| operation.as_str().unwrap())
            .collect();
        let mut split: Vec<&str> = served.iter().chain(refused.iter()).copied().collect();
        split.sort_unstable();
        let mut want = all.clone();
        want.sort_unstable();
        assert_eq!(
            split, want,
            "{name}: every PHP operation is served or refused"
        );
        let uses = tool(&document, name)["merry_uses"].as_str().unwrap();
        for operation in served {
            assert!(
                uses.contains(operation),
                "{name}: merry_uses does not name {operation}"
            );
        }
    }
}

/// The read tools advertise the PHP descriptions and schemas, and only the plan and verify
/// descriptions carry the read-only note.
#[test]
fn read_tool_list_matches_the_contract_names_and_php_schemas() {
    let document = contract("php-tools-not-ported.json");
    let listed = read_tool_list();
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), 3);
    for tool_entry in listed {
        let name = tool_entry["name"].as_str().unwrap();
        let from_contract = tool(&document, name);
        let php_description = from_contract["description"].as_str().unwrap();
        assert!(
            tool_entry["description"]
                .as_str()
                .unwrap()
                .starts_with(php_description),
            "{name}"
        );
        let key = name.trim_start_matches("molly_");
        assert_eq!(descriptor(key).unwrap().description, php_description);
        let published: Value = serde_json::from_str(input_schema(key).unwrap()).unwrap();
        assert_eq!(tool_entry["inputSchema"], published, "{name}");
        assert_eq!(tool_entry["annotations"]["readOnlyHint"], true, "{name}");
    }
    assert_eq!(
        listed[0]["description"],
        tool(&document, "molly_knowledge")["description"]
    );
}

/// The three tools the server lists today are the three in `engineering-tools.json`. The one
/// difference allowed is the optional `seams` input of `molly_engineering_retrieve` and
/// `molly_engineering_check`, which main added after the contract was frozen (`docs/rust/wave2/decisions/join-on-main.md`, decision
/// 29). A caller that follows the contract never sends it. Any other difference still fails.
#[test]
fn engineering_tool_list_still_matches_its_contract() {
    let document = contract("engineering-tools.json");
    let live = tool_list();
    let live = live.as_array().unwrap();
    let frozen = document["tools"].as_array().unwrap();
    assert_eq!(live.len(), frozen.len());
    for (live, frozen) in live.iter().zip(frozen) {
        assert_eq!(live["name"], frozen["name"]);
        assert_eq!(live["description"], frozen["description"]);
        let mut schema = live["inputSchema"].clone();
        if live["name"] == "molly_engineering_retrieve" || live["name"] == "molly_engineering_check"
        {
            let seams = schema["properties"]
                .as_object_mut()
                .and_then(|properties| properties.shift_remove("seams"));
            assert!(
                seams.is_some(),
                "the seams input is gone: remove this allowance"
            );
            let required = schema["required"].as_array().unwrap();
            assert!(
                !required.contains(&json!("seams")),
                "seams must stay optional: the contract's callers do not send it"
            );
        }
        assert_eq!(schema, frozen["inputSchema"], "{}", live["name"]);
        assert_eq!(
            live["annotations"], frozen["annotations"],
            "{}",
            live["name"]
        );
    }
}
