//! Greeting text used by Molly's negative Milestone 1 fixture.

/// The greeting shipped with the crate, read from `data/greeting.txt`.
pub const GREETING_FILE: &str = include_str!("../data/greeting.txt");

/// Returns the shipped greeting.
pub fn greeting() -> &'static str {
    GREETING_FILE.trim()
}
