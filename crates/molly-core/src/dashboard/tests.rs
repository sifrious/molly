use std::sync::mpsc;

use super::*;

#[test]
fn only_loopback_addresses_are_accepted() {
    assert!(loopback("127.0.0.1").is_some());
    assert!(loopback("::1").is_some());
    assert!(loopback("0.0.0.0").is_none());
    assert!(loopback("192.168.1.2").is_none());
}

#[test]
fn html_is_escaped() {
    assert_eq!(
        ui::escape_html("<script>\"&'"),
        "&lt;script&gt;&quot;&amp;&#39;"
    );
}

#[test]
fn unknown_local_paths_are_scrubbed() {
    let scrub = Scrubber::new(&Sources {
        state: PathBuf::from("/nonexistent-state"),
        evidence: PathBuf::from("/nonexistent-evidence"),
    });
    let text = scrub.text("at /Users/someone/x/y.rs and /var/folders/ab/cd/T/z (fine)");
    assert!(!text.contains("/Users/"), "{text}");
    assert!(!text.contains("/var/folders/"), "{text}");
    assert!(
        scrub
            .text("/nonexistent-state/run-1")
            .starts_with("<state>")
    );
}

/// Longer than any of these tests needs, also on a busy machine. A client that would wait
/// forever gives up after it.
const PATIENCE: Duration = Duration::from_secs(60);

/// The address of eight threads that give every connection to `handler`, until the tests end.
fn answering(handler: impl Fn(TcpStream) + Send + Sync + 'static) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    std::thread::spawn(move || answer_all(&listener, handler));
    address
}

/// The dashboard without any run, with this deadline for its clients.
fn dashboard(deadline: Duration) -> SocketAddr {
    let nowhere = Sources {
        state: PathBuf::from("/nonexistent-state"),
        evidence: PathBuf::from("/nonexistent-evidence"),
    };
    answering(move |stream| handle(stream, deadline, |path| answer(path, &nowhere)))
}

fn connect(address: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(address).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    stream
}

/// Everything that comes until the connection is closed.
fn rest(mut stream: TcpStream) -> String {
    let mut text = String::new();
    stream.read_to_string(&mut text).expect("an answer");
    text
}

fn ask(address: SocketAddr, request: &str) -> String {
    let mut stream = connect(address);
    stream.write_all(request.as_bytes()).expect("write");
    rest(stream)
}

#[test]
fn the_length_of_an_answer_is_in_bytes() {
    let answer = Answer {
        status: "200 OK",
        kind: HTML,
        body: "\u{e9}\u{2026}".to_owned(),
    };
    let header = answer.header();
    assert!(header.contains("\r\nContent-Length: 5\r\n"), "{header}");
}

#[test]
fn an_answer_has_its_length_and_the_headers_that_keep_it_here() {
    let address = dashboard(PATIENCE);
    let expected = |status: &str, length: usize, body: &str| {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {length}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; img-src 'self' data:\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}"
        )
    };
    for (line, host, answer) in [
        ("GET /healthz", "localhost", expected("200 OK", 3, "ok\n")),
        ("HEAD /healthz", "localhost", expected("200 OK", 3, "")),
        (
            "GET /x",
            "localhost",
            expected("404 Not Found", 10, "not found\n"),
        ),
        ("HEAD /x", "localhost", expected("404 Not Found", 10, "")),
        (
            "GET /runs/x",
            "localhost",
            expected("404 Not Found", 12, "no such run\n"),
        ),
        (
            "POST /healthz",
            "localhost",
            expected("405 Method Not Allowed", 10, "read-only\n"),
        ),
        (
            "HEAD /healthz",
            "evil.example",
            expected("403 Forbidden", 20, "loopback hosts only\n"),
        ),
    ] {
        let request = format!("{line} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        assert_eq!(ask(address, &request), answer, "{line} {host}");
    }
}

/// Eight clients that send nothing hold all threads. The ninth waits until their time is over,
/// and then gets its answer.
#[test]
fn idle_clients_are_closed_at_the_deadline_and_the_next_one_is_answered() {
    let deadline = Duration::from_secs(1);
    let address = dashboard(deadline);
    let started = Instant::now();
    let idle: Vec<TcpStream> = (0..8).map(|_| connect(address)).collect();
    let answer = ask(address, "GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(answer.ends_with("ok\n"), "{answer}");
    let waited = started.elapsed();
    assert!(waited >= deadline, "more than eight at once: {waited:?}");
    for stream in idle {
        assert_eq!(rest(stream), "");
    }
}

/// Eight are answered at the same time: seven that send nothing leave a thread for the next.
#[test]
fn seven_idle_clients_do_not_keep_the_next_one_waiting() {
    let address = dashboard(PATIENCE);
    let idle: Vec<TcpStream> = (0..7).map(|_| connect(address)).collect();
    let started = Instant::now();
    let answer = ask(address, "GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(answer.ends_with("ok\n"), "{answer}");
    assert!(started.elapsed() < PATIENCE);
    drop(idle);
}

/// Nothing more can come, so the thread does not wait for the deadline.
#[test]
fn a_client_that_stops_in_the_middle_is_let_go_at_once() {
    let address = dashboard(PATIENCE);
    let started = Instant::now();
    let mut stream = connect(address);
    stream.write_all(b"GET / HT").expect("write");
    stream
        .shutdown(std::net::Shutdown::Write)
        .expect("shutdown");
    assert_eq!(rest(stream), "");
    assert!(started.elapsed() < PATIENCE);
}

/// The deadline is for the whole request. What has come does not give a client more time.
#[test]
fn a_client_that_sends_a_little_at_a_time_is_closed_at_the_deadline() {
    let deadline = Duration::from_millis(500);
    let address = dashboard(deadline);
    for (start, piece) in [
        ("", "G"),
        ("GET / HTTP/1.1\r\nHost: localhost\r\nX: ", "a"),
        ("GET / HTTP/1.1\r\nHost: localhost\r\n", "X: a\r\n"),
    ] {
        let started = Instant::now();
        let mut stream = TcpStream::connect(address).expect("connect");
        stream.write_all(start.as_bytes()).expect("write");
        let pause = Some(Duration::from_millis(100));
        stream.set_read_timeout(pause).expect("timeout");
        // Fewer pieces than any limit on the size of a request.
        let closed = (0..90).any(|_| {
            let open = |error: &std::io::Error| {
                matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                )
            };
            stream.write_all(piece.as_bytes()).is_err()
                || !stream.read(&mut [0; 1]).is_err_and(|error| open(&error))
        });
        assert!(closed, "{piece:?} every 0.1 s held the connection");
        assert!(started.elapsed() >= deadline, "{piece:?}");
    }
}

/// A client that takes nothing of a long answer, or a little at a time, does not hold a thread
/// for longer than the deadline.
#[test]
fn a_client_that_does_not_take_its_answer_is_left_at_the_deadline() {
    let deadline = Duration::from_millis(500);
    let long = vec![b'x'; 64 * 1024 * 1024];
    for piece in [0, 1024 * 1024] {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let mut client = connect(listener.local_addr().expect("address"));
        let (mut stream, _) = listener.accept().expect("accept");
        let (done, is_done) = mpsc::channel();
        let long = &long;
        // The client moves in, so that a failure closes it and lets the thread go.
        std::thread::scope(move |scope| {
            scope.spawn(move || {
                let started = Instant::now();
                let written = write_until(&mut stream, long, started + deadline);
                done.send((written, started.elapsed())).expect("send");
            });
            let mut taken = vec![0; piece];
            let (written, waited) = (0..300)
                .find_map(|_| {
                    let _ = client.read(&mut taken);
                    is_done.recv_timeout(Duration::from_millis(100)).ok()
                })
                .unwrap_or_else(|| panic!("{piece} bytes every 0.1 s hold the thread"));
            assert_eq!(written, None);
            assert!(waited >= deadline, "{waited:?}");
        });
    }
}

/// The time to take an answer begins when it is made, however long that took.
#[test]
fn a_page_that_takes_longer_than_the_deadline_is_sent_whole() {
    let deadline = Duration::from_millis(200);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let mut client = connect(listener.local_addr().expect("address"));
    // Sent before the connection is taken, so that no busy machine makes the request late.
    client
        .write_all(b"GET /long HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .expect("write");
    let (stream, _) = listener.accept().expect("accept");
    handle(stream, deadline, |path| {
        std::thread::sleep(2 * deadline);
        Answer {
            status: "200 OK",
            kind: TEXT,
            body: format!("the page of {path}"),
        }
    });
    let text = rest(client);
    assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text:?}");
    assert!(text.ends_with("\r\n\r\nthe page of /long"), "{text:?}");
}

#[test]
fn an_answer_is_written_whole() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let client = connect(listener.local_addr().expect("address"));
    let (mut stream, _) = listener.accept().expect("accept");
    let long: String = (0..600_000).map(|number| format!("{number}\n")).collect();
    let taking = std::thread::spawn(move || rest(client));
    assert_eq!(
        write_until(&mut stream, long.as_bytes(), Instant::now() + PATIENCE),
        Some(())
    );
    drop(stream);
    assert!(taking.join().expect("client") == long, "a part is missing");
}

/// A panic ends one connection. With eight threads, sixteen of them would leave nobody to
/// answer.
#[test]
fn a_panic_does_not_end_a_thread() {
    let address = answering(|mut stream| {
        let mut byte = [0];
        stream.read_exact(&mut byte).expect("a byte");
        assert!(byte != *b"p", "this panic belongs to a test");
        stream.write_all(b"answered").expect("write");
    });
    for _ in 0..16 {
        assert_eq!(ask(address, "p"), "");
    }
    assert_eq!(ask(address, "x"), "answered");
}

#[test]
fn ui_surfaces_and_interactive_apis_work_end_to_end() {
    let base = std::env::temp_dir().join(format!(
        "molly-ui-e2e-{}-{}",
        std::process::id(),
        molly_run::custom_steps::now_ms()
    ));
    let state = base.join("runs");
    let evidence = base.join("evidence");
    let ws = base.join("workspace");
    let knowledge = base.join("knowledge.sqlite");
    std::fs::create_dir_all(ws.join("src")).expect("ws");
    std::fs::write(
        ws.join("src/lib.rs"),
        "pub struct Widget { pub count: usize }\npub fn make_widget() -> Widget { Widget { count: 1 } }\n",
    )
    .expect("write rust file");

    let run_dir = state.join("demo-ui-1");
    std::fs::create_dir_all(&run_dir).expect("run_dir");
    std::fs::write(
        run_dir.join("task.json"),
        serde_json::to_vec(&json!({
            "id": "MME-9527",
            "title": "Fix widget counter",
            "description": "Ensure make_widget initializes count to 2",
            "repo": ws.display().to_string(),
            "symbols": ["make_widget"],
            "acceptance": ["make_widget returns count == 2"],
            "authorized_files": ["src/lib.rs"],
            "protected": ["tests/widget.rs"],
            "verification": [{"cmd": "cargo test"}]
        }))
        .expect("task"),
    )
    .expect("write task");
    {
        use molly_run::{command::Command, entry};
        let mut model_e = entry::result(
            &Command::ModelRequest {
                attempt: 1,
                stage: "implement".to_owned(),
                prompt_sha256: "abc123".to_owned(),
            },
            &json!({
                "prompt": "Task: Fix widget counter",
                "response": "pub fn make_widget() -> Widget { Widget { count: 2 } }",
                "prompt_tokens": 120,
                "completion_tokens": 42,
                "request_ms": 210
            }),
        );
        model_e["seq"] = json!(3);
        model_e["at_ms"] = json!(1100);
        model_e["epoch"] = json!(1);

        let mut verify_e = entry::result(
            &Command::Verify {
                attempt: 1,
                diff_sha256: "999".to_owned(),
            },
            &json!({
                "diff": "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-count: 1\n+count: 2\n",
                "verdict": {
                    "outcome": "PASS",
                    "blockers": [],
                    "checks": [{"check": "commands", "result": "pass", "detail": {"protected_tests_confirmed": ["tests/widget.rs"]}}],
                    "commands": [{"cmd": "cargo test", "exit_code": 0, "timed_out": false, "duration_ms": 180}]
                }
            }),
        );
        verify_e["seq"] = json!(4);
        verify_e["at_ms"] = json!(1400);
        verify_e["epoch"] = json!(1);

        let mut conclude_e = entry::result(
            &Command::Conclude,
            &json!({
                "verdict": "PASS",
                "attempts": 1,
                "failed_attempts": 0,
                "model_requests": 1,
                "prompt_tokens": 120,
                "completion_tokens": 42,
                "wall_ms": 600,
                "epoch": 1,
                "resumed": false
            }),
        );
        conclude_e["seq"] = json!(5);
        conclude_e["at_ms"] = json!(1600);
        conclude_e["epoch"] = json!(1);

        let lines = [
            json!({"phase": "started", "task_sha256": "abc", "workflow_sha256": "def"}),
            json!({"phase": "warmup", "request_ms": 45}),
            model_e,
            verify_e,
            conclude_e,
        ];
        let mut chain = String::new();
        let mut prev = String::new();
        for (idx, line) in lines.into_iter().enumerate() {
            let sealed = entry::seal(line, idx, 1, 1000 + (idx as u64) * 100, &prev);
            let text = sealed.to_string();
            prev = molly_verify::sha256_hex(text.as_bytes());
            chain.push_str(&text);
            chain.push('\n');
        }
        std::fs::write(run_dir.join("journal.jsonl"), chain).expect("write journal");
    }

    let mock_ollama = TcpListener::bind("127.0.0.1:0").expect("bind mock ollama");
    let mock_addr = mock_ollama.local_addr().expect("mock addr");
    std::thread::spawn(move || {
        for stream in mock_ollama.incoming().flatten().take(4) {
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(200)));
            let mut req_buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        req_buf.extend_from_slice(&chunk[..n]);
                        if let Some(hdr_end) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdrs = String::from_utf8_lossy(&req_buf[..hdr_end]);
                            let content_len = hdrs
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    if k.eq_ignore_ascii_case("content-length") {
                                        v.trim().parse::<usize>().ok()
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(0);
                            if req_buf.len() >= hdr_end + 4 + content_len {
                                break;
                            }
                        }
                    }
                }
            }
            let req_text = String::from_utf8_lossy(&req_buf);
            let body = if req_text.contains("/api/tags") {
                json!({"models": [{"name": "qwen3-vl:2b-instruct", "size": 1000}]}).to_string()
            } else {
                json!({"response": "Attempt 1 updated count from 1 to 2 and passed cargo test.", "prompt_eval_count": 88, "eval_count": 16}).to_string()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });

    let config = ServeConfig {
        sources: Sources {
            state: state.clone(),
            evidence,
        },
        knowledge: knowledge.clone(),
        workspace: ws.clone(),
        ollama_url: format!("http://{mock_addr}"),
    };

    let call = |method: &str, path: &str, body: Option<Value>| -> Answer {
        let bytes = body
            .map(|v| serde_json::to_vec(&v).expect("json"))
            .unwrap_or_default();
        let req = Request {
            method: method.to_owned(),
            path: path.to_owned(),
            head_only: false,
            content_length: bytes.len(),
            body: bytes,
        };
        answer_request(&req, &config)
    };

    // 1. Data Visualization Overview (/)
    let home = call("GET", "/", None);
    assert_eq!(home.status, "200 OK");
    assert!(home.body.contains("chart-verdicts"));
    assert!(home.body.contains("chart-tokens"));
    assert!(home.body.contains("demo-ui-1"));

    // 2. Agentic Loop Customization (/loop + CRUD + resolve)
    let loop_page = call("GET", "/loop", None);
    assert_eq!(loop_page.status, "200 OK");
    assert!(loop_page.body.contains("Agentic Loop Customization Studio"));

    let created = call(
        "POST",
        "/api/loop/steps",
        Some(json!({
            "name": "Enforce Widget invariants",
            "hook": "before_implement",
            "scope_kind": "subset",
            "scope_value": "src/**",
            "instructions": "Always keep Widget::count >= 2."
        })),
    );
    assert_eq!(created.status, "200 OK");
    let created_json: Value = serde_json::from_str(&created.body).expect("json");
    assert_eq!(created_json["ok"], true);
    let step_id = created_json["step"]["id"].as_str().expect("id").to_owned();

    let resolved = call(
        "POST",
        "/api/loop/resolve",
        Some(json!({
            "project": "molly",
            "task_id": "MME-9527",
            "files": ["src/lib.rs"],
            "is_repair": false
        })),
    );
    assert_eq!(resolved.status, "200 OK");
    let resolved_json: Value = serde_json::from_str(&resolved.body).expect("json");
    assert_eq!(resolved_json["matched"].as_array().map(Vec::len), Some(1));
    assert!(
        resolved_json["rendered"]
            .as_str()
            .unwrap_or("")
            .contains("Always keep Widget::count >= 2.")
    );

    // 3. Process Visualization & Conversation-Style Step I/O (/runs/<id> + /api/runs/<id>)
    let run_page = call("GET", "/runs/demo-ui-1", None);
    assert_eq!(run_page.status, "200 OK");
    assert!(run_page.body.contains("pipeline-svg"));
    assert!(run_page.body.contains("conversation-thread"));
    assert!(run_page.body.contains("ask-panel"));

    let run_api = call("GET", "/api/runs/demo-ui-1", None);
    let run_json: Value = serde_json::from_str(&run_api.body).expect("json");
    assert_eq!(
        run_json["stages"]["model"]["attempts"][0]["prompt"],
        "Task: Fix widget counter"
    );
    assert_eq!(
        run_json["stages"]["custom_steps"].as_array().map(Vec::len),
        Some(1)
    );

    // 4. Ask Local Model About Specific Step (/api/models + POST /api/runs/<id>/ask + GET /qa)
    let models = call("GET", "/api/models", None);
    let models_json: Value = serde_json::from_str(&models.body).expect("json");
    assert_eq!(models_json["status"], "online");

    let ask_res = call(
        "POST",
        "/api/runs/demo-ui-1/ask",
        Some(json!({
            "step_key": "attempt-1",
            "provider": "ollama",
            "model": "qwen3-vl:2b-instruct",
            "question": "What did attempt 1 change?"
        })),
    );
    assert_eq!(ask_res.status, "200 OK");
    let ask_json: Value = serde_json::from_str(&ask_res.body).expect("json");
    assert_eq!(ask_json["ok"], true);
    assert!(
        ask_json["turn"]["answer"]
            .as_str()
            .unwrap_or("")
            .contains("count from 1 to 2")
    );

    let qa_list = call("GET", "/api/runs/demo-ui-1/qa", None);
    let qa_json: Value = serde_json::from_str(&qa_list.body).expect("json");
    assert_eq!(qa_json["turns"].as_array().map(Vec::len), Some(1));

    // 5. Three-Graph Retrieval & Code Representation (/graph + index + overview + pack)
    let graph_page = call("GET", "/graph", None);
    assert_eq!(graph_page.status, "200 OK");
    assert!(graph_page.body.contains("Three-Graph Retrieval"));

    let idx = call(
        "POST",
        "/api/graph/index",
        Some(json!({
            "workspace_dir": ws.display().to_string(),
            "workspace_id": "widget-demo"
        })),
    );
    assert_eq!(idx.status, "200 OK");
    let idx_json: Value = serde_json::from_str(&idx.body).expect("json");
    assert_eq!(idx_json["ok"], true);
    assert!(idx_json["stats"]["files_indexed"].as_u64().unwrap_or(0) >= 1);

    let ov = call("GET", "/api/graph/overview", None);
    let ov_json: Value = serde_json::from_str(&ov.body).expect("json");
    assert_eq!(ov_json["exists"], true);
    assert!(!ov_json["nodes"].as_array().unwrap().is_empty());

    let pack = call(
        "POST",
        "/api/graph/pack",
        Some(json!({
            "workspace_id": "widget-demo",
            "mode": "ask",
            "concept": "make_widget",
            "explicit_targets": ["src/lib.rs"],
            "max_context_tokens": 4000
        })),
    );
    assert_eq!(pack.status, "200 OK");
    let pack_json: Value = serde_json::from_str(&pack.body).expect("json");
    assert_eq!(pack_json["ok"], true);
    assert!(pack_json["pack_sha256"].as_str().is_some());

    let del = call("DELETE", &format!("/api/loop/steps/{step_id}"), None);
    assert_eq!(del.status, "200 OK");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn dashboard_security_regressions_source_ask_and_indexing() {
    let base = std::env::temp_dir().join(format!(
        "molly-dashboard-sec-test-{}",
        molly_run::custom_steps::now_ms()
    ));
    let state = base.join("state");
    let evidence = base.join("evidence");
    let ws = base.join("workspace");
    let outside = base.join("outside");
    let knowledge = base.join("knowledge.sqlite");

    std::fs::create_dir_all(ws.join("src")).expect("ws src");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::create_dir_all(state.join("sec-run-1")).expect("run dir");
    std::fs::create_dir_all(&evidence).expect("evidence");

    // Write a normal Rust source file and a secret .env file inside workspace.
    std::fs::write(
        ws.join("src/lib.rs"),
        "pub fn hello() -> &'static str {\n    \"world\"\n}\n",
    )
    .expect("lib.rs");
    std::fs::write(ws.join(".env"), "APP_SECRET=super-secret-value-12345\n").expect(".env");

    // Minimal persisted run so /api/runs/sec-run-1/ask resolves the run.
    let journal = json!({
        "type": "run_started",
        "run_id": "sec-run-1",
        "task": {
            "id": "t-sec",
            "title": "Security regression test",
            "description": "Verify ask endpoint restrictions",
            "authorized_files": ["src/lib.rs"]
        },
        "ts_ms": 1_700_000_000_000u64
    });
    std::fs::write(
        state.join("sec-run-1/journal.jsonl"),
        format!("{journal}\n"),
    )
    .expect("journal");

    // Mock loopback OpenAI-compatible server that captures whether Authorization header was sent.
    let saw_auth = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saw_auth_bg = std::sync::Arc::clone(&saw_auth);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let mock_addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut req_buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        req_buf.extend_from_slice(&chunk[..n]);
                        if let Some(hdr_end) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdrs = String::from_utf8_lossy(&req_buf[..hdr_end]);
                            if hdrs
                                .lines()
                                .any(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                            {
                                saw_auth_bg.store(true, std::sync::atomic::Ordering::SeqCst);
                            }
                            let content_len = hdrs
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    if k.eq_ignore_ascii_case("content-length") {
                                        v.trim().parse::<usize>().ok()
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(0);
                            if req_buf.len() >= hdr_end + 4 + content_len {
                                break;
                            }
                        }
                    }
                }
            }
            let body = json!({
                "choices": [{"message": {"content": "Loopback OpenAI-compat reply"}}],
                "usage": {"prompt_tokens": 12, "completion_tokens": 6}
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    let config = ServeConfig {
        sources: Sources {
            state: state.clone(),
            evidence,
        },
        knowledge: knowledge.clone(),
        workspace: ws.clone(),
        ollama_url: format!("http://{mock_addr}"),
    };

    let call = |method: &str, path: &str, body: Option<Value>| -> Answer {
        let bytes = body
            .map(|v| serde_json::to_vec(&v).expect("json"))
            .unwrap_or_default();
        let req = Request {
            method: method.to_owned(),
            path: path.to_owned(),
            head_only: false,
            content_length: bytes.len(),
            body: bytes,
        };
        answer_request(&req, &config)
    };

    // --- Finding 3: Indexing rejects directories outside configured workspace ---
    let out_str = outside.display().to_string();
    for (ep, payload) in [
        (
            "/api/graph/index",
            json!({"workspace_dir": out_str, "workspace_id": "sec"}),
        ),
        (
            "/api/graph/index-work-graph",
            json!({"workspace_dir": out_str, "workspace_id": "sec"}),
        ),
        (
            "/api/graph/index-framework-docs",
            json!({"workspace_dir": out_str, "workspace_id": "sec"}),
        ),
        (
            "/api/graph/index-framework-docs",
            json!({"workspace_dir": ws.display().to_string(), "docs_dir": out_str, "workspace_id": "sec"}),
        ),
    ] {
        let res = call("POST", ep, Some(payload));
        assert_eq!(
            res.status, "400 Bad Request",
            "endpoint {ep} should refuse outside dir"
        );
        assert!(
            res.body.contains("outside the configured workspace"),
            "body: {}",
            res.body
        );
    }

    // Index the legitimate workspace so we have a real indexed node.
    let idx = call(
        "POST",
        "/api/graph/index",
        Some(json!({"workspace_id": "sec-ws"})),
    );
    assert_eq!(idx.status, "200 OK", "body: {}", idx.body);

    // --- Finding 1: node-source refuses arbitrary file_path, .env, unindexed nodes, stale rev/sha ---
    let env_try = call(
        "POST",
        "/api/graph/node-source",
        Some(json!({"file_path": ".env"})),
    );
    assert_eq!(env_try.status, "400 Bad Request");
    assert!(!env_try.body.contains("super-secret-value-12345"));

    let missing_node = call(
        "POST",
        "/api/graph/node-source",
        Some(json!({"node_id": "node:nonexistent"})),
    );
    assert_eq!(missing_node.status, "400 Bad Request");

    // Fetch overview to get the real indexed file node id, revision, and content_sha256.
    let ov = call("GET", "/api/graph/overview", None);
    let ov_json: Value = serde_json::from_str(&ov.body).expect("overview json");
    let file_node = ov_json["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|n| n["type"] == "file" && n["metadata"]["file_path"] == "src/lib.rs")
        .expect("indexed src/lib.rs node");
    let node_id = file_node["id"].as_str().expect("id");
    let node_rev = file_node["metadata"]["revision"].as_str().unwrap_or("");
    let node_sha = file_node["metadata"]["content_sha256"]
        .as_str()
        .expect("sha");

    // Stale revision rejected
    let stale_rev = call(
        "POST",
        "/api/graph/node-source",
        Some(json!({"node_id": node_id, "expected_revision": "stale-rev-0000"})),
    );
    assert_eq!(stale_rev.status, "400 Bad Request");

    // Mismatched sha256 rejected
    let bad_sha = call(
        "POST",
        "/api/graph/node-source",
        Some(json!({"node_id": node_id, "expected_sha256": "0000deadbeef"})),
    );
    assert_eq!(bad_sha.status, "400 Bad Request");

    // Valid indexed node succeeds and returns frozen_indexed_node metadata
    let ok_src = call(
        "POST",
        "/api/graph/node-source",
        Some(json!({
            "node_id": node_id,
            "expected_revision": node_rev,
            "expected_sha256": node_sha
        })),
    );
    assert_eq!(ok_src.status, "200 OK", "body: {}", ok_src.body);
    let ok_json: Value = serde_json::from_str(&ok_src.body).expect("src json");
    assert_eq!(ok_json["ok"], true);
    assert_eq!(ok_json["source_kind"], "frozen_indexed_node");
    assert_eq!(ok_json["content_sha256"], node_sha);
    assert!(
        ok_json["snippet"]
            .as_str()
            .unwrap_or("")
            .contains("pub fn hello()")
    );

    // --- Finding 2: Ask Model refuses unapproved api_key_env & unapproved destinations ---
    let bad_env = call(
        "POST",
        "/api/runs/sec-run-1/ask",
        Some(json!({
            "provider": "openai_compat",
            "model": "gpt-4o-mini",
            "endpoint": "https://api.openai.com/v1/chat/completions",
            "api_key_env": "AWS_SECRET_ACCESS_KEY",
            "question": "Leak env?"
        })),
    );
    assert_eq!(bad_env.status, "400 Bad Request");
    assert!(
        bad_env
            .body
            .contains("not an allowed configured model provider key")
    );

    let bad_dest = call(
        "POST",
        "/api/runs/sec-run-1/ask",
        Some(json!({
            "provider": "openai_compat",
            "model": "gpt-4o-mini",
            "endpoint": "https://evil.example/v1/chat/completions",
            "api_key_env": "OPENAI_API_KEY",
            "question": "Exfiltrate key?"
        })),
    );
    assert_eq!(bad_dest.status, "400 Bad Request");
    assert!(bad_dest.body.contains("not a configured destination"));

    let bad_ollama = call(
        "POST",
        "/api/runs/sec-run-1/ask",
        Some(json!({
            "provider": "ollama",
            "model": "qwen3-vl:2b-instruct",
            "endpoint": "https://evil.example",
            "question": "SSRF?"
        })),
    );
    assert_eq!(bad_ollama.status, "400 Bad Request");

    // Loopback OpenAI-compatible works without a key and sends NO Authorization header even if api_key_env is supplied.
    let loopback_ok = call(
        "POST",
        "/api/runs/sec-run-1/ask",
        Some(json!({
            "provider": "openai_compat",
            "model": "local-model",
            "endpoint": format!("http://{mock_addr}/v1/chat/completions"),
            "api_key_env": "PATH",
            "question": "Hello loopback"
        })),
    );
    assert_eq!(loopback_ok.status, "200 OK", "body: {}", loopback_ok.body);
    assert!(
        !saw_auth.load(std::sync::atomic::Ordering::SeqCst),
        "loopback must never receive Authorization header"
    );

    let _ = std::fs::remove_dir_all(&base);
}
