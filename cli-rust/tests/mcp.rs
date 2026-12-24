use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const SECRET: &str = "mcp-fixture-key-not-for-output";
const HEALTH: &str = r#"{"status":"ok","version":"0.5.0-alpha.1","engine":"rust"}"#;
const SESSIONS: &str = r#"{"sessions":[{"id":"tab-1","session_id":"tab-1","type":"local","user_visible":true}]}"#;
const VERSION: &str = "2025-11-25";

fn req(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

fn initialize(version: &str) -> Value {
    req(1, "initialize", json!({"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}))
}

fn ready() -> Vec<Value> {
    vec![initialize(VERSION), json!({"jsonrpc":"2.0","method":"notifications/initialized"})]
}

fn invoke_raw(base: &str, key: Option<&str>, lines: &[String]) -> Vec<Value> {
    let mut command=Command::new(env!("CARGO_BIN_EXE_winkterm-rust-cli"));
    command.arg("mcp").env("WINKTERM_BASE_URL",base)
        .env_remove("WINKTERM_ACCESS_KEY").env("WINKTERM_AGENT_TOKEN","legacy-canary")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(key)=key { command.env("WINKTERM_ACCESS_KEY",key); }
    let mut child=command.spawn().unwrap();
    let mut stdin=child.stdin.take().unwrap();
    for line in lines { writeln!(stdin,"{line}").unwrap(); }
    drop(stdin);
    let output=child.wait_with_output().unwrap();
    assert!(output.status.success(), "MCP process failed");
    let stdout=String::from_utf8(output.stdout).unwrap();
    let stderr=String::from_utf8(output.stderr).unwrap();
    assert!(!stdout.contains(SECRET));
    assert!(!stderr.contains(SECRET));
    assert!(!stdout.contains("legacy-canary"));
    assert!(!stderr.contains("legacy-canary"));
    assert!(stderr.is_empty(),"Unexpected MCP diagnostic");
    stdout.lines().map(|line|serde_json::from_str(line).expect("stdout must only contain JSON-RPC")).collect()
}

fn invoke(base: &str,key: Option<&str>,messages: Vec<Value>) -> Vec<Value> {
    invoke_raw(base,key,&messages.into_iter().map(|x|x.to_string()).collect::<Vec<_>>())
}

fn fixture(responses: Vec<(u16,&'static str)>) -> (String,thread::JoinHandle<Vec<String>>) {
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();
    let base=format!("http://{}",listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let handle=thread::spawn(move||{
        let mut requests=Vec::new();
        for (status,body) in responses {
            let deadline=Instant::now()+Duration::from_secs(3);
            let mut conn=loop {
                match listener.accept(){
                    Ok((s,_))=>break s,
                    Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>{
                        if Instant::now()>=deadline { return requests; }
                        thread::sleep(Duration::from_millis(5));
                    },
                    Err(e)=>panic!("{e}"),
                }
            };
            conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut request=String::new();
            let mut reader=BufReader::new(&mut conn);
            loop{
                let mut line=String::new();
                if reader.read_line(&mut line).unwrap()==0||line=="\r\n"{break;}
                request.push_str(&line);
            }
            requests.push(request.to_ascii_lowercase());
            write!(conn,"HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
        requests
    });
    (base,handle)
}

#[test]
fn handshake_and_read_only_tool_list_no_network() {
    let server=TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let mut messages=ready();
    messages.push(req(2,"tools/list",json!({})));
    messages.push(req(3,"ping",json!({})));
    let replies=invoke(&format!("http://{}",server.local_addr().unwrap()),Some(SECRET),messages);
    assert_eq!(replies.len(),3);
    assert_eq!(replies[0]["id"],1);
    assert_eq!(replies[0]["result"]["protocolVersion"],VERSION);
    assert_eq!(replies[0]["result"]["capabilities"]["tools"]["listChanged"],false);
    let tools=replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(),2);
    assert_eq!(tools[0]["name"],"winkterm_health");
    assert_eq!(tools[1]["name"],"winkterm_sessions_list");
    for tool in tools{
        assert_eq!(tool["annotations"]["readOnlyHint"],true);
        assert_eq!(tool["inputSchema"]["additionalProperties"],false);
    }
    assert_eq!(replies[2]["result"],json!({}));
    assert_eq!(server.accept().unwrap_err().kind(),std::io::ErrorKind::WouldBlock);
}

#[test]
fn protocol_negotiation_returns_supported_version_and_null_requests_rejected() {
    let replies=invoke("http://127.0.0.1:9",None,vec![initialize("2025-03-26")]);
    assert_eq!(replies[0]["result"]["protocolVersion"],"2025-03-26");
    let replies=invoke("http://127.0.0.1:9",None,vec![initialize("unsupported")]);
    assert_eq!(replies[0]["result"]["protocolVersion"],VERSION);
    let replies=invoke("http://127.0.0.1:9",None,vec![json!({"jsonrpc":"2.0","id":null,"method":"ping"})]);
    assert_eq!(replies[0]["error"]["code"],-32600);
}

#[test]
fn no_tool_before_initialized_and_no_notification_replies() {
    let server=TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let messages=vec![
        req(10,"tools/call",json!({"name":"winkterm_health"})),
        initialize(VERSION),
        req(11,"tools/list",json!({})),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":10}}),
        json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"winkterm_health"}}),
        req(12,"tools/list",json!({})),
    ];
    let replies=invoke(&format!("http://{}",server.local_addr().unwrap()),None,messages);
    assert_eq!(replies.len(),4);
    assert_eq!(replies[0]["error"]["code"],-32002);
    assert_eq!(replies[2]["error"]["code"],-32002);
    assert!(replies[3]["result"]["tools"].is_array());
    assert_eq!(server.accept().unwrap_err().kind(),std::io::ErrorKind::WouldBlock);
}

#[test]
fn real_subprocess_tools_call_exact_backend_routes_and_scope_key() {
    let (base,handle)=fixture(vec![(200,HEALTH),(200,HEALTH),(200,SESSIONS)]);
    let mut messages=ready();
    messages.push(req(2,"tools/call",json!({"name":"winkterm_health","arguments":{}})));
    messages.push(req(3,"tools/call",json!({"name":"winkterm_sessions_list","arguments":{}})));
    let replies=invoke(&base,Some(SECRET),messages);
    assert_eq!(replies.len(),3);
    assert_eq!(replies[1]["result"]["structuredContent"]["engine"],"rust");
    assert_eq!(replies[2]["result"]["structuredContent"]["sessions"][0]["id"],"tab-1");
    for reply in &replies[1..]{
        let result=&reply["result"];
        assert_eq!(result["isError"],false);
        assert_eq!(serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),result["structuredContent"]);
    }
    let requests=handle.join().unwrap();
    assert_eq!(requests.len(),3);
    for request in &requests[..2]{
        assert!(request.starts_with("get /health http/1.1"));
        assert!(!request.contains("x-access-key:"));
    }
    assert!(requests[2].starts_with("get /api/sessions http/1.1"));
    assert!(requests[2].contains(&format!("x-access-key: {SECRET}\r\n")));
    assert!(!requests[2].contains("authorization:"));
}

#[test]
fn unknown_tool_arbitrary_arguments_and_methods_cannot_contact_backend() {
    let server=TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let mut messages=ready();
    messages.push(req(2,"tools/call",json!({"name":"winkterm_exec","arguments":{}})));
    messages.push(req(3,"tools/call",json!({"name":"winkterm_health","arguments":{"path":"/api/admin/accounts"}})));
    messages.push(req(4,"tools/call",json!({"name":"winkterm_sessions_list","arguments":[] })));
    messages.push(req(5,"resources/read",json!({"uri":"file:///etc/passwd"})));
    let replies=invoke(&format!("http://{}",server.local_addr().unwrap()),Some(SECRET),messages);
    assert_eq!(replies.len(),5);
    for reply in &replies[1..4]{assert_eq!(reply["error"]["code"],-32602);}
    assert_eq!(replies[4]["error"]["code"],-32601);
    assert_eq!(server.accept().unwrap_err().kind(),std::io::ErrorKind::WouldBlock);
}

#[test]
fn malformed_and_oversized_frames_receive_safe_errors_and_recover() {
    let mut lines=ready().into_iter().map(|x|x.to_string()).collect::<Vec<_>>();
    lines.push("{malformed".into());
    lines.push("x".repeat(70*1024));
    lines.push(req(5,"ping",json!({})).to_string());
    let replies=invoke_raw("http://127.0.0.1:9",None,&lines);
    assert_eq!(replies.len(),4);
    assert_eq!(replies[1]["error"]["code"],-32700);
    assert_eq!(replies[2]["error"]["code"],-32600);
    assert_eq!(replies[3]["result"],json!({}));
}

#[test]
fn call_errors_do_not_reflect_secrets_or_fallback() {
    let (base,handle)=fixture(vec![(200,HEALTH),(403,SECRET)]);
    let mut messages=ready();
    messages.push(req(2,"tools/call",json!({"name":"winkterm_sessions_list"})));
    let replies=invoke(&base,Some(SECRET),messages);
    assert_eq!(replies[1]["result"]["isError"],true);
    assert!(replies[1]["result"]["content"][0]["text"].as_str().unwrap().contains("Access rejected"));
    assert!(replies[1]["result"].get("structuredContent").is_none());
    assert_eq!(handle.join().unwrap().len(),2);

    let (base,handle)=fixture(vec![(200,r#"{"status":"ok","engine":"python","version":"legacy"}"#),(200,SESSIONS)]);
    let mut messages=ready();
    messages.push(req(2,"tools/call",json!({"name":"winkterm_sessions_list"})));
    let replies=invoke(&base,Some(SECRET),messages);
    assert_eq!(replies[1]["result"]["isError"],true);
    let requests=handle.join().unwrap();
    assert_eq!(requests.len(),1);
    assert!(!requests[0].contains("x-access-key:"));
}

#[test]
fn unsupported_modern_probe_allows_legacy_handshake_and_legacy_text_result() {
    let (base,handle)=fixture(vec![(200,HEALTH)]);
    let messages=vec![
        req(90,"server/discover",json!({})),
        initialize("2025-03-26"),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        req(91,"tools/call",json!({"name":"winkterm_health"})),
    ];
    let replies=invoke(&base,None,messages);
    assert_eq!(replies[0]["error"]["code"],-32601);
    assert_eq!(replies[1]["result"]["protocolVersion"],"2025-03-26");
    assert_eq!(replies[2]["result"]["isError"],false);
    assert!(replies[2]["result"].get("structuredContent").is_none());
    assert_eq!(serde_json::from_str::<Value>(replies[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap()["engine"],"rust");
    assert_eq!(handle.join().unwrap().len(),1);
}
