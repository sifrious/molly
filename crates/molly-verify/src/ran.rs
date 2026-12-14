//! What the test programs of one `cargo test` ran. A protected file cannot change, so a program
//! that has the file in it and left none of its tests out ran all of them.

/// What one test program did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Program {
    /// The source files in it. The first one is its root.
    pub sources: Vec<String>,
    /// The names of the tests that it reported as `ok`.
    pub passed: Vec<String>,
    /// The names of the tests that it skipped because of `#[ignore]`.
    pub ignored: Vec<String>,
    /// How many tests the words of the command left out, from its last line. `None` when it has
    /// no last line, or one with other numbers than the lines before it.
    pub left_out: Option<usize>,
}

/// What became of the tests in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ran {
    /// These tests passed, and no test of the file was ignored or left out.
    Passed(Vec<String>),
    /// These tests did not pass. An empty list when nobody knows their names.
    Not(Vec<String>),
    /// No test program has the file in it.
    Nowhere,
    /// Nobody can say it, with the reason.
    Unknown(String),
}
