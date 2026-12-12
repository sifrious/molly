//! What a model's reply is worth to a run: the model did not answer, the answer holds no
//! code, or it holds the new contents of the file.

use molly_run::reply::Reply;
use serde_json::json;

#[test]
fn an_error_means_the_model_was_unavailable() {
    let result = json!({"error": "connection refused", "request_ms": 3});
    assert_eq!(Reply::of(&result), Reply::Unavailable);
}

#[test]
fn an_answer_without_a_code_block_holds_no_code() {
    for response in ["I fixed it, trust me.", "", "```rust\n\n```\n", "```rust"] {
        let result = json!({"response": response, "request_ms": 3});
        assert_eq!(Reply::of(&result), Reply::NoCode, "{response:?}");
    }
    assert_eq!(Reply::of(&json!({"request_ms": 3})), Reply::NoCode);
    assert_eq!(Reply::of(&json!({"response": null})), Reply::NoCode);
}

#[test]
fn an_answer_with_a_code_block_holds_the_new_contents() {
    let result = json!({"response": "Here:\n```rust\npub fn a() {}\n```\nDone."});
    assert_eq!(
        Reply::of(&result),
        Reply::Code("pub fn a() {}\n".to_owned())
    );
}
