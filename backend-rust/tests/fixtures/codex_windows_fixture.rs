//! Standalone native synthetic executable; built only by Windows test CI.
use std::{io::{Read,Write},time::Duration,path::Path};

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--version"] || args == ["login", "status"] {
        for key in ["WINKTERM_WEB_ACCESS_KEY", "OPENAI_API_KEY", "CODEX_ACCESS_TOKEN", "SSH_AUTH_SOCK", "HTTPS_PROXY"] {
            assert!(std::env::var_os(key).is_none());
        }
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        let root = home.parent().unwrap();
        assert_eq!(std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap(),
            std::fs::canonicalize(root.join("work")).unwrap());
        assert_eq!(std::env::var_os("CODEX_HOME").unwrap(), root.join("codex").into_os_string());
        assert_eq!(std::env::var_os("TEMP").unwrap(), root.join("tmp").into_os_string());
        assert_eq!(std::env::var_os("USERPROFILE").unwrap(), home.into_os_string());
        let mut input = Vec::new();
        std::io::stdin().read_to_end(&mut input).unwrap();
        assert!(input.is_empty());
        match std::fs::read_to_string("mode").unwrap_or_default().as_str() {
            "error" => std::process::exit(7),
            "overflow" => { std::io::stderr().write_all(&vec![b'x'; 9000]).unwrap(); }
            "timeout" => std::thread::sleep(Duration::from_secs(30)),
            _ => {}
        }
        if args == ["login", "status"] { println!("private synthetic account detail"); }
        else { println!("codex-cli 0.123.4"); }
        return;
    }
    if args == ["child"] {
        std::fs::write("ready",b"ready").unwrap();
        while !Path::new("release").exists() { std::thread::sleep(Duration::from_millis(20)); }
        std::fs::write("marker",b"late").unwrap();
        return;
    }
    assert_eq!(&args[..8],["--ask-for-approval","never","exec","--json","--sandbox","read-only","--skip-git-repo-check","-"]);
    assert_eq!(args.len(),9);
    for key in ["WINKTERM_WEB_ACCESS_KEY","OPENAI_API_KEY","SSH_AUTH_SOCK","HTTPS_PROXY"] {
        assert!(std::env::var_os(key).is_none());
    }
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let root = home.parent().unwrap();
    assert_eq!(std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap(),
        std::fs::canonicalize(root.join("work")).unwrap());
    assert_eq!(std::env::var_os("CODEX_HOME").unwrap(),root.join("codex").into_os_string());
    assert_eq!(std::env::var_os("TEMP").unwrap(),root.join("tmp").into_os_string());
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    assert_eq!(input,"Reply with the word OK only.");
    match args[8].as_str() {
        "timeout" => {std::thread::sleep(Duration::from_secs(30)); return;}
        "overflow" => {std::io::stdout().write_all(&vec![b'x';32769]).unwrap(); return;}
        "cancel" => {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("child").spawn().unwrap();
            let _ = child.wait();
            return;
        }
        _ => {}
    }
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout,r#"{{"type":"thread.started","thread_id":"fixture"}}"#).unwrap();
    writeln!(stdout,r#"{{"type":"turn.started"}}"#).unwrap();
    if args[8] == "tool" {
        writeln!(stdout,r#"{{"type":"item.started","item":{{"type":"command_execution"}}}}"#).unwrap();
        return;
    }
    writeln!(stdout,r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"OK"}}}}"#).unwrap();
    writeln!(stdout,r#"{{"type":"turn.completed"}}"#).unwrap();
    stdout.flush().unwrap();
    std::io::stderr().write_all(b"private diagnostic").unwrap();
    if args[8] == "error" {std::process::exit(7);}
}
