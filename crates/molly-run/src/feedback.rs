use serde_json::{Value, to_string};

/// At most this many characters from the end of each command's stdout and stderr tails.
pub const TAIL_CHARS: usize = 3000;

/// At most this many characters from the start of the previous candidate diff.
pub const DIFF_CHARS: usize = 6000;

/// The `<verification>` body for a repair prompt: blockers, the output tails of one command
/// and the previous candidate diff.
pub fn repair_feedback(verdict: &Value, previous_diff: &str) -> String {
    // 1. Blockers part
    let blockers_json = verdict
        .get("blockers")
        .and_then(|v| v.as_array())
        .map(|arr| to_string(arr).unwrap_or_else(|_| "[]".to_string()))
        .unwrap_or_else(|| "[]".to_string());
    let mut parts = vec![format!("Blockers: {}", blockers_json)];

    // 2. The stdout/stderr tails of one command
    if let Some(commands) = verdict.get("commands").and_then(|v| v.as_array()) {
        if let Some(record) = shown(commands) {
            // Helper to process a tail field
            let process_tail = |field: &str, tag: &str| {
                let raw = record
                    .get(field)
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim_end();
                if raw.is_empty() {
                    None
                } else {
                    let chars: Vec<char> = raw.chars().collect();
                    let len = chars.len();
                    let start = len.saturating_sub(TAIL_CHARS);
                    let tail: String = chars[start..].iter().collect();
                    Some(format!("<{tag}>\n{tail}\n</{tag}>"))
                }
            };

            if let Some(stdout_part) = process_tail("stdout_tail", "stdout") {
                parts.push(stdout_part);
            }
            if let Some(stderr_part) = process_tail("stderr_tail", "stderr") {
                parts.push(stderr_part);
            }
        }
    }

    // 3. Previous diff part
    let trimmed_diff = previous_diff.trim_end();
    if !trimmed_diff.is_empty() {
        let chars: Vec<char> = trimmed_diff.chars().collect();
        let end = chars.len().min(DIFF_CHARS);
        let diff_slice: String = chars[..end].iter().collect();
        parts.push(format!(
            "<previous_attempt>\n{diff_slice}\n</previous_attempt>"
        ));
    }

    parts.join("\n\n")
}

/// The record of the command whose output a repair gets: the first test command that failed,
/// because it says why the code is wrong, or else the first gate that failed. When none did, a
/// protected test was not reported, and the last test command is shown. The output of a gate
/// says nothing about that.
fn shown(commands: &[Value]) -> Option<&Value> {
    let (gates, tests): (Vec<&Value>, Vec<&Value>) = commands.iter().partition(|record| record["kind"] == "gate");
    let failed = |record: &&Value| {
        record["exit_code"] != 0
            || record["timed_out"] == true
            || record["escaped_group"] == true
    };
    tests
        .iter()
        .copied()
        .find(failed)
        .or_else(|| gates.iter().copied().find(failed))
        .or_else(|| tests.last().copied())
}

/// True when a repair prompt is byte-identical to the previous one (same prompt hash).
pub fn no_progress(previous_prompt_sha: Option<&str>, prompt_sha: &str) -> bool {
    previous_prompt_sha == Some(prompt_sha)
}
