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
    assert_eq!(escape("<script>\"&'"), "&lt;script&gt;&quot;&amp;&#39;");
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
            "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {length}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}"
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
