//! Backends turn a frame of semantic cells into the text a terminal or a pipe receives
//! (principle E).
//!
//! [`NativeCellBackend`] is the default and the only backend `molly-core render` needs: plain
//! Rust, no Node, no extra crate. [`BackendRegistry`] can also hold external adapters, each an
//! [`ExperimentalAdapterSpec`] naming a program. An adapter receives the frame as JSON on stdin
//! (`molly-term-frame/1`: viewport, mode, theme and styled runs per row) and writes the encoded
//! frame on stdout. Registering one never changes the default; it is used only when
//! `--backend` names it. The frame digest is always computed from the native cell buffer, so an
//! adapter cannot change what the digest attests.

use std::fmt;
use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use super::assets::Theme;
use super::buffer::FrameBuffer;
use super::scene::RenderMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendCapabilities {
    pub ansi_color: bool,
    pub unicode: bool,
    pub motion: bool,
    /// Rendering starts another program.
    pub external_process: bool,
}

impl BackendCapabilities {
    pub fn to_json(self) -> Value {
        json!({
            "ansi_color": self.ansi_color,
            "unicode": self.unicode,
            "motion": self.motion,
            "external_process": self.external_process,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendError {
    Unknown {
        name: String,
        available: Vec<String>,
    },
    Registration(String),
    Adapter {
        name: String,
        message: String,
    },
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BackendError::Unknown { name, available } => write!(
                f,
                "Unknown backend {name}. Available: {}.",
                available.join(", ")
            ),
            BackendError::Registration(message) => write!(f, "{message}"),
            BackendError::Adapter { name, message } => {
                write!(f, "Adapter {name} failed: {message}")
            }
        }
    }
}

pub trait TerminalBackend {
    fn name(&self) -> &str;
    fn capabilities(&self) -> BackendCapabilities;
    /// Encode the frame for `mode`. Rows are joined by `\n`, with no newline after the last.
    fn encode(
        &self,
        frame: &FrameBuffer,
        mode: RenderMode,
        theme: &Theme,
    ) -> Result<String, BackendError>;
}

/// The default backend: SGR sequences from the theme in `ansi` and `reduced-motion`, and text
/// with no escape or control character in `colorless`, `plain` and `json`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeCellBackend;

impl TerminalBackend for NativeCellBackend {
    fn name(&self) -> &str {
        "native"
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            ansi_color: true,
            unicode: true,
            motion: true,
            external_process: false,
        }
    }

    fn encode(
        &self,
        frame: &FrameBuffer,
        mode: RenderMode,
        theme: &Theme,
    ) -> Result<String, BackendError> {
        if !mode.colored() {
            return Ok(frame.lines().join("\n"));
        }
        let mut out = String::new();
        for y in 0..frame.rows() {
            if y > 0 {
                out.push('\n');
            }
            let mut active: Option<&str> = None;
            for (style, text) in frame.runs(y) {
                let sgr = theme.sgr(style);
                if sgr != active {
                    match sgr {
                        Some(parameters) => {
                            out.push_str("\x1b[0;");
                            out.push_str(parameters);
                            out.push('m');
                        }
                        None => out.push_str("\x1b[0m"),
                    }
                    active = sgr;
                }
                out.push_str(&text);
            }
            if active.is_some() {
                out.push_str("\x1b[0m");
            }
        }

        Ok(out)
    }
}

/// An optional external renderer, named on the command line as `--adapter <name>=<program>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExperimentalAdapterSpec {
    pub name: String,
    pub program: String,
}

impl ExperimentalAdapterSpec {
    pub fn parse(text: &str) -> Result<ExperimentalAdapterSpec, String> {
        match text.split_once('=') {
            Some((name, program)) if !name.is_empty() && !program.is_empty() => {
                Ok(ExperimentalAdapterSpec {
                    name: name.to_owned(),
                    program: program.to_owned(),
                })
            }
            _ => Err(format!("--adapter needs <name>=<program>, not {text:?}.")),
        }
    }
}

/// The frame protocol an adapter reads on stdin.
pub fn frame_payload(frame: &FrameBuffer, mode: RenderMode, theme: &Theme) -> Value {
    let runs: Vec<Value> = (0..frame.rows())
        .map(|y| {
            Value::Array(
                frame
                    .runs(y)
                    .into_iter()
                    .map(|(style, text)| json!({"style": style.name(), "text": text}))
                    .collect(),
            )
        })
        .collect();

    json!({
        "protocol": "molly-term-frame/1",
        "mode": mode.name(),
        "viewport": {"cols": frame.cols(), "rows": frame.rows()},
        "theme": theme.to_json(),
        "runs": runs,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExternalAdapter {
    spec: ExperimentalAdapterSpec,
}

impl TerminalBackend for ExternalAdapter {
    fn name(&self) -> &str {
        &self.spec.name
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            ansi_color: true,
            unicode: true,
            motion: true,
            external_process: true,
        }
    }

    fn encode(
        &self,
        frame: &FrameBuffer,
        mode: RenderMode,
        theme: &Theme,
    ) -> Result<String, BackendError> {
        let failed = |message: String| BackendError::Adapter {
            name: self.spec.name.clone(),
            message,
        };
        let payload = format!("{}\n", frame_payload(frame, mode, theme));
        let mut child = Command::new(&self.spec.program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| failed(format!("cannot start {}: {error}", self.spec.program)))?;
        // Write from another thread, so an adapter that answers before reading everything
        // cannot fill its output pipe and wait for us forever.
        let stdin = child.stdin.take();
        let writer = std::thread::spawn(move || match stdin {
            Some(mut stdin) => stdin.write_all(payload.as_bytes()),
            None => Ok(()),
        });
        let output = child
            .wait_with_output()
            .map_err(|error| failed(error.to_string()))?;
        let written = writer
            .join()
            .map_err(|_| failed("the frame writer stopped".to_owned()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(failed(format!("{}: {}", output.status, stderr.trim())));
        }
        written.map_err(|error| failed(format!("cannot write the frame: {error}")))?;
        let mut text = String::from_utf8(output.stdout)
            .map_err(|_| failed("output is not UTF-8".to_owned()))?;
        if text.ends_with('\n') {
            text.pop();
        }

        Ok(text)
    }
}

/// The native backend and any registered adapters. `native` is the default and is reserved.
#[derive(Debug, Default)]
pub struct BackendRegistry {
    native: NativeCellBackend,
    adapters: Vec<ExternalAdapter>,
}

impl BackendRegistry {
    pub fn register(&mut self, spec: ExperimentalAdapterSpec) -> Result<(), BackendError> {
        if spec.name == self.native.name() {
            return Err(BackendError::Registration(
                "The name native is reserved for the built-in backend.".to_owned(),
            ));
        }
        if self.adapters.iter().any(|a| a.spec.name == spec.name) {
            return Err(BackendError::Registration(format!(
                "Adapter {} is registered twice.",
                spec.name
            )));
        }
        self.adapters.push(ExternalAdapter { spec });

        Ok(())
    }

    pub fn names(&self) -> Vec<String> {
        std::iter::once(self.native.name().to_owned())
            .chain(self.adapters.iter().map(|a| a.spec.name.clone()))
            .collect()
    }

    pub fn select(&self, name: &str) -> Result<&dyn TerminalBackend, BackendError> {
        if name == self.native.name() {
            return Ok(&self.native);
        }
        self.adapters
            .iter()
            .find(|a| a.spec.name == name)
            .map(|a| a as &dyn TerminalBackend)
            .ok_or_else(|| BackendError::Unknown {
                name: name.to_owned(),
                available: self.names(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::super::assets::{AssetBundle, load};
    use super::super::buffer::Style;
    use super::*;

    fn theme() -> Theme {
        load(&AssetBundle::builtin()).expect("assets").theme
    }

    #[test]
    fn term_render_native_is_the_default_and_reserved() {
        let mut registry = BackendRegistry::default();
        assert_eq!(
            registry.select("native").map(|b| b.name().to_owned()),
            Ok("native".to_owned())
        );
        let reserved = registry.register(ExperimentalAdapterSpec {
            name: "native".into(),
            program: "x".into(),
        });
        assert!(reserved.is_err());
        registry
            .register(ExperimentalAdapterSpec::parse("echo=/bin/cat").expect("spec"))
            .expect("registers");
        assert!(
            registry
                .register(ExperimentalAdapterSpec::parse("echo=/bin/cat").expect("spec"))
                .is_err()
        );
        assert_eq!(
            registry.names(),
            vec!["native".to_owned(), "echo".to_owned()]
        );
        assert_eq!(
            registry
                .select("native")
                .map(|b| b.capabilities().external_process),
            Ok(false)
        );
        let Err(unknown) = registry.select("ink").map(|b| b.name().to_owned()) else {
            panic!("ink is not registered");
        };
        assert_eq!(
            unknown.to_string(),
            "Unknown backend ink. Available: native, echo."
        );
        assert!(ExperimentalAdapterSpec::parse("noprogram=").is_err());
    }

    #[test]
    fn term_render_native_ansi_resets_every_styled_row() {
        let mut frame = FrameBuffer::new(8, 2);
        let next = frame.put(0, 0, "ab", Style::Failed);
        frame.put(next, 0, "cd", Style::Plain);
        frame.put(0, 1, "ef", Style::Plain);
        let ansi = NativeCellBackend
            .encode(&frame, RenderMode::Ansi, &theme())
            .expect("encodes");
        assert_eq!(ansi, "\x1b[0;31mab\x1b[0mcd\nef");
        let plain = NativeCellBackend
            .encode(&frame, RenderMode::Colorless, &theme())
            .expect("encodes");
        assert_eq!(plain, "abcd\nef");
    }

    #[cfg(unix)]
    #[test]
    fn term_render_an_adapter_reads_the_frame_protocol() {
        let mut registry = BackendRegistry::default();
        registry
            .register(ExperimentalAdapterSpec::parse("echo=cat").expect("spec"))
            .expect("registers");
        let mut frame = FrameBuffer::new(4, 1);
        frame.put(0, 0, "設a", Style::Title);
        let out = registry
            .select("echo")
            .and_then(|b| b.encode(&frame, RenderMode::Plain, &theme()))
            .expect("cat echoes the payload");
        let payload: Value = serde_json::from_str(&out).expect("JSON");
        assert_eq!(payload["protocol"], "molly-term-frame/1");
        assert_eq!(payload["runs"][0][0]["text"], "設a");
        assert_eq!(payload["runs"][0][0]["style"], "title");

        registry
            .register(
                ExperimentalAdapterSpec::parse("missing=/nonexistent/molly-adapter").expect("spec"),
            )
            .expect("registers");
        let error = registry
            .select("missing")
            .and_then(|b| b.encode(&frame, RenderMode::Plain, &theme()))
            .expect_err("cannot start");
        assert!(
            error
                .to_string()
                .starts_with("Adapter missing failed: cannot start"),
            "{error}"
        );
    }
}
