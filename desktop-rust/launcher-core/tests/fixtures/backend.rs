// Synthetic child. Never starts a shell or connects outside loopback.
use std::{env,io::{self,Read,Write,BufRead,BufReader},net::TcpListener,path::PathBuf};
fn main() {
    let home=PathBuf::from(env::var_os("HOME").unwrap());
    let web=PathBuf::from(env::var_os("WINKTERM_STATIC_DIR").unwrap());
    let mode=web.file_name().unwrap().to_str().unwrap();
    assert_eq!(env::var("WINKTERM_DESKTOP_READY").unwrap(),"1");
    assert_eq!(env::var("WINKTERM_BIND").unwrap(),"127.0.0.1:0");
    let key=env::var("WINKTERM_WEB_ACCESS_KEY").unwrap();
    assert_eq!(key.len(),64);
    assert!(key.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(env::var_os("OPENAI_API_KEY").is_none());
    assert!(env::var_os("ANTHROPIC_API_KEY").is_none());
    assert!(env::var_os("WINKTERM_RBAC_USERS_JSON").is_none());
    if mode=="invalid-ready" {
        println!("{{\"event\":\"ready\",\"origin\":\"http://0.0.0.0:9999\"}}");
    } else {
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        println!("{{\"event\":\"ready\",\"origin\":\"http://{}\"}}",listener.local_addr().unwrap());
        io::stdout().flush().unwrap();
        for index in 0..3 {
            let (mut s,_)=listener.accept().unwrap();
            let mut request=String::new();
            let mut reader=BufReader::new(&mut s);
            loop {
                let mut line=String::new();
                if reader.read_line(&mut line).unwrap()==0||line=="\r\n"{break}
                request.push_str(&line);
            }
            let header_present=request.lines().any(|l|l.to_ascii_lowercase()=="x-access-key: ".to_owned()+&key);
            let body=match index {
                0=>{assert!(request.starts_with("GET /health "));assert!(!header_present);r#"{"status":"ok","engine":"rust"}"#},
                1=>{assert!(request.starts_with("GET /api/auth/status "));assert!(!header_present);r#"{"authenticated":false,"configured":true,"rbac_enabled":false,"role":null}"#},
                _=>{assert!(request.starts_with("GET /api/auth/status "));assert!(header_present);
                    if mode=="bad-auth" {r#"{"authenticated":false,"configured":true,"rbac_enabled":false,"role":null}"#}
                    else {r#"{"authenticated":true,"configured":true,"rbac_enabled":false,"role":"admin"}"#}}
            };
            write!(s,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    }
    let mut bytes=Vec::new();
    io::stdin().read_to_end(&mut bytes).unwrap();
    assert!(bytes.is_empty());
    std::fs::write(home.join("eof.txt"),"closed").unwrap();
    if mode=="bad-exit"{std::process::exit(7)}
}
