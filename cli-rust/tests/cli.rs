use std::{
    io::Write,
    net::{TcpListener, TcpStream},
    process::{Command, Output},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

mod support;
use support::read_request;

const SECRET: &str = "test-secret-never-print-1234";
const HEALTH: &str = r#"{"status":"ok","version":"0.5.0-alpha.1","engine":"rust"}"#;
const SESSIONS: &str = r#"{"sessions":[{"session_id":"local-1","id":"local-1","type":"local","user_visible":true}]}"#;

struct Fixture {
    base: String,
    handle: JoinHandle<Vec<String>>,
}

impl Fixture {
    fn new(responses: Vec<(u16, &'static str, String)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let handle = thread::spawn(move || {
            let mut requests = vec![];
            for (status, body, headers) in responses {
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut conn = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            if Instant::now() >= deadline { return requests; }
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(e) => panic!("{e}"),
                    }
                };
                let request = read_request(&mut conn);
                requests.push(request);
                write!(conn, "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}", body.len()).unwrap();
            }
            requests
        });
        Self { base, handle }
    }

    fn finish(self) -> Vec<String> { self.handle.join().unwrap() }
}

// On BSD/Darwin the accepted socket can inherit O_NONBLOCK from its
// listener. Force the same state on Linux and withhold part of a request
// until after the reader has started; SO_RCVTIMEO alone does not fix this.
#[test]
fn fixture_reads_fragmented_request_from_nonblocking_accepted_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (mut accepted, _) = listener.accept().unwrap();
    accepted.set_nonblocking(true).unwrap();

    // Withhold all bytes initially: the old fixture really receives
    // WouldBlock instead of a timeout or a malformed HTTP response.
    let mut byte = [0; 1];
    assert_eq!(accepted.peek(&mut byte).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    accepted.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let (start, wait) = std::sync::mpsc::sync_channel(0);
    let writer = thread::spawn(move || {
        wait.recv_timeout(Duration::from_secs(2)).unwrap();
        thread::sleep(Duration::from_millis(100));
        peer.write_all(b"GET /Health HTTP/1.1\r\nX-Access").unwrap();
        thread::sleep(Duration::from_millis(100));
        peer.write_all(b"-Key: fixture-key\r\n\r\n").unwrap();
    });
    start.send(()).unwrap();
    let request = read_request(&mut accepted);
    writer.join().unwrap();
    assert_eq!(accepted.read_timeout().unwrap(), Some(Duration::from_secs(2)));
    assert_eq!(accepted.write_timeout().unwrap(), Some(Duration::from_secs(2)));
    assert_eq!(request, "get /health http/1.1\r\nx-access-key: fixture-key\r\n");
}

fn invoke(base: &str, args: &[&str], key: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_winkterm-rust-cli"));
    command.env("WINKTERM_BASE_URL", base).env_remove("WINKTERM_ACCESS_KEY")
        .env("WINKTERM_AGENT_TOKEN", "legacy-canary").args(args);
    if let Some(key) = key { command.env("WINKTERM_ACCESS_KEY", key); }
    command.output().unwrap()
}

fn assert_no_secret(output: &Output) {
    for bytes in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains(SECRET));
        assert!(!text.contains("legacy-canary"));
    }
}

#[test]
fn health_uses_exact_public_endpoint_without_credentials() {
    let fixture = Fixture::new(vec![(200, HEALTH, String::new())]);
    let output = invoke(&fixture.base, &["health"], Some(SECRET));
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["engine"], "rust");
    assert_no_secret(&output);
    let requests = fixture.finish();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("get /health http/1.1\r\n"));
    assert!(!requests[0].contains("x-access-key"));
    assert!(!requests[0].contains("authorization"));
}

#[test]
fn sessions_require_rust_health_and_use_x_access_key() {
    let fixture = Fixture::new(vec![(200, HEALTH, String::new()), (200, SESSIONS, String::new())]);
    let output = invoke(&fixture.base, &["sessions", "list"], Some(SECRET));
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["sessions"][0]["id"], "local-1");
    assert_no_secret(&output);
    let requests = fixture.finish();
    assert_eq!(requests.len(), 2);
    assert!(!requests[0].contains("x-access-key"));
    assert!(requests[1].starts_with("get /api/sessions http/1.1\r\n"));
    assert!(requests[1].contains(&format!("x-access-key: {SECRET}\r\n")));
    assert!(!requests[1].contains("authorization"));
}

#[test]
fn no_legacy_fallback_or_token_on_non_rust_backend() {
    let fixture = Fixture::new(vec![(200, r#"{"status":"ok","version":"python"}"#, String::new())]);
    let output = invoke(&fixture.base, &["list"], Some(SECRET));
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_no_secret(&output);
    let requests = fixture.finish();
    assert_eq!(requests.len(), 1);
    assert!(!requests[0].contains("x-access-key"));
}

#[test]
fn rejects_redirect_without_contacting_target() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let location = format!("Location: http://{}/elsewhere\r\n", target.local_addr().unwrap());
    let fixture = Fixture::new(vec![(200, HEALTH, String::new()), (302, "", location)]);
    let output = invoke(&fixture.base, &["list"], Some(SECRET));
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_no_secret(&output);
    assert_eq!(fixture.finish().len(), 2);
    assert_eq!(target.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[test]
fn missing_key_and_unsafe_urls_fail_before_network() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let host = target.local_addr().unwrap();
    for base in [format!("http://{host}"), format!("http://user:pass@{host}"), format!("http://{host}/api"), format!("http://{host}?x=1"), format!("http://{host}#frag"), format!("http://127.1:{}",host.port()), "http://192.0.2.1:8000".into(), "file:///tmp".into()] {
        let output = invoke(&base, &["list"], if base == format!("http://{host}") {None} else {Some(SECRET)});
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert_no_secret(&output);
    }
    assert_eq!(target.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[test]
fn backend_error_body_is_never_printed() {
    let fixture = Fixture::new(vec![(200, HEALTH, String::new()), (403, SECRET, String::new())]);
    let output = invoke(&fixture.base, &["list"], Some(SECRET));
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_no_secret(&output);
    assert_eq!(fixture.finish().len(), 2);
}

#[test]
fn unsupported_commands_fail_without_accessing_network() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let output = invoke(&format!("http://{}", target.local_addr().unwrap()), &["exec", "foo", "bar"], Some(SECRET));
    assert!(!output.status.success());
    assert_no_secret(&output);
    assert_eq!(target.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[test]
fn successful_response_cannot_expose_a_reflected_key_or_extra_capability() {
    let reflected = r#"{"sessions":[{"session_id":"test-secret-never-print-1234","id":"test-secret-never-print-1234","type":"local","user_visible":true}]}"#;
    let fixture = Fixture::new(vec![(200, HEALTH, String::new()), (200, reflected, String::new())]);
    let output = invoke(&fixture.base, &["list"], Some(SECRET));
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_no_secret(&output);
    assert_eq!(fixture.finish().len(), 2);

    let extra = r#"{"sessions":[{"session_id":"safe-id","id":"safe-id","type":"ssh","user_visible":true,"attachment_capability":"test-secret-never-print-1234"}]}"#;
    let fixture = Fixture::new(vec![(200, HEALTH, String::new()), (200, extra, String::new())]);
    let output = invoke(&fixture.base, &["list"], Some(SECRET));
    assert!(output.status.success());
    assert_no_secret(&output);
    let actual = serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
    assert!(actual["sessions"][0].get("attachment_capability").is_none());
    assert_eq!(fixture.finish().len(), 2);
}

#[test]
fn proxy_environment_is_ignored_and_localhost_is_pinned() {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let fixture = Fixture::new(vec![(200, HEALTH, String::new())]);
    let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
    let output = Command::new(env!("CARGO_BIN_EXE_winkterm-rust-cli"))
        .env("WINKTERM_BASE_URL", fixture.base.replace("127.0.0.1", "localhost"))
        .env("WINKTERM_ACCESS_KEY", SECRET)
        .env("HTTP_PROXY", &proxy_url)
        .env("http_proxy", &proxy_url)
        .env("ALL_PROXY", &proxy_url)
        .env("all_proxy", &proxy_url)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .arg("health")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_no_secret(&output);
    assert_eq!(fixture.finish().len(), 1);
    assert_eq!(proxy.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}
