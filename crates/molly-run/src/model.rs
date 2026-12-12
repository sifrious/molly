//! The local model's client: one request to Ollama on a loopback address, and what its
//! errors say.

use serde_json::{Value, json};

use crate::{RunError, local_url};

/// The workflow says `inference: local-only`, so the model endpoint must be plain HTTP on
/// a loopback address: `127.0.0.0/8`, `[::1]` or `localhost`. Nothing else is contacted.
///
/// # Errors
///
/// Returns [`RunError::Task`] for any other scheme or host.
pub fn check_local_model_url(url: &str) -> Result<(), RunError> {
    if local_url::is_loopback_http(url) {
        Ok(())
    } else {
        Err(RunError::Task(format!(
            "local_only: the model endpoint must be http:// on a loopback address (127.0.0.1, [::1] or localhost), not {url:?}"
        )))
    }
}

/// Default seconds allowed for one model request, when the stage sets no
/// `request_timeout_s`.
pub const DEFAULT_REQUEST_TIMEOUT_S: u64 = 600;

/// The JSON body of one `/api/generate` request. `keep_alive` is sent only when the
/// workflow sets it, so Ollama's own default applies otherwise.
fn generate_body(model: &str, prompt: &str, keep_alive: Option<i64>, warmup: bool) -> Value {
    let mut body =
        json!({"model": model, "prompt": prompt, "stream": false, "options": {"temperature": 0}});
    if warmup {
        body["options"]["num_predict"] = json!(1);
    }
    if let Some(keep_alive) = keep_alive {
        body["keep_alive"] = json!(keep_alive);
    }
    body
}

/// The message for a failed `/api/generate` request. Ollama answers 404 for a model it
/// does not have, so that case names the model and the command that fixes it.
fn request_error(model: &str, error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(404, _) => {
            format!(
                "model `{model}` is not installed in Ollama (status code 404); run `ollama pull {model}`"
            )
        }
        other => other.to_string(),
    }
}

pub(crate) fn ollama(
    url: &str,
    model: &str,
    prompt: &str,
    timeout_s: u64,
    keep_alive: Option<i64>,
    warmup: bool,
) -> Result<Value, String> {
    check_local_model_url(url).map_err(|error| error.to_string())?;
    let agent = ureq::AgentBuilder::new().redirects(0).build();
    let response = agent
        .post(&format!("{url}/api/generate"))
        .timeout(std::time::Duration::from_secs(timeout_s))
        .send_json(generate_body(model, prompt, keep_alive, warmup))
        .map_err(|error| request_error(model, error))?;

    response
        .into_json::<Value>()
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod local_only_tests {
    use super::check_local_model_url;

    #[test]
    fn only_loopback_http_model_endpoints_are_accepted() {
        for good in [
            "http://127.0.0.1:11434",
            "http://localhost:11434",
            "http://[::1]:11434",
            "http://127.0.0.2:11434/",
        ] {
            assert!(check_local_model_url(good).is_ok(), "{good}");
        }
        for bad in [
            "http://gage-nonlocal.invalid:11434",
            "https://127.0.0.1:11434",
            "http://10.0.0.5:11434",
            "http://127.0.0.1.example.com:11434",
            "http://user@evil.example:11434",
            "http://127.0.0.1@evil.example:11434",
            "http://localhost:1@10.0.0.45:11434",
            "http://localhost.:11434",
            "http://localhost.evil.com:11434",
            "http://127.0.0.1%2eevil.com:11434",
            "ftp://127.0.0.1",
            "",
        ] {
            assert!(check_local_model_url(bad).is_err(), "{bad}");
        }
    }
}

#[cfg(test)]
mod generate_body_tests {
    use super::{generate_body, request_error};
    use serde_json::json;

    #[test]
    fn keep_alive_is_sent_only_when_the_workflow_sets_it() {
        let plain = generate_body("m", "p", None, false);
        assert!(plain.get("keep_alive").is_none());
        assert_eq!(plain["options"], json!({"temperature": 0}));

        let pinned = generate_body("m", "p", Some(-1), false);
        assert_eq!(pinned["keep_alive"], json!(-1));
    }

    #[test]
    fn a_404_names_the_missing_model_and_the_pull_command() {
        let response = ureq::Response::new(404, "Not Found", "").expect("response");
        let message = request_error("nemotron-x:1b", ureq::Error::Status(404, response));
        assert!(
            message.contains("`nemotron-x:1b` is not installed"),
            "{message}"
        );
        assert!(message.contains("ollama pull nemotron-x:1b"), "{message}");

        let other = ureq::Response::new(500, "Server Error", "").expect("response");
        assert!(request_error("m", ureq::Error::Status(500, other)).contains("500"));
    }

    #[test]
    fn a_warmup_request_asks_for_one_token_and_keeps_the_model_loaded() {
        let warm = generate_body("m", "", Some(-1), true);
        assert_eq!(warm["prompt"], json!(""));
        assert_eq!(warm["options"]["num_predict"], json!(1));
        assert_eq!(warm["keep_alive"], json!(-1));
    }
}
