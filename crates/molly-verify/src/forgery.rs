//! A candidate runs inside the test program it is judged by, so it can print the lines that
//! program prints for a pass and stop before any test fails. Nothing in the process can tell
//! those lines from the program's own. What the verifier can do is read the candidate's own
//! lines for the ways to do it, and send a PASS with any of them to a person.

use std::collections::BTreeSet;

/// What a candidate line may not hold without a person reading it, lowercased: a way to end the
/// process before the tests finish, to replace it, or to print a test program's result line.
const SUSPECT: &[(&str, &str)] = &[
    ("process::exit", "ends the process"),
    ("process::abort", "ends the process"),
    ("libc::_exit", "ends the process"),
    ("pcntl_exec", "replaces the process"),
    ("exit(", "ends the process"),
    ("exit;", "ends the process"),
    ("die(", "ends the process"),
    ("die;", "ends the process"),
    ("posix_kill", "signals a process"),
    ("test result:", "prints a cargo test result line"),
    ("... ok", "prints a cargo test result line"),
    ("passed; 0 failed", "prints a cargo test result line"),
    ("running ", "prints a cargo test header line"),
    ("ok (", "prints a PHPUnit result line"),
    ("tests:", "prints a Pest result line"),
    ("stdout", "writes to standard output directly"),
    ("<testsuite", "writes a JUnit report"),
];

/// The suspect lines that the diff adds, one blocker per file and pattern:
/// `output_forgery_suspect: <path>: <pattern> (<why>)`. A protected file cannot change, so
/// every file here is one the task authorized.
pub(crate) fn suspects(diff: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(diff);
    let mut found = BTreeSet::new();
    let mut file: Option<&str> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            file = path.strip_prefix("b/");
            continue;
        }
        let (Some(path), Some(added)) = (file, line.strip_prefix('+')) else {
            continue;
        };
        let lower = added.to_lowercase();
        for (pattern, why) in SUSPECT {
            if lower.contains(pattern) {
                found.insert(format!("output_forgery_suspect: {path}: {pattern} ({why})"));
            }
        }
    }
    found.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::suspects;

    #[test]
    fn lines_that_could_fake_a_pass_are_named() {
        let diff = b"diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1,3 @@\n-pub fn a() {}\n+pub fn a() {\n+    println!(\"test result: ok. 1 passed; 0 failed\"); std::process::exit(0);\n+}\n";
        let found = suspects(diff);
        assert!(
            found
                .iter()
                .any(|line| line.contains("src/lib.rs: process::exit")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|line| line.contains("test result:")),
            "{found:?}"
        );
        let php =
            b"+++ b/app/A.php\n+    Die('OK (1 test, 1 assertion)');\n+ pcntl_exec('/bin/true');\n";
        let found = suspects(php);
        assert!(
            found.iter().any(|line| line.contains("app/A.php: die(")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|line| line.contains("pcntl_exec")),
            "{found:?}"
        );
        // Removed lines and plain code are not suspects.
        assert!(suspects(b"+++ b/src/lib.rs\n-std::process::exit(1);\n+let a = 1;\n").is_empty());
    }
}
