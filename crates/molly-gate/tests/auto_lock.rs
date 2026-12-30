use molly_gate::cli::{self, EXIT_NOT_A_PERSON};

#[test]
fn approve_auto_lock_refuses_non_person_invocation() {
    let out = cli::run(&[
        "approve-auto-lock".to_owned(),
        "--by".to_owned(),
        "Mary".to_owned(),
    ]);
    assert_eq!(out.code, EXIT_NOT_A_PERSON, "stderr: {}", out.stderr);
}
