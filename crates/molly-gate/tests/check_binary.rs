//! `molly-gate check` as a binary: a refusal names the gate folder it read, the account's own,
//! as the real path `molly-core capabilities` prints. The command takes no gate folder, so this
//! test uses a refusal that comes before the decisions log is read (a hand-off for another
//! task): nothing of the account's gate is read or written.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

#[test]
fn a_check_refusal_names_the_accounts_gate_folder() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let task = root.join("../molly-run/fixtures/m1/task.json");
    let handoff = root.join("../../contracts/wave0/fixtures/handoff/minimal.json");
    let expected = molly_gate::gate::this_users_gate_home().expect("the account's home");
    let existed = expected.exists();
    let output = Command::new(env!("CARGO_BIN_EXE_molly-gate"))
        .args(["check", "--task"])
        .arg(&task)
        .arg("--handoff")
        .arg(&handoff)
        .output()
        .expect("molly-gate");
    assert_eq!(output.status.code(), Some(6), "{output:?}");
    let document: Value = serde_json::from_slice(&output.stdout).expect("one JSON document");
    assert_eq!(document["error"], "gate_refused");
    assert_eq!(document["gate_home"], expected.to_string_lossy().as_ref());
    assert_eq!(expected.exists(), existed, "check wrote nothing");
}
