use std::process::Command;

use molly_gate::cli::EXIT_NOT_A_PERSON;
use molly_gate::testing::TestGate;

#[test]
fn approve_auto_lock_refuses_non_person_invocation() {
    const CHILD: &str = "MOLLY_TEST_ISOLATED_AUTO_LOCK";
    if std::env::var_os(CHILD).is_none() {
        // A separate process makes this a non-person invocation even in a person's terminal.
        // The refusal marker can only take authority away.
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "approve_auto_lock_refuses_non_person_invocation",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("MOLLY_GATE_REFUSE", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let root = std::env::temp_dir().join(format!(
        "molly-gate-isolated-auto-lock-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let gate = root.join("gate");
    let out = TestGate::at(&gate).approve_auto_lock();
    let wrote = gate.exists();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(out.code, EXIT_NOT_A_PERSON, "stderr: {}", out.stderr);
    assert!(!wrote, "a refused approval must not write the gate home");
}
