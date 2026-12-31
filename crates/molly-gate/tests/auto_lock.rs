use molly_gate::cli;

// The non-person refusal is tested with a scratch gate home in cli.rs,
// because the public writing commands always use the account's own gate home.
#[test]
fn approve_auto_lock_does_not_take_a_gate_home() {
    let root = std::env::temp_dir().join(format!(
        "molly-gate-auto-lock-argument-{}",
        std::process::id()
    ));
    let out = cli::run(&[
        "approve-auto-lock".to_owned(),
        "--by".to_owned(),
        "Mary".to_owned(),
        "--gate-home".to_owned(),
        root.to_string_lossy().into_owned(),
    ]);
    assert_eq!(out.code, 2, "stderr: {}", out.stderr);
    assert!(!root.exists());
}
