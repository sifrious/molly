use super::*;

const HOST: &str = "Host: 127.0.0.1:8790\r\n";

fn get(path: &str, head_only: bool) -> Option<Result<Request, Refusal>> {
    Some(Ok(Request {
        method: if head_only { "HEAD" } else { "GET" }.to_owned(),
        path: path.to_owned(),
        head_only,
        content_length: 0,
        body: Vec::new(),
    }))
}

fn refused(status: &'static str, text: &'static str) -> Option<Result<Request, Refusal>> {
    Some(Err(Refusal { status, text }))
}

fn too_large() -> Option<Result<Request, Refusal>> {
    refused(
        "431 Request Header Fields Too Large",
        "request header too large\n",
    )
}

/// A request for `/` with this many header lines, `HOST` is the first.
fn with_lines(count: usize) -> String {
    format!(
        "GET / HTTP/1.1\r\n{HOST}{}\r\n",
        "X-A: b\r\n".repeat(count - 1)
    )
}

/// A request for `/` whose second header line has this many bytes, with its end.
fn with_line_of(bytes: usize) -> String {
    let value = "a".repeat(bytes - "X: \r\n".len());
    format!("GET / HTTP/1.1\r\n{HOST}X: {value}\r\n\r\n")
}

/// A request for `/` of this many bytes. No line is over its own limit.
fn of_length(bytes: usize) -> String {
    let start = format!("GET / HTTP/1.1\r\n{HOST}");
    let rest = bytes - start.len() - "\r\n".len();
    let line = |bytes: usize| format!("X: {}\r\n", "a".repeat(bytes - "X: \r\n".len()));
    let lines = line(1000).repeat(rest / 1000 - 1) + &line(1000 + rest % 1000);
    let text = format!("{start}{lines}\r\n");
    assert_eq!(text.len(), bytes);
    text
}

#[test]
fn a_request_is_its_path_and_whether_only_the_head_is_wanted() {
    for (text, expected) in [
        (format!("GET / HTTP/1.1\r\n{HOST}\r\n"), get("/", false)),
        (format!("HEAD / HTTP/1.1\r\n{HOST}\r\n"), get("/", true)),
        (
            "GET /runs/a HTTP/1.1\nHost: localhost\n\n".into(),
            get("/runs/a", false),
        ),
        (
            format!("GET /runs/a?x=/b#c HTTP/1.1\r\n{HOST}\r\n"),
            get("/runs/a", false),
        ),
        (format!("GET /#top HTTP/1.1\r\n{HOST}\r\n"), get("/", false)),
        (
            "GET / HTTP/1.1\r\nAccept: */*\r\nhOST:[::1]:8790 \r\nX: Host: evil.example\r\n\r\n"
                .into(),
            get("/", false),
        ),
        (format!("GET\r\n{HOST}\r\n"), get("", false)),
        (
            format!("GET http://localhost/ HTTP/1.1\r\n{HOST}\r\n"),
            get("http://localhost/", false),
        ),
        (
            format!("GET / HTTP/1.1\r\n{HOST}\r\nwhat comes after the empty line"),
            get("/", false),
        ),
    ] {
        assert_eq!(parse(text.as_bytes()), expected, "{text:?}");
    }
}

#[test]
fn every_other_request_is_refused_with_the_reason() {
    let read_only = refused("405 Method Not Allowed", "read-only\n");
    let duplicate = refused("400 Bad Request", "duplicate host\n");
    let foreign = refused("403 Forbidden", "loopback hosts only\n");
    for (text, expected) in [
        (format!("POST / HTTP/1.1\r\n{HOST}\r\n"), &read_only),
        (format!("get / HTTP/1.1\r\n{HOST}\r\n"), &read_only),
        (format!("\r\nGET / HTTP/1.1\r\n{HOST}\r\n"), &read_only),
        ("\r\n".into(), &read_only),
        (
            format!("POST / HTTP/1.1\r\n{HOST}Host: evil.example\r\n\r\n"),
            &read_only,
        ),
        (
            "POST / HTTP/1.1\r\nHost: evil.example\r\n\r\n".into(),
            &read_only,
        ),
        (format!("GET / HTTP/1.1\r\n{HOST}{HOST}\r\n"), &duplicate),
        (
            "HEAD / HTTP/1.1\r\nHost: evil.example\r\nhost: localhost\r\n\r\n".into(),
            &duplicate,
        ),
        (
            "GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n".into(),
            &foreign,
        ),
        ("GET / HTTP/1.1\r\nHost:\r\n\r\n".into(), &foreign),
        (
            "GET / HTTP/1.1\r\nHost : localhost\r\n\r\n".into(),
            &foreign,
        ),
        ("GET / HTTP/1.1\r\n\r\n".into(), &foreign),
    ] {
        assert_eq!(&parse(text.as_bytes()), expected, "{text:?}");
    }
    let mut bytes = format!("GET / HTTP/1.1\r\n{HOST}X: ").into_bytes();
    bytes.extend(b"\xff\r\n\r\n");
    assert_eq!(
        parse(&bytes),
        refused("400 Bad Request", "the request is not text\n")
    );
}

/// The limits count what a client sent, with the ends of the lines.
#[test]
fn a_request_over_a_limit_is_refused() {
    let long_path = |bytes: usize| {
        let path = "a".repeat(bytes - "GET / HTTP/1.1\r\n".len());
        format!("GET /{path} HTTP/1.1\r\n{HOST}\r\n")
    };
    assert!(matches!(parse(long_path(2048).as_bytes()), Some(Ok(_))));
    assert_eq!(parse(long_path(2049).as_bytes()), too_large());
    assert_eq!(parse(with_line_of(2048).as_bytes()), get("/", false));
    assert_eq!(parse(with_line_of(2049).as_bytes()), too_large());
    assert_eq!(parse(with_lines(100).as_bytes()), get("/", false));
    assert_eq!(parse(with_lines(101).as_bytes()), too_large());
    assert_eq!(parse(of_length(16 * 1024).as_bytes()), get("/", false));
    assert_eq!(parse(of_length(16 * 1024 + 1).as_bytes()), too_large());
}

/// A client that never ends a line is refused when the line is too long, not when the time is over.
#[test]
fn a_line_without_an_end_is_refused_at_its_limit() {
    assert_eq!(parse(&[b'a'; 2048]), None);
    assert_eq!(parse(&[b'a'; 2049]), too_large());
}

/// The bytes of a request come in pieces. Before the empty line has come, nothing is known. After
/// that, nothing changes any more.
#[test]
fn a_request_cut_at_any_place_waits_for_the_rest() {
    for text in [
        format!("GET /runs/a HTTP/1.1\r\n{HOST}\r\n"),
        "GET /runs/a HTTP/1.1\nHost: localhost\n\n".to_owned(),
        format!("POST / HTTP/1.1\r\n{HOST}{HOST}\r\n"),
        with_lines(100),
        with_line_of(2048),
        of_length(16 * 1024),
    ] {
        let whole = parse(text.as_bytes());
        assert!(whole.is_some(), "{text:?}");
        for cut in 0..text.len() {
            let start = &text.as_bytes()[..cut];
            assert_eq!(parse(start), None, "{cut} bytes of {text:?}");
        }
        let more = format!("{text}GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n");
        assert_eq!(parse(more.as_bytes()), whole, "{text:?}");
    }
}

/// A browser sends the host that is in its address bar. A page of another site that points a
/// name of its own to this machine sends that name.
#[test]
fn only_a_loopback_host_is_accepted() {
    for host in [
        "127.0.0.1",
        "127.0.0.1:8765",
        "localhost",
        "LocalHost:8765",
        "[::1]:8765",
        "[::1]",
    ] {
        assert!(host_is_loopback(host), "{host}");
    }
    for host in [
        "",
        "evil.example:8765",
        "localhost.evil.example",
        "192.168.1.2:8765",
        "0.0.0.0",
        "[::2]:8765",
        "[evil.example]",
    ] {
        assert!(!host_is_loopback(host), "{host}");
    }
}

#[test]
fn api_mutations_require_exact_same_origin_and_block_missing_or_cross_port_origins() {
    let body = r#"{"name":"Test"}"#;
    let raw = format!(
        "POST /api/loop/steps HTTP/1.1\r\n{HOST}Origin: http://127.0.0.1:8790\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let parsed = parse(raw.as_bytes()).expect("complete").expect("ok");
    assert_eq!(parsed.method, "POST");
    assert_eq!(parsed.path, "/api/loop/steps");
    assert_eq!(parsed.body, body.as_bytes());

    let ipv6_same = format!(
        "POST /api/loop/steps HTTP/1.1\r\nHost: [::1]:8790\r\nOrigin: http://[::1]:8790\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert!(matches!(parse(ipv6_same.as_bytes()), Some(Ok(_))));

    let same_origin_err = refused("403 Forbidden", "same-origin required\n");

    let missing_origin = format!(
        "POST /api/loop/steps HTTP/1.1\r\n{HOST}Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert_eq!(parse(missing_origin.as_bytes()), same_origin_err);

    let null_origin = format!(
        "POST /api/loop/steps HTTP/1.1\r\n{HOST}Origin: null\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert_eq!(parse(null_origin.as_bytes()), same_origin_err);

    let other_port = format!(
        "POST /api/loop/steps HTTP/1.1\r\n{HOST}Origin: http://127.0.0.1:3000\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert_eq!(parse(other_port.as_bytes()), same_origin_err);

    let other_loopback_host = format!(
        "POST /api/loop/steps HTTP/1.1\r\n{HOST}Origin: http://localhost:8790\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert_eq!(parse(other_loopback_host.as_bytes()), same_origin_err);

    let foreign = format!(
        "POST /api/loop/steps HTTP/1.1\r\n{HOST}Origin: https://evil.example\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert_eq!(parse(foreign.as_bytes()), same_origin_err);

    let non_api = format!("POST /runs/demo HTTP/1.1\r\n{HOST}\r\n");
    assert_eq!(
        parse(non_api.as_bytes()),
        refused("405 Method Not Allowed", "read-only\n")
    );
}
