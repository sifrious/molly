//! What a model's reply is worth to a run: the model did not answer, the answer holds no
//! code, or it holds the new contents of the file.

use std::path::PathBuf;

use molly_run::extract_code;
use molly_run::reply::Reply;
use serde_json::json;

#[test]
fn an_error_means_the_model_was_unavailable() {
    let result = json!({"error": "connection refused", "request_ms": 3});
    assert_eq!(Reply::of(&result), Reply::Unavailable);
}

#[test]
fn an_answer_without_a_code_block_holds_no_code() {
    for response in [
        "I fixed it, trust me.",
        "",
        "```rust\n\n```\n",
        "```rust",
        "```rust\npub fn a() {}```",
    ] {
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

#[test]
fn code_is_taken_from_the_first_fence_only() {
    assert_eq!(
        extract_code("Here:\n```rust\nfn a() {}\n```\nmore\n```\nx\n```").as_deref(),
        Some("fn a() {}\n")
    );
    assert_eq!(extract_code("no code here"), None);
    assert_eq!(extract_code("```rust\n\n```"), None);
}

/// What is read from a reply that holds `code` in a block.
fn sent_back(code: &str) -> Option<String> {
    extract_code(&format!("Here it is:\n```rust\n{code}```\nDone."))
}

#[test]
fn backticks_inside_the_code_do_not_end_it() {
    for code in [
        "const FENCE: &str = \"```\";\nfn a() {}\n",
        "/// Reply with one ```rust block.\nfn a() {}\n",
        "/// ```\n/// a();\n/// ```\nfn a() {}\n",
        "const REPLY: &str = \"\n```rust\n````\n\";\nfn a() {}\n",
    ] {
        assert_eq!(sent_back(code).as_deref(), Some(code));
    }
    // The limit that stays: a line of nothing but three backticks.
    assert_eq!(sent_back("/*\n```\n*/\n").as_deref(), Some("/*\n"));
}

#[test]
fn a_script_that_prints_code_blocks_comes_back_byte_for_byte() {
    let path = "../../scripts/linear/ticket-graph.php";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
    let script = std::fs::read_to_string(path).expect("script");
    assert!(script.contains("'```mermaid'"), "it prints a code block");
    assert_eq!(sent_back(&script), Some(script));
}

#[test]
fn the_lines_around_the_code_may_hold_white_space() {
    for opening in ["```", "```rust", "  ```php", "```rust \r"] {
        for closing in ["```", "   ```", "```  ", "```\r", "\t``` \r"] {
            let reply = format!("{opening}\nfn a() {{}}\n{closing}\nDone.");
            let code = extract_code(&reply);
            assert_eq!(code.as_deref(), Some("fn a() {}\n"), "{reply:?}");
        }
    }
    let windows = "```rust\r\nfn a() {}\r\n\r\nfn b() {}\r\n```\r\n";
    assert_eq!(
        extract_code(windows).as_deref(),
        Some("fn a() {}\r\n\r\nfn b() {}\r\n"),
        "the line ends stay as they came"
    );
}

#[test]
fn a_block_starts_and_ends_on_a_line_of_its_own() {
    assert_eq!(
        extract_code("I use one ```rust block.\n```rust\nfn a() {}\n```").as_deref(),
        Some("fn a() {}\n")
    );
    for reply in [
        "```rust\nfn a() {}\n",
        "```rust\nfn a() {}```",
        "```rust\nfn a() {}```\nDone.\n",
        "Here it is: ```rust\nfn a() {}\n```\n",
        "```\n \n```\n```rust\nfn a() {}\n```",
    ] {
        assert_eq!(extract_code(reply), None, "{reply:?}");
    }
}
