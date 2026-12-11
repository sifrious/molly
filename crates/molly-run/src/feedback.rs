use serde_json::{Value, to_string};

/// At most this many characters from the end of each command's stdout and stderr tails.
pub const TAIL_CHARS: usize = 3000;

/// At most this many characters from the start of the previous candidate diff.
pub const DIFF_CHARS: usize = 6000;

/// The `<verification>` body for a repair prompt: blockers, the last command's output tails and
/// the previous candidate diff.
pub fn repair_feedback(verdict: &Value, previous_diff: &str) -> String {
    // 1. Blockers part
    let blockers_json = verdict
        .get("blockers")
        .and_then(|v| v.as_array())
        .map(|arr| to_string(arr).unwrap_or_else(|_| "[]".to_string()))
        .unwrap_or_else(|| "[]".to_string());
    let mut parts = vec![format!("Blockers: {}", blockers_json)];

    // 2. Last command's stdout/stderr tails
    if let Some(commands) = verdict.get("commands").and_then(|v| v.as_array()) {
        if let Some(last_cmd) = commands.last() {
            // Helper to process a tail field
            let process_tail = |field: &str, tag: &str| {
                let raw = last_cmd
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

/// True when a repair prompt is byte-identical to the previous one (same prompt hash).
pub fn no_progress(previous_prompt_sha: Option<&str>, prompt_sha: &str) -> bool {
    previous_prompt_sha == Some(prompt_sha)
}
