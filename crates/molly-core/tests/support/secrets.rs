//! Secrets for the tests about evidence. They are made while a test runs, so no file of
//! this repository holds text with the shape of a token.

/// A token that its shape alone gives away.
pub fn token() -> String {
    format!("ghp_{}", "a1".repeat(18))
}

/// A value that only the name of its variable makes a secret.
pub const PASSWORD_VARIABLE: &str = "PROBE_PASSWORD";

pub fn password() -> String {
    "value-without-shape-".repeat(2)
}

/// No eight bytes of `secret` in a row are in `text`.
pub fn assert_no_piece(text: &str, secret: &str) {
    for start in 0..=secret.len() - 8 {
        let piece = &secret[start..start + 8];
        assert!(!text.contains(piece), "{piece:?} is in {text}");
    }
}
