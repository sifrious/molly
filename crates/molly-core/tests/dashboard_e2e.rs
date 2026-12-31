//! `molly-core run --demo`, `show` and the read-only `serve` dashboard (MME-9527, first
//! slice) against a real run on the Milestone 1 fixture. Only the model is fake.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

/// An exact edit that applies and is wrong: `add` multiplies.
const WRONG: &str = "{\"edits\": [{\"path\": \"src/lib.rs\", \"find\": \"pub fn add(a: i64, b: i64) -> i64 {\\n    a - b\", \"replace\": \"pub fn add(a: i64, b: i64) -> i64 {\\n    a * b\"}]}\n";
/// The fix as the exact edit that a task asks for by default: `add` adds.
const FIXED: &str = "{\"edits\": [{\"path\": \"src/lib.rs\", \"find\": \"pub fn add(a: i64, b: i64) -> i64 {\\n    a - b\", \"replace\": \"pub fn add(a: i64, b: i64) -> i64 {\\n    a + b\"}]}\n";

/// A warm-up request is an empty prompt that asks for one token.
fn is_warmup(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|value| value["prompt"] == "" && value["options"]["num_predict"] == 1)
}

fn fake_ollama(replies: Vec<String>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    std::thread::spawn(move || {
        let mut index = 0;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut length = 0usize;
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            // A scripted model gives no list of models, so the run does not check it.
            if head.starts_with("GET /api/tags ") {
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            }
            if is_warmup(&body) {
                let payload = json!({"response": "", "done": true}).to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                continue;
            }
            let text = format!("```json\n{}```\n", replies[index.min(replies.len() - 1)]);
            index += 1;
            let payload = json!({"response": text, "prompt_eval_count": 100, "eval_count": 10, "total_duration": 1_000_000, "done": true}).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
        }
    });
    url
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1")
}

fn root(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    std::env::temp_dir().join(format!("molly-dash-{label}-{}-{nanos}", std::process::id()))
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn get(address: &str, method: &str, path: &str, host: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).expect("connect");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .expect("write");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read");
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = response
        .split_once("\r\n\r\n")
        .map_or(String::new(), |(_, body)| body.to_owned());
    (status, body)
}

fn assert_clean(text: &str, root: &Path) {
    let temp = std::env::temp_dir();
    for leak in [
        root.to_string_lossy().into_owned(),
        temp.to_string_lossy().trim_end_matches('/').to_owned(),
        "/var/folders".to_owned(),
        "/Users/".to_owned(),
        "/home/".to_owned(),
    ] {
        assert!(!text.contains(&leak), "leaked {leak:?}");
    }
    if let Some(home) = std::env::var_os("HOME") {
        assert!(!text.contains(&*home.to_string_lossy()), "leaked HOME");
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dest");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("ty").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

fn get_raw(address: &str, request: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).expect("connect");
    stream.write_all(request.as_bytes()).expect("write");
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = response
        .split_once("\r\n\r\n")
        .map_or(String::new(), |(_, body)| body.to_owned());
    (status, body)
}

#[test]
fn a_fresh_loop_shows_every_stage_in_the_terminal_and_the_dashboard() {
    let root = root("loop");
    let state = root.join("state");
    let evidence = root.join("evidence");
    // It exists, so the task is bound to the state root of this test, in this home only.
    let home = root.join("molly-home");
    std::fs::create_dir_all(&home).expect("Molly home");
    let model = fake_ollama(vec![WRONG.to_owned(), FIXED.to_owned()]);

    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .env("MOLLY_HOME", root.join("molly-home")) // ledger of this test only, not ~/.molly
        .args(["run", "--demo", "--run-id", "dash-demo-1", "--task"])
        .arg(fixtures().join("task.json"))
        .arg("--workflow")
        .arg(fixtures().join("workflow.yaml"))
        .arg("--evidence")
        .arg(&evidence)
        .arg("--state")
        .arg(&state)
        .args(["--ollama", &model])
        .env("MOLLY_HOME", &home)
        .output()
        .expect("molly-core run");
    let demo = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{demo}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for line in [
        "Molly run dash-demo-1  PASS",
        "1 Task       Fix add so it returns the sum",
        "2 Retrieval",
        "3 Model      attempt 1 implement",
        "3 Model      attempt 2 repair",
        "4 Patch      attempt 2: src/lib.rs",
        "5 Verifier   FAIL",
        "5 Verifier   PASS · protected tests confirmed: add_returns_the_sum, sub_returns_the_difference",
        "http://127.0.0.1:8790/runs/dash-demo-1",
    ] {
        assert!(demo.contains(line), "missing {line:?} in\n{demo}");
    }

    let shown = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["show", "dash-demo-1", "--state"])
        .arg(&state)
        .arg("--evidence")
        .arg(&evidence)
        .env("MOLLY_HOME", &home)
        .output()
        .expect("show");
    assert!(shown.status.success());
    assert!(String::from_utf8_lossy(&shown.stdout).contains("5 Verifier   PASS"));

    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["serve", "--port", "0", "--state"])
        .arg(&state)
        .arg("--evidence")
        .arg(&evidence)
        .env("MOLLY_HOME", &home)
        .stdout(Stdio::piped())
        .spawn()
        .expect("serve");
    let mut first = String::new();
    BufReader::new(child.stdout.take().expect("stdout"))
        .read_line(&mut first)
        .expect("banner");
    let _server = Server(child);
    let address = first
        .trim()
        .strip_prefix("Serving Molly Control Room at http://")
        .and_then(|rest| rest.strip_suffix('/'))
        .expect("banner names the address")
        .to_owned();
    assert!(address.starts_with("127.0.0.1:"), "{address}");

    let (status, index) = get(&address, "GET", "/", &address);
    assert_eq!(status, 200);
    assert!(
        index.contains("dash-demo-1") && index.contains("PASS"),
        "{index}"
    );

    let (status, page) = get(&address, "GET", "/runs/dash-demo-1", &address);
    assert_eq!(status, 200);
    for part in [
        "1</span>Task",
        "2</span>Retrieval",
        "3</span>Model attempts",
        "4</span>Patch",
        "5</span>Independent verdict",
        "Checkpoint timeline",
        "verification.verdict",
        "add_returns_the_sum",
    ] {
        assert!(page.contains(part), "missing {part:?}");
    }
    assert_clean(&page, &root);

    let (status, api) = get(&address, "GET", "/api/runs/dash-demo-1", &address);
    assert_eq!(status, 200);
    let view: Value = serde_json::from_str(&api).expect("json");
    assert_eq!(view["result"]["verdict"], "PASS");
    assert_eq!(
        view["stages"]["model"]["attempts"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(view["stages"]["patch_and_verdict"][0]["outcome"], "FAIL");
    assert_eq!(view["stages"]["patch_and_verdict"][1]["outcome"], "PASS");
    assert_clean(&api, &root);

    for (path, shown) in [
        ("/runs/dash-demo-1/", &page),
        ("/api/runs/dash-demo-1/", &api),
    ] {
        let (status, body) = get(&address, "GET", path, &address);
        assert_eq!(status, 200, "{path}");
        assert!(&body == shown, "{path} shows something else");
    }

    if let Ok(lease) = std::fs::read_to_string(state.join("dash-demo-1/lease.json")) {
        let lease: Value = serde_json::from_str(&lease).expect("lease");
        if let Some(token) = lease["token"].as_str() {
            assert!(
                !page.contains(token) && !api.contains(token),
                "the lease token leaked"
            );
        }
    }

    assert_eq!(get(&address, "POST", "/runs/dash-demo-1", &address).0, 405);
    assert_eq!(get(&address, "GET", "/", "evil.example").0, 403);
    assert_eq!(get(&address, "GET", "/runs/..%2f..%2fetc", &address).0, 404);
    assert_eq!(
        get(&address, "GET", "/runs/../../etc/passwd", &address).0,
        404
    );

    let refused = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["serve", "--addr", "0.0.0.0", "--port", "0"])
        .env("MOLLY_HOME", &home)
        .output()
        .expect("serve");
    assert_eq!(
        refused.status.code(),
        Some(2),
        "a non-loopback bind must be refused"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_index_page_scrubs_a_real_run_title_that_holds_a_home_path() {
    let root = root("index-scrub");
    let state = root.join("state");
    let evidence = root.join("evidence");
    // It exists, so the task is bound to the state root of this test, in this home only.
    let molly_home = root.join("molly-home");
    std::fs::create_dir_all(&molly_home).expect("Molly home");
    let fixture = root.join("fixture");
    copy_tree(&fixtures(), &fixture);
    let home = std::env::var("HOME").expect("HOME");
    let title = format!("Fix add in {home}/work/private-project");
    let task_path = fixture.join("task.json");
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&task_path).expect("task")).expect("json");
    task["title"] = json!(title);
    std::fs::write(&task_path, serde_json::to_vec_pretty(&task).expect("write")).expect("save");

    let model = fake_ollama(vec![FIXED.to_owned()]);
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .env("MOLLY_HOME", root.join("molly-home")) // ledger of this test only, not ~/.molly
        .args(["run", "--run-id", "repro-1", "--task"])
        .arg(&task_path)
        .arg("--workflow")
        .arg(fixture.join("workflow.yaml"))
        .arg("--evidence")
        .arg(&evidence)
        .arg("--state")
        .arg(&state)
        .args(["--ollama", &model])
        .env("MOLLY_HOME", &molly_home)
        .output()
        .expect("molly-core run");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["serve", "--port", "0", "--state"])
        .arg(&state)
        .arg("--evidence")
        .arg(&evidence)
        .env("MOLLY_HOME", &molly_home)
        .stdout(Stdio::piped())
        .spawn()
        .expect("serve");
    let mut first = String::new();
    BufReader::new(child.stdout.take().expect("stdout"))
        .read_line(&mut first)
        .expect("banner");
    let _server = Server(child);
    let address = first
        .trim()
        .strip_prefix("Serving Molly Control Room at http://")
        .and_then(|rest| rest.strip_suffix('/'))
        .expect("banner names the address")
        .to_owned();

    let (status, index) = get(&address, "GET", "/", &address);
    assert_eq!(status, 200);
    assert!(index.contains("repro-1"), "{index}");
    assert_clean(&index, &root);
    assert!(!index.contains(&home), "the index leaked HOME in\n{index}");
    assert!(
        index.contains("&lt;home&gt;/work/private-project"),
        "expected the scrubbed title in\n{index}"
    );

    let (status, api) = get(&address, "GET", "/api/runs", &address);
    assert_eq!(status, 200);
    assert_clean(&api, &root);
    assert!(api.contains("<home>/work/private-project"), "{api}");

    let (status, page) = get(&address, "GET", "/runs/repro-1", &address);
    assert_eq!(status, 200);
    assert_clean(&page, &root);

    let (status, _) = get_raw(
        &address,
        &format!(
            "GET / HTTP/1.1\r\nHost: {address}\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(status, 400, "duplicate Host must be refused");

    let long = format!(
        "GET /{} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n",
        "a".repeat(3000)
    );
    let (status, body) = get_raw(&address, &long);
    assert!(
        status == 0 || status >= 400,
        "an over-long request line must not be served as 200 ({status}) {body}"
    );

    let _ = std::fs::remove_dir_all(&root);
}
