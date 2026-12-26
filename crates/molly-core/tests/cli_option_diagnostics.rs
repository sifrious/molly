use std::process::Command;

fn molly_core() -> Command {
    Command::new(env!("CARGO_BIN_EXE_molly-core"))
}

#[test]
fn suggests_closest_option_for_settings_typo() {
    let output = molly_core()
        .args(["settings", "--timeot", "30"])
        .output()
        .expect("run molly-core");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(r#"The "--timeot" option does not exist. Did you mean "--timeout"?"#),
        "expected closest-option suggestion on stderr, got:
{stderr}"
    );
}

#[test]
fn suggests_closest_option_for_demo_inline_typo() {
    let output = molly_core()
        .args(["demo", "--targt=rust"])
        .output()
        .expect("run molly-core");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(r#"The "--targt" option does not exist. Did you mean "--target"?"#),
        "expected closest-option suggestion on stderr, got:
{stderr}"
    );
}

#[test]
fn omits_suggestion_for_unrelated_unknown_option() {
    let output = molly_core()
        .args(["settings", "--zzzzzz"])
        .output()
        .expect("run molly-core");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(r#"The "--zzzzzz" option does not exist."#),
        "expected standard unknown option error, got:
{stderr}"
    );
    assert!(
        !stderr.contains("Did you mean"),
        "unexpected suggestion for unrelated option:
{stderr}"
    );
}

#[test]
fn preserves_machine_readable_json_output() {
    let output = molly_core()
        .args(["capabilities", "--json"])
        .output()
        .expect("run molly-core");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value =
        serde_json::from_str(&stdout).expect("capabilities --json must emit valid JSON");
    assert!(parsed.is_object(), "expected JSON object, got {parsed}");
}
