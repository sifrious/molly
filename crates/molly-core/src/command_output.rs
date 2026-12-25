//! What the settings and journal commands print, as `WritesJson`, `ReportsFailures` and
//! Laravel Prompts print it.

use molly_redaction::Redactor;
use molly_seams::{split_code, value};
use serde_json::{Map, Value};

/// `WritesJson::writeJson`: unescaped slashes, escaped Unicode, no newline (the caller adds it).
pub fn encode(document: &Value) -> String {
    value::encode_cli(document).unwrap_or_else(|| {
        "{\"status\":\"error\",\"error\":\"COMMAND_FAILED: The document cannot be encoded as JSON.\"}"
            .to_owned()
    })
}

/// `ReportsFailures::diagnosticLine`: whitespace collapsed, `COMMAND_FAILED` when no code leads.
pub fn diagnostic_line(message: &str) -> String {
    let line = message.split_whitespace().collect::<Vec<_>>().join(" ");

    if split_code(&line).0.is_some() {
        line
    } else {
        format!("COMMAND_FAILED: {line}")
    }
}

/// Laravel Prompts `note()`: a blank line first, then each message line indented by one space,
/// and a blank line after every note.
pub fn notes(messages: &[String]) -> String {
    let mut out = String::from("\n");
    for message in messages {
        for line in message.split('\n') {
            out.push_str(&format!(" {line}\n"));
        }
        out.push('\n');
    }

    out
}

/// `ReportsFailures::reportFailure`. With `--json` the document goes to stdout and one
/// `CODE: message` line to stderr. Without it, the message goes to stderr as a red Prompts note.
/// The message and the document are redacted with the secrets of this process. The `Ok` pair is
/// stdout and the exit code, which is always 1.
pub fn report_failure(message: &str, document: Option<Value>, json: bool) -> (String, u8) {
    let redactor = Redactor::of_process();
    let message = String::from_utf8_lossy(&redactor.text(message.as_bytes())).into_owned();

    if json {
        let document = document.unwrap_or_else(|| {
            let mut map = Map::new();
            map.insert("status".to_owned(), Value::String("error".to_owned()));
            map.insert("error".to_owned(), Value::String(message.clone()));
            Value::Object(map)
        });
        eprintln!("{}", diagnostic_line(&message));

        return (encode(&redactor.value(&document)), 1);
    }

    let mut text = String::from("\n");
    for line in message.split('\n') {
        text.push_str(&format!("\u{1b}[31m {line}\u{1b}[39m\n"));
    }
    eprintln!("{text}");

    (String::new(), 1)
}
