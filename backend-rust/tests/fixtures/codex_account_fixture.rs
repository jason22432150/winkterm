// Offline native fixture for the actual desktop-sidecar account endpoints.
// No real browser, credentials, provider or model turn; a synthetic PKCE URL uses a mock parent.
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
            if mode=="broker-login" && line.contains("\"id\":4") {
                assert!(line.contains("\"refreshToken\":false"));
                append(&events,"post-login-read");
                reply(r#"{"id":4,"result":{"account":{"type":"chatgpt","email":"private-canary@example.invalid"},"requiresOpenaiAuth":true}}"#);
                continue;
            }
            if mode.starts_with("catalog-") {
                assert!(line.contains("\"refreshToken\":false"));
                append(&events,"catalog/read");
                reply(match mode.as_str(){
                    "catalog-logged-out"=>r#"{"id":2,"result":{"account":null,"requiresOpenaiAuth":true}}"#,
                    "catalog-changed"=>r#"{"id":2,"result":{"account":{"type":"chatgpt","email":"changed-canary@example.invalid"},"requiresOpenaiAuth":true}}"#,
                    _=>r#"{"id":2,"result":{"account":{"type":"chatgpt","email":"private-canary@example.invalid"},"requiresOpenaiAuth":true}}"#
                });
                continue;
            }
            assert!(line.contains("\"refreshToken\":true"));
            append(&events,"account/read");
            if mode=="delay" {std::thread::sleep(Duration::from_secs(60));append(&events,"late");return}
            let response=match mode.as_str(){
                "connected"=>r#"{"id":2,"result":{"account":{"type":"chatgpt","email":"private-canary@example.invalid"},"requiresOpenaiAuth":true}}"#,
                "changed"=>r#"{"id":2,"result":{"account":{"type":"chatgpt","email":"changed-canary@example.invalid"},"requiresOpenaiAuth":true}}"#,
                "logged-out"|"broker-login"=>r#"{"id":2,"result":{"account":null,"requiresOpenaiAuth":true}}"#,
                _=>panic!("unexpected fixture mode")
            };
            reply(response);
        }else if mode.starts_with("catalog-") && line.contains("\"method\":\"model/list\""){
            assert!(line.contains("\"limit\":100")&&line.contains("\"includeHidden\":false"));
            append(&events,"model/list");
            if mode=="catalog-hold" {
                for _ in 0..500 {
                    if fixture.join("catalog-fixture-release").is_file(){break;}
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            if mode=="catalog-error"{
                reply(r#"{"id":3,"error":{"code":-32000,"message":"private-canary diagnostic"}}"#);
                continue;
            }
            if mode=="catalog-changed-after-read"{
                reply(r#"{"method":"account/updated","params":{}}"#);
            }
            reply(r#"{"id":3,"result":{"data":[{"model":"fixture-one","hidden":false,"isDefault":true,"description":"private-canary metadata"},{"model":"fixture-two","hidden":false,"isDefault":false},{"model":"fixture-one","hidden":false,"isDefault":true},{"model":"hidden-fixture","hidden":true,"isDefault":true},{"model":"--bad","hidden":false},{"model":"malformed-fixture","hidden":"false"}],"nextCursor":null}}"#);
        }else if mode=="broker-login" && line.contains("\"method\":\"account/login/start\""){
            append(&events,"login-start");
            reply(r#"{"id":3,"result":{"type":"chatgpt","loginId":"d3be390e-56cc-4b50-bd51-e574e76106a2","authUrl":"https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback&response_type=code&code_challenge_method=S256&code_challenge=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx&state=synthetic-state&client_id=test"}}"#);
            reply(r#"{"method":"account/login/completed","params":{"loginId":"d3be390e-56cc-4b50-bd51-e574e76106a2","success":true}}"#);
        }else{
            // Any unexpected login start, inference/tool call or credential transfer is
            // an unexpected failure. Emit only a marker in this disposable fixture.
            append(&events,"unexpected");std::process::exit(91);
        }
    }
}
