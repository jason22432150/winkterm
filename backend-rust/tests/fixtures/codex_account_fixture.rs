// Offline native fixture for the actual desktop-sidecar account endpoints.
// No real browser, OAuth URL, credentials, provider or model turn.
use std::{fs,io::{self,BufRead,Write},path::PathBuf,time::Duration};

fn append(path:&std::path::Path, value:&str) {
    let mut f=fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    writeln!(f,"{value}").unwrap();
}
fn reply(value:&str) {
    println!("{value}");
    io::stdout().flush().unwrap();
}
fn main() {
    let args:Vec<_>=std::env::args().skip(1).collect();
    let binary=std::env::current_exe().unwrap();
    let fixture=binary.parent().unwrap();
    let events=fixture.join("account-fixture-events");
    let home=PathBuf::from(std::env::var_os("HOME").unwrap());
    let codex=PathBuf::from(std::env::var_os("CODEX_HOME").unwrap());
    assert_eq!(home.parent(),codex.parent());
    assert_eq!(codex.file_name().unwrap(),"codex");
    for key in ["WINKTERM_WEB_ACCESS_KEY","OPENAI_API_KEY","CODEX_ACCESS_TOKEN","SSH_AUTH_SOCK","HTTPS_PROXY"]{
        assert!(std::env::var_os(key).is_none());
    }
    if args==["--version"] {
        append(&events,"version");
        println!("codex-cli 0.180.0");
        return;
    }
    assert_eq!(args,["app-server","--listen","stdio://","--disable","hooks","-c","analytics.enabled=false","-c","model_provider=\"openai\"","-c","cli_auth_credentials_store=\"file\""]);
    assert!(std::env::current_dir().unwrap().read_dir().unwrap().next().is_none());
    let mode=fs::read_to_string(fixture.join("account-fixture-mode")).unwrap();
    for line in io::stdin().lock().lines() {
        let line=line.unwrap();
        if line.contains("\"method\":\"initialize\""){
            append(&events,"initialize");reply(r#"{"id":1,"result":{}}"#);
        }else if line.contains("\"method\":\"initialized\""){
            append(&events,"initialized");
        }else if line.contains("\"method\":\"account/read\""){
            assert!(line.contains("\"refreshToken\":true"));
            append(&events,"account/read");
            if mode=="delay" {std::thread::sleep(Duration::from_secs(60));append(&events,"late");return}
            let response=match mode.as_str(){
                "connected"=>r#"{"id":2,"result":{"account":{"type":"chatgpt","email":"private-canary@example.invalid"},"requiresOpenaiAuth":true}}"#,
                "changed"=>r#"{"id":2,"result":{"account":{"type":"chatgpt","email":"changed-canary@example.invalid"},"requiresOpenaiAuth":true}}"#,
                "logged-out"=>r#"{"id":2,"result":{"account":null,"requiresOpenaiAuth":true}}"#,
                _=>panic!("unexpected fixture mode")
            };
            reply(response);
        }else{
            // Any login start, inference/tool call or credential transfer is
            // an unexpected failure. Emit only a marker in this disposable fixture.
            append(&events,"unexpected");std::process::exit(91);
        }
    }
}
