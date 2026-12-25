//! Fakes for tests, here and in the crates that consume the trait (R2, R4, R6, R7).
//! Nothing in this module reaches a model or the network.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use crate::transport::{
    Header, Http, HttpResponse, Invocation, ProcessOutput, RunError, Runner, TransportError,
};
use crate::{Availability, Provider, ProviderError, ProviderKind, Reply, Request, Tier, Usage};

/// A request with the defaults a test wants: no tools, no caps, ten seconds.
pub fn request(tier: Tier, model: &str, prompt: &str) -> Request {
    Request {
        tier,
        model: model.to_owned(),
        system: None,
        prompt: prompt.to_owned(),
        prompt_sha256: "0".repeat(64),
        max_output_tokens: 4096,
        max_prompt_tokens: None,
        timeout: Duration::from_secs(10),
        tools: Vec::new(),
        keep_alive: None,
    }
}

/// One HTTP call a [`FakeHttp`] saw.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedHttp {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Value>,
}

/// An [`Http`] that answers from a queue of recorded replies and remembers what it was sent.
#[derive(Default)]
pub struct FakeHttp {
    replies: Mutex<VecDeque<Result<HttpResponse, TransportError>>>,
    seen: Mutex<Vec<RecordedHttp>>,
}

impl FakeHttp {
    pub fn push(&self, reply: Result<HttpResponse, TransportError>) {
        self.replies.lock().expect("lock").push_back(reply);
    }

    pub fn json(status: u16, body: &Value) -> HttpResponse {
        FakeHttp::raw(status, &body.to_string())
    }

    pub fn raw(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
        }
    }

    pub fn requests(&self) -> Vec<RecordedHttp> {
        self.seen.lock().expect("lock").clone()
    }

    fn answer(
        &self,
        method: &str,
        url: &str,
        headers: &[Header<'_>],
        body: Option<&Value>,
    ) -> Result<HttpResponse, TransportError> {
        self.seen.lock().expect("lock").push(RecordedHttp {
            method: method.to_owned(),
            url: url.to_owned(),
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            body: body.cloned(),
        });
        self.replies
            .lock()
            .expect("lock")
            .pop_front()
            .unwrap_or_else(|| Err(TransportError::Unreachable("no recorded reply left".into())))
    }
}

impl Http for FakeHttp {
    fn get(
        &self,
        url: &str,
        headers: &[Header<'_>],
        _timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        self.answer("GET", url, headers, None)
    }

    fn post_json(
        &self,
        url: &str,
        headers: &[Header<'_>],
        body: &Value,
        _timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        self.answer("POST", url, headers, Some(body))
    }
}

/// One process a [`FakeRunner`] was asked to run.
#[derive(Clone, Debug)]
pub struct RecordedRun {
    pub command: Invocation,
    pub stdin: String,
}

/// A [`Runner`] that answers from a queue of recorded outputs and remembers what it was sent.
#[derive(Default)]
pub struct FakeRunner {
    outputs: Mutex<VecDeque<Result<ProcessOutput, RunError>>>,
    seen: Mutex<Vec<RecordedRun>>,
}

impl FakeRunner {
    pub fn push(&self, output: Result<ProcessOutput, RunError>) {
        self.outputs.lock().expect("lock").push_back(output);
    }

    pub fn ok(stdout: &str) -> ProcessOutput {
        ProcessOutput {
            code: Some(0),
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    pub fn runs(&self) -> Vec<RecordedRun> {
        self.seen.lock().expect("lock").clone()
    }
}

impl Runner for FakeRunner {
    fn run(
        &self,
        command: &Invocation,
        stdin: &str,
        _timeout: Duration,
    ) -> Result<ProcessOutput, RunError> {
        self.seen.lock().expect("lock").push(RecordedRun {
            command: command.clone(),
            stdin: stdin.to_owned(),
        });
        self.outputs
            .lock()
            .expect("lock")
            .pop_front()
            .unwrap_or(Err(RunError::NotFound("no recorded output left".into())))
    }
}

/// A [`Provider`] that returns scripted replies, for the crates that consume the trait.
pub struct FakeProvider {
    kind: ProviderKind,
    availability: Mutex<Availability>,
    replies: Mutex<VecDeque<Result<Reply, ProviderError>>>,
    seen: Mutex<Vec<Request>>,
}

impl FakeProvider {
    pub fn new(kind: ProviderKind) -> FakeProvider {
        FakeProvider {
            kind,
            availability: Mutex::new(Availability::Ready),
            replies: Mutex::new(VecDeque::new()),
            seen: Mutex::new(Vec::new()),
        }
    }

    pub fn set_availability(&self, availability: Availability) {
        *self.availability.lock().expect("lock") = availability;
    }

    pub fn push(&self, reply: Result<Reply, ProviderError>) {
        self.replies.lock().expect("lock").push_back(reply);
    }

    /// A reply with the text, the model and the counts given.
    pub fn reply(text: &str, model: &str, input: u64, output: u64) -> Reply {
        Reply {
            text: text.to_owned(),
            model: model.to_owned(),
            usage: Usage {
                input_tokens: Some(input),
                output_tokens: Some(output),
                cache_read_tokens: None,
                cache_write_tokens: None,
            },
            request_ms: 1,
            total_duration_ns: None,
            cost_usd: None,
            truncated: false,
        }
    }

    pub fn requests(&self) -> Vec<Request> {
        self.seen.lock().expect("lock").clone()
    }
}

impl Provider for FakeProvider {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn availability(&self, _model: &str) -> Availability {
        self.availability.lock().expect("lock").clone()
    }

    fn warm(&self, _model: &str, _keep_alive: Option<i64>) -> Result<(), ProviderError> {
        Ok(())
    }

    fn ask(&self, request: &Request) -> Result<Reply, ProviderError> {
        self.seen.lock().expect("lock").push(request.clone());
        self.replies
            .lock()
            .expect("lock")
            .pop_front()
            .unwrap_or(Err(ProviderError::Unavailable {
                reason: "no scripted reply left".to_owned(),
            }))
    }
}
