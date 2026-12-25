//! The Claude Code adapter: runs the `claude` process with the person's subscription login.
//!
//! `claude --print --output-format json --model <id>`, the prompt on stdin. No tools unless the
//! stage profile names them. Usage comes from the JSON result's `usage`.
//!
//! The child is isolated so a request can only use the subscription login:
//!
//! - It runs in a fresh empty directory, so no project `CLAUDE.md`, settings or files are near it.
//! - Its environment is built from an allow-list ([`ENV_ALLOW`]), never inherited, so a cloud
//!   provider switch (`CLAUDE_CODE_USE_BEDROCK`, `_VERTEX`, `_FOUNDRY`), a base URL, custom
//!   headers or an API key in the parent cannot reach it.
//! - `--setting-sources ""` loads no user, project or local settings (no hooks, `env` blocks
//!   or `apiKeyHelper`), and `--strict-mcp-config` loads no MCP server.
//! - `--permission-mode dontAsk` never prompts and never auto-allows. Only tools named in
//!   [`ALLOWED_TOOLS`] can be requested; anything else is refused with `Unsupported`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::text::{scrub, valid_model_id};
use crate::transport::{Invocation, ProcessOutput, RunError, Runner, SystemRunner};
use crate::{Availability, Provider, ProviderError, ProviderKind, Reply, Request, Usage, env};

/// The only variables the child inherits. The login lives in the home directory and the
/// keychain; nothing here selects a provider, a host or a credential. `CLAUDE_CONFIG_DIR` only
/// moves where the login is read from.
pub const ENV_ALLOW: [&str; 8] = [
    "HOME",
    "PATH",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "CLAUDE_CONFIG_DIR",
];

/// The tool names a stage may ask for: read-only built-ins. `default`, `Bash`, `Edit` and the
/// rest are refused, because Molly applies every edit itself.
pub const ALLOWED_TOOLS: [&str; 3] = ["Read", "Grep", "Glob"];

/// The `authMethod` of `claude auth status` that is the subscription login.
const SUBSCRIPTION_AUTH: &str = "claude.ai";

/// Seconds allowed for the availability probes, which send no prompt.
const PROBE_TIMEOUT_S: u64 = 20;

fn system_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The `claude` process, run through a [`Runner`].
pub struct ClaudeCode {
    program: String,
    runner: Arc<dyn Runner>,
    now_ms: fn() -> u64,
    /// The directory the read tools may open. Without one, a request that names tools is refused.
    workspace: Option<PathBuf>,
    /// When a usage-limit reply said the window resets, in Unix ms.
    exhausted_until_ms: Mutex<Option<u64>>,
}

impl std::fmt::Debug for ClaudeCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ClaudeCode { .. }")
    }
}

impl ClaudeCode {
    /// The `claude` on PATH, or the binary named by `MOLLY_CLAUDE_BIN` in the process
    /// environment, run for real. [`crate::build_providers`] also reads the Molly env file.
    pub fn system() -> ClaudeCode {
        let program = std::env::var(env::MOLLY_CLAUDE_BIN)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "claude".to_owned());
        ClaudeCode::new(&program, Arc::new(SystemRunner))
    }

    pub fn new(program: &str, runner: Arc<dyn Runner>) -> ClaudeCode {
        ClaudeCode {
            program: program.to_owned(),
            runner,
            now_ms: system_now_ms,
            workspace: None,
            exhausted_until_ms: Mutex::new(None),
        }
    }

    /// The directory the read tools (`Read`, `Grep`, `Glob`) may open: passed as `--add-dir`, and
    /// the only path the allowed-tool rules match. Without it a stage that names tools is refused,
    /// because an unscoped `Read` can open any file the person can, such as `~/.ssh` or `.env`.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unsupported`] for a relative path, or one with a control character,
    /// parenthesis or comma, which would change the meaning of a permission rule.
    pub fn with_workspace(
        mut self,
        workspace: &std::path::Path,
    ) -> Result<ClaudeCode, ProviderError> {
        let text = workspace.to_string_lossy();
        if !workspace.is_absolute()
            || text
                .chars()
                .any(|c| c.is_control() || "(),*?[]{}".contains(c))
        {
            return Err(ProviderError::Unsupported {
                detail: "the workspace must be an absolute path without control characters, brackets, parentheses or commas".to_owned(),
            });
        }
        self.workspace = Some(workspace.to_path_buf());
        Ok(self)
    }

    /// Replaces the clock, so a test can say what time it is.
    #[must_use]
    pub fn with_clock(mut self, now_ms: fn() -> u64) -> ClaudeCode {
        self.now_ms = now_ms;
        self
    }

    /// The invocation for one request: the isolation flags, the allow-listed environment and
    /// the empty working directory in `scratch`. The system text is in `scratch`'s system file,
    /// passed by path, so neither `ps` nor the prompt's own text can reach it.
    fn invocation(&self, request: &Request, scratch: &Scratch) -> Invocation {
        let mut env = child_env(|name| std::env::var(name).ok());
        env.push((
            "CLAUDE_CODE_MAX_OUTPUT_TOKENS".to_owned(),
            request.max_output_tokens.to_string(),
        ));
        let mut args: Vec<String> = [
            "--print",
            "--output-format",
            "json",
            "--model",
            &request.model,
            "--no-session-persistence",
            "--safe-mode",
            "--disable-slash-commands",
            "--strict-mcp-config",
            "--setting-sources",
            "",
            "--permission-mode",
            "dontAsk",
            "--tools",
            &request.tools.join(","),
        ]
        .iter()
        .map(|arg| (*arg).to_owned())
        .collect();
        if request.system.is_some() {
            args.push("--append-system-prompt-file".to_owned());
            args.push(scratch.system_file.to_string_lossy().into_owned());
        }
        if let (false, Some(workspace)) = (request.tools.is_empty(), &self.workspace) {
            // `//` starts an absolute path in a permission rule.
            let root = format!("/{}/**", workspace.to_string_lossy());
            args.push("--add-dir".to_owned());
            args.push(workspace.to_string_lossy().into_owned());
            args.push("--allowedTools".to_owned());
            args.push(
                request
                    .tools
                    .iter()
                    .map(|tool| format!("{tool}({root})"))
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        Invocation {
            program: self.program.clone(),
            args,
            cwd: Some(scratch.cwd.clone()),
            env_clear: true,
            env,
            env_remove: Vec::new(),
        }
    }

    fn probe(&self, args: &[&str], scratch: &Scratch) -> Result<ProcessOutput, RunError> {
        let command = Invocation {
            program: self.program.clone(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: Some(scratch.cwd.clone()),
            env_clear: true,
            env: child_env(|name| std::env::var(name).ok()),
            env_remove: Vec::new(),
        };
        self.runner
            .run(&command, "", Duration::from_secs(PROBE_TIMEOUT_S))
    }

    fn remember_window(&self, resets_at_ms: Option<u64>) {
        *self.exhausted_until_ms.lock().expect("lock") = resets_at_ms;
    }

    fn rate_limited(&self, text: &str) -> ProviderError {
        let resets_at_ms = limit_reset_ms(text);
        self.remember_window(resets_at_ms);
        ProviderError::RateLimited {
            retry_after: resets_at_ms
                .map(|at| Duration::from_millis(at.saturating_sub((self.now_ms)()))),
        }
    }
}

/// The allow-listed variables `lookup` has. Pure, so a test can offer a hostile environment.
fn child_env(lookup: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    ENV_ALLOW
        .iter()
        .filter_map(|name| lookup(name).map(|value| ((*name).to_owned(), value)))
        .collect()
}

/// What one run needs on disk, removed after it. `cwd` is an empty directory the child runs in.
/// `system_file` is a sibling of it, not inside it, so the child's `Read` tool cannot open it.
struct Scratch {
    root: PathBuf,
    cwd: PathBuf,
    system_file: PathBuf,
}

impl Scratch {
    fn new() -> std::io::Result<Scratch> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "molly-claude-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&root)?;
        let cwd = root.join("work");
        std::fs::create_dir(&cwd)?;
        Ok(Scratch {
            system_file: root.join("system.txt"),
            root,
            cwd,
        })
    }

    /// Writes the system text to a file only the owner can read.
    fn write_system(&self, text: &str) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.system_file)?;
        file.write_all(text.as_bytes())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The reset time (Unix ms) in `Claude AI usage limit reached|<epoch seconds>`, the form
/// `src/Usage/ClaudeCodeUsageCollector.php` reads.
fn limit_reset_ms(text: &str) -> Option<u64> {
    let (_, tail) = text.split_once("limit reached|")?;
    let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
    if !(9..=11).contains(&digits.len()) {
        return None;
    }
    digits.parse::<u64>().ok()?.checked_mul(1000)
}

fn mentions_limit(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("limit reached")
        || lower.contains("hit your limit")
        || lower.contains("rate limit")
}

fn mentions_login(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("not logged in")
        || lower.contains("/login")
        || lower.contains("invalid api key")
        || lower.contains("authentication")
}

/// The result object: the whole stdout, or the `result` entry of an array of events.
fn result_object(stdout: &str) -> Option<Value> {
    match serde_json::from_str::<Value>(stdout.trim()).ok()? {
        Value::Array(events) => events
            .into_iter()
            .rev()
            .find(|event| event["type"] == "result"),
        object @ Value::Object(_) => Some(object),
        _ => None,
    }
}

/// The model that answered: the only key of `modelUsage`, or the one that wrote the most.
fn answering_model(result: &Value, requested: &str) -> String {
    let named = result["modelUsage"].as_object().and_then(|models| {
        models
            .iter()
            .max_by_key(|(_, entry)| entry["outputTokens"].as_u64().unwrap_or(0))
            .map(|(name, _)| name.clone())
    });
    named
        .filter(|name| valid_model_id(name))
        .unwrap_or_else(|| requested.to_owned())
}

impl Provider for ClaudeCode {
    fn kind(&self) -> ProviderKind {
        ProviderKind::ClaudeCode
    }

    fn availability(&self, _model: &str) -> Availability {
        if let Some(resets_at_ms) = *self.exhausted_until_ms.lock().expect("lock") {
            if resets_at_ms > (self.now_ms)() {
                return Availability::WindowExhausted {
                    resets_at_ms: Some(resets_at_ms),
                };
            }
        }
        let Ok(scratch) = Scratch::new() else {
            return Availability::Unavailable {
                reason: "could not make a scratch directory for the `claude` probe".to_owned(),
            };
        };
        match self.probe(&["--version"], &scratch) {
            Ok(output) if output.code == Some(0) => {}
            Ok(_) | Err(RunError::NotFound(_) | RunError::TooLarge) => {
                return Availability::Unavailable {
                    reason: format!(
                        "the `claude` program did not run; install Claude Code or set {}",
                        env::MOLLY_CLAUDE_BIN
                    ),
                };
            }
            Err(RunError::Timeout) => {
                return Availability::Unavailable {
                    reason: "the `claude` program did not answer `--version` in time".to_owned(),
                };
            }
        }
        // `claude auth status` reads the login without a request. Only the subscription login
        // counts: an API key, a cloud provider or an unreadable answer is not ready.
        let status = self
            .probe(&["auth", "status"], &scratch)
            .ok()
            .and_then(|output| serde_json::from_str::<Value>(output.stdout.trim()).ok());
        let Some(status) = status else {
            return Availability::Unavailable {
                reason:
                    "could not read `claude auth status`; the subscription login is unconfirmed"
                        .to_owned(),
            };
        };
        if status["loggedIn"].as_bool() != Some(true) {
            return Availability::Unavailable {
                reason: "Claude Code is not logged in; run `claude auth login`".to_owned(),
            };
        }
        if status["authMethod"].as_str() != Some(SUBSCRIPTION_AUTH)
            || status["apiProvider"]
                .as_str()
                .is_some_and(|provider| provider != "firstParty")
        {
            return Availability::Unavailable {
                reason: "Claude Code is not using the subscription login (claude.ai); Molly will not use an API key or a cloud provider here".to_owned(),
            };
        }
        Availability::Ready
    }

    fn warm(&self, _model: &str, _keep_alive: Option<i64>) -> Result<(), ProviderError> {
        Ok(())
    }

    fn ask(&self, request: &Request) -> Result<Reply, ProviderError> {
        if !valid_model_id(&request.model) {
            return Err(ProviderError::Unsupported {
                detail: "the model name holds characters a model id may not".to_owned(),
            });
        }
        if let Some(tool) = request
            .tools
            .iter()
            .find(|tool| !ALLOWED_TOOLS.contains(&tool.as_str()))
        {
            return Err(ProviderError::Unsupported {
                detail: format!(
                    "tool `{}` is not allowed; claude-code stages may name only {}",
                    scrub(tool),
                    ALLOWED_TOOLS.join(", ")
                ),
            });
        }
        let scratch = Scratch::new().map_err(|_| ProviderError::Unavailable {
            reason: "could not make a scratch directory for the `claude` run".to_owned(),
        })?;
        if !request.tools.is_empty() && self.workspace.is_none() {
            return Err(ProviderError::Unsupported {
                detail: "a stage that names tools needs a workspace; call with_workspace"
                    .to_owned(),
            });
        }
        if let Some(system) = &request.system {
            scratch
                .write_system(system)
                .map_err(|_| ProviderError::Unavailable {
                    reason: "could not write the system prompt file".to_owned(),
                })?;
        }
        let start = std::time::Instant::now();
        let output = self
            .runner
            .run(
                &self.invocation(request, &scratch),
                &request.prompt,
                request.timeout,
            )
            .map_err(|error| match error {
                RunError::Timeout => ProviderError::Timeout {
                    after: request.timeout,
                },
                RunError::TooLarge => ProviderError::Invalid {
                    detail: "claude wrote more output than Molly keeps".to_owned(),
                },
                RunError::NotFound(_) => ProviderError::Unavailable {
                    reason: format!(
                        "the `claude` program did not start; install Claude Code or set {}",
                        env::MOLLY_CLAUDE_BIN
                    ),
                },
            })?;
        let request_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);

        let Some(result) = result_object(&output.stdout) else {
            return Err(self.without_result(&output));
        };
        let text = result["result"].as_str().unwrap_or_default();
        if result["is_error"].as_bool() == Some(true) {
            return Err(if mentions_limit(text) {
                self.rate_limited(text)
            } else if mentions_login(text) {
                ProviderError::Unavailable {
                    reason: "Claude Code is not logged in; run `claude auth login`".to_owned(),
                }
            } else {
                ProviderError::Invalid {
                    detail: scrub(text),
                }
            });
        }
        if output.code != Some(0) {
            return Err(ProviderError::Invalid {
                detail: format!("claude exited with status {}", output.code.unwrap_or(-1)),
            });
        }
        let Some(answer) = result["result"].as_str() else {
            return Err(ProviderError::Invalid {
                detail: "the result has no `result` text".to_owned(),
            });
        };
        if answer.trim().is_empty() || result["stop_reason"].as_str() == Some("refusal") {
            return Err(ProviderError::Invalid {
                detail: if answer.trim().is_empty() {
                    "claude returned an empty reply".to_owned()
                } else {
                    "claude refused the request".to_owned()
                },
            });
        }
        // A reply that went through means the window is open.
        self.remember_window(None);
        let usage = &result["usage"];
        Ok(Reply {
            text: answer.to_owned(),
            model: answering_model(&result, &request.model),
            usage: Usage {
                input_tokens: usage["input_tokens"].as_u64(),
                output_tokens: usage["output_tokens"].as_u64(),
                cache_read_tokens: usage["cache_read_input_tokens"].as_u64(),
                cache_write_tokens: usage["cache_creation_input_tokens"].as_u64(),
            },
            request_ms: result["duration_ms"].as_u64().unwrap_or(request_ms),
            total_duration_ns: None,
            // A subscription request has no price. `total_cost_usd` is an estimate at API rates.
            cost_usd: None,
            truncated: result["stop_reason"].as_str() == Some("max_tokens"),
        })
    }
}

impl ClaudeCode {
    /// The error for a run whose stdout held no JSON result.
    fn without_result(&self, output: &ProcessOutput) -> ProviderError {
        if output.code.is_none() {
            return ProviderError::Interrupted;
        }
        let both = format!("{}\n{}", output.stdout, output.stderr);
        if mentions_limit(&both) {
            return self.rate_limited(&both);
        }
        if mentions_login(&both) {
            return ProviderError::Unavailable {
                reason: "Claude Code is not logged in; run `claude auth login`".to_owned(),
            };
        }
        ProviderError::Invalid {
            detail: format!(
                "claude gave no JSON result (status {}): {}",
                output.code.unwrap_or(-1),
                scrub(output.stderr.trim())
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Tier;
    use crate::testing::{FakeRunner, request};

    use super::*;

    const MODEL: &str = "claude-sonnet-5-5";

    fn adapter(runner: &Arc<FakeRunner>) -> ClaudeCode {
        ClaudeCode::new("claude", runner.clone()).with_clock(|| 1_700_000_000_000)
    }

    fn result(extra: &Value) -> String {
        let mut base = json!({
            "type": "result", "subtype": "success", "is_error": false, "duration_ms": 1234,
            "result": "the patch", "stop_reason": "end_turn",
            "usage": {"input_tokens": 120, "output_tokens": 45, "cache_read_input_tokens": 900, "cache_creation_input_tokens": 30},
            "total_cost_usd": 0.01,
            "modelUsage": {"claude-sonnet-5-5-20261001": {"inputTokens": 120, "outputTokens": 45}},
        });
        for (key, value) in extra.as_object().expect("object") {
            base[key] = value.clone();
        }
        base.to_string()
    }

    #[test]
    fn a_reply_reports_text_model_and_usage_and_no_price() {
        let runner = Arc::new(FakeRunner::default());
        runner.push(Ok(FakeRunner::ok(&result(&json!({})))));
        let mut asked = request(Tier::Sonnet, MODEL, "the prompt");
        asked.system = Some("be exact".to_owned());
        asked.max_output_tokens = 2000;
        let reply = adapter(&runner).ask(&asked).expect("reply");
        assert_eq!(reply.text, "the patch");
        assert_eq!(reply.model, "claude-sonnet-5-5-20261001");
        assert_eq!(
            reply.usage,
            Usage {
                input_tokens: Some(120),
                output_tokens: Some(45),
                cache_read_tokens: Some(900),
                cache_write_tokens: Some(30)
            }
        );
        assert_eq!(reply.cost_usd, None);
        assert_eq!(reply.request_ms, 1234);
        assert!(!reply.truncated);

        let run = &runner.runs()[0];
        // Stdin is exactly the prompt: nothing in it can pose as a system line.
        assert_eq!(run.stdin, "the prompt");
        let file = run.command.args[run
            .command
            .args
            .iter()
            .position(|a| a == "--append-system-prompt-file")
            .expect("flag")
            + 1]
        .clone();
        assert_eq!(
            run.command.args,
            [
                "--print",
                "--output-format",
                "json",
                "--model",
                MODEL,
                "--no-session-persistence",
                "--safe-mode",
                "--disable-slash-commands",
                "--strict-mcp-config",
                "--setting-sources",
                "",
                "--permission-mode",
                "dontAsk",
                "--tools",
                "",
                "--append-system-prompt-file",
                file.as_str()
            ]
        );
        // The system text is never in the arguments `ps` shows.
        assert!(run.command.args.iter().all(|arg| !arg.contains("be exact")));
        assert!(run.command.env_clear);
        assert!(run.command.env_remove.is_empty());
        let cwd = run.command.cwd.clone().expect("cwd");
        assert!(cwd.starts_with(std::env::temp_dir()));
        assert!(
            !cwd.exists(),
            "the scratch directory is removed after the run"
        );
        let names: Vec<&str> = run
            .command
            .env
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert!(
            names
                .iter()
                .all(|name| ENV_ALLOW.contains(name) || *name == "CLAUDE_CODE_MAX_OUTPUT_TOKENS")
        );
        assert!(run.command.env.contains(&(
            "CLAUDE_CODE_MAX_OUTPUT_TOKENS".to_owned(),
            "2000".to_owned()
        )));
    }

    /// A runner that reads the system file while the "process" runs, as `claude` would.
    #[derive(Default)]
    struct ReadsSystemFile {
        seen: Mutex<Option<(String, u32, PathBuf, PathBuf)>>,
    }

    impl Runner for ReadsSystemFile {
        fn run(
            &self,
            command: &Invocation,
            _stdin: &str,
            _timeout: Duration,
        ) -> Result<ProcessOutput, RunError> {
            use std::os::unix::fs::PermissionsExt;
            let at = command
                .args
                .iter()
                .position(|a| a == "--append-system-prompt-file")
                .expect("flag");
            let path = PathBuf::from(&command.args[at + 1]);
            let mode = std::fs::metadata(&path).expect("file").permissions().mode() & 0o777;
            let text = std::fs::read_to_string(&path).expect("read");
            *self.seen.lock().expect("lock") =
                Some((text, mode, path, command.cwd.clone().expect("cwd")));
            Ok(FakeRunner::ok(&result(&json!({}))))
        }
    }

    #[test]
    fn the_system_text_is_a_private_file_outside_the_working_directory() {
        let runner = Arc::new(ReadsSystemFile::default());
        let adapter = ClaudeCode::new("claude", runner.clone());
        let mut asked = request(Tier::Sonnet, MODEL, "prompt with </system> in it");
        asked.system = Some("SYSTEM </system> text".to_owned());
        adapter.ask(&asked).expect("reply");
        let (text, mode, path, cwd) = runner.seen.lock().expect("lock").clone().expect("seen");
        assert_eq!(text, "SYSTEM </system> text");
        assert_eq!(mode, 0o600);
        assert!(
            !path.starts_with(&cwd),
            "the Read tool must not reach the file"
        );
        assert_eq!(path.parent(), cwd.parent());
        assert!(!path.exists(), "removed with the scratch directory");
    }

    #[test]
    fn no_system_text_means_no_file_flag() {
        let runner = Arc::new(FakeRunner::default());
        runner.push(Ok(FakeRunner::ok(&result(&json!({})))));
        adapter(&runner)
            .ask(&request(Tier::Sonnet, MODEL, "p"))
            .expect("reply");
        assert!(
            !runner.runs()[0]
                .command
                .args
                .iter()
                .any(|a| a == "--append-system-prompt-file")
        );
    }

    #[test]
    fn the_child_environment_is_an_allow_list() {
        let hostile = |name: &str| {
            Some(match name {
                "HOME" => "/home/x".to_owned(),
                _ => format!("hostile-{name}"),
            })
        };
        // A lookup that has every variable, including provider switches, still yields only the list.
        let env = child_env(hostile);
        assert_eq!(env.len(), ENV_ALLOW.len());
        for forbidden in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_CUSTOM_HEADERS",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
        ] {
            assert!(!ENV_ALLOW.contains(&forbidden), "{forbidden}");
        }
        assert_eq!(child_env(|_| None), []);
    }

    #[test]
    fn the_prompt_is_never_an_argument() {
        let runner = Arc::new(FakeRunner::default());
        runner.push(Ok(FakeRunner::ok(&result(&json!({})))));
        let _ = adapter(&runner).ask(&request(Tier::Sonnet, MODEL, "SECRET-PROMPT-TEXT"));
        let run = &runner.runs()[0];
        assert!(
            run.command
                .args
                .iter()
                .all(|arg| !arg.contains("SECRET-PROMPT-TEXT"))
        );
    }

    #[test]
    fn read_tools_are_scoped_to_the_workspace() {
        let runner = Arc::new(FakeRunner::default());
        runner.push(Ok(FakeRunner::ok(
            &json!({"type": "result", "is_error": false, "result": "x", "usage": {"input_tokens": 3}}).to_string(),
        )));
        let adapter = adapter(&runner)
            .with_workspace(std::path::Path::new("/work/space"))
            .expect("workspace");
        let mut asked = request(Tier::Opus, "claude-opus-5-5", "p");
        asked.tools = vec!["Read".to_owned(), "Grep".to_owned()];
        let reply = adapter.ask(&asked).expect("reply");
        assert_eq!(reply.model, "claude-opus-5-5");
        assert_eq!(reply.usage.input_tokens, Some(3));
        assert_eq!(reply.usage.output_tokens, None);
        assert_eq!(reply.usage.cache_read_tokens, None);
        let args = &runner.runs()[0].command.args;
        let at = |flag: &str| args.iter().position(|arg| arg == flag).expect(flag);
        assert_eq!(args[at("--tools") + 1], "Read,Grep");
        assert_eq!(args[at("--add-dir") + 1], "/work/space");
        assert_eq!(
            args[at("--allowedTools") + 1],
            "Read(//work/space/**),Grep(//work/space/**)"
        );
    }

    #[test]
    fn tools_without_a_workspace_and_odd_workspaces_are_refused() {
        let runner = Arc::new(FakeRunner::default());
        let mut asked = request(Tier::Opus, MODEL, "p");
        asked.tools = vec!["Read".to_owned()];
        assert!(matches!(
            adapter(&runner).ask(&asked),
            Err(ProviderError::Unsupported { .. })
        ));
        assert!(runner.runs().is_empty());
        for bad in ["relative/dir", "/a(b)", "/a,b", "/a\nb", "/a/*"] {
            assert!(
                adapter(&runner)
                    .with_workspace(std::path::Path::new(bad))
                    .is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_tool_outside_the_allow_list_is_refused_before_anything_runs() {
        let runner = Arc::new(FakeRunner::default());
        for tool in ["default", "Bash", "Edit", "Read,Bash", "Bash(git *)"] {
            let mut asked = request(Tier::Sonnet, MODEL, "p");
            asked.tools = vec![tool.to_owned()];
            assert!(
                matches!(
                    adapter(&runner).ask(&asked),
                    Err(ProviderError::Unsupported { .. })
                ),
                "{tool}"
            );
        }
        assert!(runner.runs().is_empty());
    }

    #[test]
    fn empty_replies_and_refusals_are_invalid() {
        let runner = Arc::new(FakeRunner::default());
        runner.push(Ok(FakeRunner::ok(&result(&json!({"result": "  "})))));
        runner.push(Ok(FakeRunner::ok(&result(
            &json!({"stop_reason": "refusal"}),
        ))));
        let adapter = adapter(&runner);
        let asked = request(Tier::Sonnet, MODEL, "p");
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Invalid { .. })
        ));
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Invalid { .. })
        ));
    }

    #[test]
    fn other_limit_wordings_are_rate_limited() {
        for text in [
            "5-hour limit reached",
            "Weekly limit reached ∙ resets Mon",
            "You've hit your limit",
        ] {
            let runner = Arc::new(FakeRunner::default());
            runner.push(Ok(FakeRunner::ok(&result(
                &json!({"is_error": true, "result": text}),
            ))));
            assert!(
                matches!(
                    adapter(&runner).ask(&request(Tier::Sonnet, MODEL, "p")),
                    Err(ProviderError::RateLimited { .. })
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn a_max_tokens_stop_is_truncated() {
        let runner = Arc::new(FakeRunner::default());
        runner.push(Ok(FakeRunner::ok(&result(
            &json!({"stop_reason": "max_tokens"}),
        ))));
        let reply = adapter(&runner)
            .ask(&request(Tier::Sonnet, MODEL, "p"))
            .expect("reply");
        assert!(reply.truncated);
    }

    #[test]
    fn the_usage_limit_is_rate_limited_and_the_window_is_remembered() {
        let runner = Arc::new(FakeRunner::default());
        let limited = json!({"type": "result", "is_error": true, "result": "Claude AI usage limit reached|1700003600"}).to_string();
        runner.push(Ok(ProcessOutput {
            code: Some(1),
            stdout: limited,
            stderr: String::new(),
        }));
        let adapter = adapter(&runner);
        let error = adapter.ask(&request(Tier::Sonnet, MODEL, "p")).unwrap_err();
        assert_eq!(
            error,
            ProviderError::RateLimited {
                retry_after: Some(Duration::from_secs(3600))
            }
        );
        // No new process runs: the answer comes from the remembered window.
        assert_eq!(
            adapter.availability(MODEL),
            Availability::WindowExhausted {
                resets_at_ms: Some(1_700_003_600_000)
            }
        );
        assert_eq!(runner.runs().len(), 1);
    }

    #[test]
    fn failures_map_to_the_trait_errors() {
        let runner = Arc::new(FakeRunner::default());
        runner.push(Err(RunError::NotFound("not found".into())));
        runner.push(Err(RunError::Timeout));
        runner.push(Ok(ProcessOutput {
            code: None,
            stdout: String::new(),
            stderr: String::new(),
        }));
        runner.push(Ok(ProcessOutput {
            code: Some(1),
            stdout: "Not logged in · Please run /login".to_owned(),
            stderr: String::new(),
        }));
        runner.push(Ok(FakeRunner::ok("plain text, not json")));
        runner.push(Ok(FakeRunner::ok(&result(
            &json!({"is_error": true, "result": "something broke"}),
        ))));
        let adapter = adapter(&runner);
        let asked = request(Tier::Sonnet, MODEL, "p");
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Unavailable { .. })
        ));
        assert_eq!(
            adapter.ask(&asked).unwrap_err(),
            ProviderError::Timeout {
                after: asked.timeout
            }
        );
        assert_eq!(adapter.ask(&asked).unwrap_err(), ProviderError::Interrupted);
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Unavailable { .. })
        ));
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Invalid { .. })
        ));
        assert_eq!(
            adapter.ask(&asked).unwrap_err(),
            ProviderError::Invalid {
                detail: "something broke".to_owned()
            }
        );
    }

    #[test]
    fn availability_needs_the_subscription_login_and_sends_no_prompt() {
        let runner = Arc::new(FakeRunner::default());
        let probe = |status: &str| {
            runner.push(Ok(FakeRunner::ok("2.1.0 (Claude Code)")));
            runner.push(Ok(FakeRunner::ok(status)));
        };
        probe(r#"{"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty"}"#);
        probe(r#"{"loggedIn": false}"#);
        probe(r#"{"loggedIn": true, "authMethod": "api_key"}"#);
        probe(r#"{"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "bedrock"}"#);
        probe("not json");
        runner.push(Err(RunError::NotFound("missing".into())));
        let adapter = adapter(&runner);
        assert_eq!(adapter.availability(MODEL), Availability::Ready);
        assert!(
            matches!(adapter.availability(MODEL), Availability::Unavailable { reason } if reason.contains("not logged in"))
        );
        for _ in 0..3 {
            assert!(matches!(
                adapter.availability(MODEL),
                Availability::Unavailable { .. }
            ));
        }
        assert!(
            matches!(adapter.availability(MODEL), Availability::Unavailable { reason } if reason.contains("MOLLY_CLAUDE_BIN"))
        );
        assert!(runner.runs().iter().all(|run| run.stdin.is_empty()));
        assert!(
            runner
                .runs()
                .iter()
                .all(|run| run.command.env_clear && run.command.cwd.is_some())
        );
    }

    #[test]
    fn model_ids_are_checked_against_the_schema_pattern() {
        assert!(valid_model_id("claude-sonnet-5-5-20261001"));
        assert!(valid_model_id("qwen3-coder:30b"));
        assert!(!valid_model_id("claude-opus[1m]"));
        assert!(!valid_model_id(""));
        assert!(!valid_model_id("-x"));
    }
}
