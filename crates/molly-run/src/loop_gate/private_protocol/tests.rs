use super::*;
use serde_json::json;

const BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const TASK: &[u8] = b"task bytes bound to revision";

fn fresh() -> PrivateProtocol {
    serde_json::from_value(json!({
        "schema": "molly.private-protocol/1",
        "profile": {"id": "local-demo", "revision": "1", "stages": [
            {"id": "a", "required_outputs": ["alpha"]},
            {"id": "b", "required_outputs": ["beta"]},
            {"id": "c", "required_outputs": ["gamma"]},
        ]},
        "base_revision": BASE, "task_sha256": sha256_hex(TASK), "receipts": []
    }))
    .unwrap()
}

fn record(profile: &mut PrivateProtocol, nth: usize, key: &str) {
    profile
        .record_next(
            nth,
            TASK,
            BASE,
            BTreeMap::from([(key.into(), json!({"proof": nth}))]),
        )
        .unwrap();
}

#[test]
fn continues_only_after_both_valid_outputs() {
    let mut profile = fresh();
    assert_eq!(
        profile.require_next(3, TASK, BASE),
        Err("private_protocol_stage_not_next")
    );
    record(&mut profile, 1, "alpha");
    assert_eq!(
        profile.require_next(3, TASK, BASE),
        Err("private_protocol_stage_not_next")
    );
    assert_eq!(
        profile.record_next(2, TASK, BASE, BTreeMap::new()),
        Err("private_protocol_invalid_output")
    );
    record(&mut profile, 2, "beta");
    let restored: PrivateProtocol =
        serde_json::from_slice(&serde_json::to_vec(&profile).unwrap()).unwrap();
    assert_eq!(restored.require_next(3, TASK, BASE), Ok(()));
    assert_eq!(
        restored.output(1, "alpha", TASK, BASE),
        Ok(&json!({"proof": 1}))
    );
    assert_eq!(
        restored.require_next(2, TASK, BASE),
        Err("private_protocol_stage_not_next")
    );
}

#[test]
fn refuses_transplanted_and_tampered_records() {
    let mut profile = fresh();
    record(&mut profile, 1, "alpha");
    record(&mut profile, 2, "beta");
    assert_eq!(
        profile.require_next(3, b"other", BASE),
        Err("private_protocol_identity_mismatch")
    );
    let mut reordered = profile.clone();
    reordered.receipts.swap(0, 1);
    assert_eq!(
        reordered.require_next(3, TASK, BASE),
        Err("private_protocol_receipt_mismatch")
    );
    let mut changed_profile = profile.clone();
    changed_profile.profile.revision = "2".into();
    assert_eq!(
        changed_profile.require_next(3, TASK, BASE),
        Err("private_protocol_receipt_mismatch")
    );
    profile.receipts[0].outputs.get_mut("alpha").unwrap().value = json!(42);
    assert_eq!(
        profile.output(2, "beta", TASK, BASE),
        Err("private_protocol_invalid_output")
    );
}

#[test]
fn refuses_omitting_checkpoint_after_journal_binding() {
    let rows = [json!({"phase": "private_protocol_bound", "sha256": "bound"})];
    assert!(super::super::LoopGate::require_bound_input(&rows).is_err());
    assert!(super::super::LoopGate::require_bound_input(&[json!({"phase": "loop_bound"})]).is_ok());
}
