//! The seam errors of `molly_seams`, as this server answers them.

use molly_seams::SeamError;
use serde_json::json;

/// `error` with the words of this server. An operation that Rust does not serve names the server
/// and the PHP server beside it, where `molly_seams` names its own reader. Every other error is
/// the same from `molly-core seams` and from here.
#[must_use]
pub fn answered(mut error: SeamError) -> SeamError {
    if error.code == "SEAM_OPERATION_UNAVAILABLE" {
        error.message = error
            .message
            .replacen("The Rust seam reader", "The Rust Molly server", 1);
        error.expected = json!("molly:seam through the PHP server (mcp:start molly)");
        error.repair =
            "Run this operation through the PHP Molly MCP server or molly:seam.".to_owned();
    }

    error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_operation_that_rust_does_not_serve_is_reworded() {
        let error = answered(SeamError::unavailable("plan", "it changes a run."));
        assert_eq!(
            error.full_message(),
            "SEAM_OPERATION_UNAVAILABLE: The Rust Molly server does not serve the plan operation: it changes a run."
        );
        assert_eq!(error.observed, "plan");
        let other = SeamError::new("INPUT_INVALID", "The Rust seam reader", "request");
        assert_eq!(answered(other.clone()), other);
    }
}
