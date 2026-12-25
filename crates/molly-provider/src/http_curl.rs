//! HTTPS through the system `curl`.
//!
//! The workspace's `ureq` is built without TLS, and adding a TLS stack means new dependencies
//! and a changed `Cargo.lock` that every parallel agent would conflict on. The metered API is
//! the only HTTPS call Molly makes, so it goes through `curl`. The URL, the headers (the API
//! key is one) and the body travel as a curl config on stdin, never as arguments, so no other
//! process can read them from `ps`.

use std::time::Duration;

use serde_json::Value;

use crate::transport::{
    Header, HttpResponse, Invocation, RunError, Runner, SystemRunner, TransportError,
};

/// One quoted curl config value: curl reads `\\`, `\"`, `\n`, `\r` and `\t` inside quotes.
fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The most bytes the quoted body may take in the curl config. Quoting doubles every `\` and
/// `"`, and curl fails on a config line much past 10 MB.
const MAX_QUOTED_BODY: usize = 9 * 1024 * 1024;

/// The config curl reads from stdin for one request.
pub(crate) fn config(
    method: &str,
    url: &str,
    headers: &[Header<'_>],
    body: Option<&Value>,
) -> String {
    let mut config = format!("url = {}\nrequest = {}\n", quoted(url), quoted(method));
    for (name, value) in headers {
        config.push_str(&format!(
            "header = {}\n",
            quoted(&format!("{name}: {value}"))
        ));
    }
    // Without this curl waits for "100 Continue" on a large body.
    config.push_str("header = \"Expect:\"\n");
    if let Some(body) = body {
        config.push_str("header = \"content-type: application/json\"\n");
        config.push_str(&format!("data-raw = {}\n", quoted(&body.to_string())));
    }
    config
}

/// Splits `curl -i` output into the final status, headers and body, skipping `1xx` blocks.
pub(crate) fn parse(output: &str) -> Option<HttpResponse> {
    let mut rest = output;
    loop {
        let (head, tail) = rest
            .split_once("\r\n\r\n")
            .or_else(|| rest.split_once("\n\n"))?;
        let mut lines = head.lines();
        let status: u16 = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
        if (100..200).contains(&status) {
            rest = tail;
            continue;
        }
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        return Some(HttpResponse {
            status,
            headers,
            body: tail.to_owned(),
        });
    }
}

pub(crate) fn request(
    method: &str,
    url: &str,
    headers: &[Header<'_>],
    body: Option<&Value>,
    timeout: Duration,
) -> Result<HttpResponse, TransportError> {
    let dirty = |text: &str| text.chars().any(|c| c.is_control() && c != '\t');
    if dirty(url)
        || headers
            .iter()
            .any(|(name, value)| dirty(name) || dirty(value))
    {
        return Err(TransportError::Unreachable(
            "a URL or header holds a control character; not sent".into(),
        ));
    }
    if body.is_some_and(|body| quoted(&body.to_string()).len() > MAX_QUOTED_BODY) {
        return Err(TransportError::TooLarge);
    }
    let command = Invocation {
        program: "curl".to_owned(),
        // The metered key is for the header only; curl never needs it in its environment.
        env_remove: vec!["ANTHROPIC_API_KEY".into(), "ANTHROPIC_AUTH_TOKEN".into()],
        args: vec![
            "-q".into(),
            "--silent".into(),
            "--show-error".into(),
            "--include".into(),
            "--suppress-connect-headers".into(),
            "--http1.1".into(),
            "--proto".into(),
            "=https".into(),
            "--max-time".into(),
            timeout.as_secs().max(1).to_string(),
            "--config".into(),
            "-".into(),
        ],
        ..Invocation::default()
    };
    let output = SystemRunner
        .run(
            &command,
            &config(method, url, headers, body),
            timeout + Duration::from_secs(5),
        )
        .map_err(|error| match error {
            RunError::Timeout => TransportError::Timeout,
            RunError::NotFound(_) => TransportError::Unreachable("curl is not installed".into()),
            RunError::TooLarge => TransportError::Unreachable("the reply was too large".into()),
        })?;
    match output.code {
        Some(0) => parse(&output.stdout)
            .ok_or_else(|| TransportError::Unreachable("curl returned no HTTP response".into())),
        Some(28) => Err(TransportError::Timeout),
        _ => Err(TransportError::Unreachable(crate::text::scrub(
            &output.stderr,
        ))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_key_and_body_go_in_the_config_not_the_arguments() {
        let config = config(
            "POST",
            "https://api.example/v1",
            &[("x-api-key", "k-1")],
            Some(&json!({"a": "line\n\"q\""})),
        );
        assert!(config.contains("header = \"x-api-key: k-1\""));
        assert!(config.contains("data-raw = \"{\\\"a\\\":\\\"line\\\\n\\\\\\\"q\\\\\\\"\\\"}\""));
        assert!(config.contains("request = \"POST\""));
    }

    #[test]
    fn a_control_character_in_a_header_is_refused_before_curl_runs() {
        let result = request(
            "POST",
            "https://api.example/v1",
            &[("x-api-key", "k\nx-evil: 1")],
            None,
            Duration::from_secs(1),
        );
        assert!(matches!(result, Err(TransportError::Unreachable(_))));
    }

    #[test]
    fn a_body_that_quotes_past_the_limit_is_refused_before_curl_runs() {
        // 6 MB of quote characters double to 12 MB in the config.
        let body = serde_json::json!({"p": "\"".repeat(6 * 1024 * 1024)});
        let result = request(
            "POST",
            "https://api.example/v1",
            &[],
            Some(&body),
            Duration::from_secs(1),
        );
        assert_eq!(result.unwrap_err(), TransportError::TooLarge);
    }

    #[test]
    fn the_final_response_is_read_past_a_continue_block() {
        let raw =
            "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 429 Too Many\r\nRetry-After: 7\r\n\r\n{\"e\":1}";
        let response = parse(raw).expect("response");
        assert_eq!(response.status, 429);
        assert_eq!(response.header("retry-after"), Some("7"));
        assert_eq!(response.body, "{\"e\":1}");
    }
}
