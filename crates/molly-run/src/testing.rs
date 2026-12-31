//! What the unit tests of this crate share: a directory that goes away, the inputs of the
//! fixture task, and a model that answers from a script.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use molly_redaction::{Redactor, WorkspaceEnv};
use serde_json::Value;

use crate::{Options, Workflow, load_workflow};

/// A directory that is removed when the test ends.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "molly-run-{label}-{}-{}",
            std::process::id(),
            crate::durable::now_ms()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        Self(dir.canonicalize().expect("real path"))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1")
}

/// The options of a run of the fixture task with its state and evidence in `root`.
pub fn options(root: &Path) -> Options {
    Options {
        task: fixture().join("task.json"),
        workflow: fixture().join("workflow.yaml"),
        evidence_root: root.join("evidence"),
        verifier: PathBuf::from("no-verifier"),
        ollama_url: "http://127.0.0.1:1".to_owned(),
        state_root: root.join("state"),
        run_id: None,
        lease_ttl_ms: 60_000,
        tracker: None,
        consent: None,
    }
}

/// The workflow of the fixture task, with `from` replaced by `to`.
pub fn workflow(from: &str, to: &str) -> Workflow {
    let text = std::fs::read_to_string(fixture().join("workflow.yaml")).expect("workflow.yaml");
    assert!(text.contains(from), "{from}");
    load_workflow(text.replace(from, to).as_bytes()).expect("workflow")
}

/// A redactor that knows no variable. It finds a token by its shape.
pub fn redactor() -> Redactor {
    Redactor::new(&[], &WorkspaceEnv::Absent)
}

/// A model on a loopback address that gives one answer, and the body it was sent.
pub fn model(status: u16, answer: Value) -> (String, Receiver<Value>) {
    script(status, vec![answer])
}

/// A model on a loopback address that gives these answers, one to each request in order, and
/// the bodies it was sent.
pub fn script(status: u16, answers: Vec<Value>) -> (String, Receiver<Value>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let _ = sender.send(serde_json::from_slice(&body).unwrap_or(Value::Null));
            let answer = answer.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (url, receiver)
}
