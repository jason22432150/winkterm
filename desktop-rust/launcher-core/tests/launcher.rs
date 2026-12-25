use winkterm_desktop_launcher::parse_ready;

#[test]
fn readiness_requires_exact_ordinary_non_default_loopback_port() {
    assert_eq!(parse_ready(br#"{"event":"ready","origin":"http://127.0.0.1:49152"}"#).unwrap(),"http://127.0.0.1:49152");
    for bad in ["http://localhost:49152","http://127.1:49152","http://127.0.0.1:0","http://127.0.0.1:80","https://127.0.0.1:49152","http://0.0.0.0:49152","http://127.0.0.1:49152/path","http://127.0.0.1:49152?key=x","http://127.0.0.1:49152#f","http://x@127.0.0.1:49152","http://127.0.0.1:65536","http://127.0.0.1:049152"] {
        let message=serde_json::json!({"event":"ready","origin":bad}).to_string();
        assert!(parse_ready(message.as_bytes()).is_err(),"{bad}");
    }
}

use std::{fs,path::{Path,PathBuf},time::{Instant,Duration}};
use winkterm_desktop_launcher::{Backend,navigation_allowed,Shutdown};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let mut bytes=[0u8;16];
        getrandom::getrandom(&mut bytes).unwrap();
        let suffix=bytes.iter().map(|b|format!("{b:02x}")).collect::<String>();
        let dir=std::env::temp_dir().join(format!("winkterm-launcher-fixture-{suffix}"));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }

fn fixture(root:&Path,mode:&str)->(PathBuf,PathBuf,PathBuf) {
    let bundle=root.join("bundle");
    fs::create_dir(&bundle).unwrap();
    let name=if cfg!(windows) {"winkterm-rust.exe"}else{"winkterm-rust"};
    fs::copy(env!("CARGO_BIN_EXE_launcher-fixture"),bundle.join(name)).unwrap();
    let web=root.join(mode);
    fs::create_dir(&web).unwrap();
    fs::write(web.join("index.html"),"fixture").unwrap();
    (bundle,web,root.join("app-data"))
}

#[test]
fn child_handshake_health_auth_navigation_and_eof_cleanup() {
    let temp=Temp::new();
    let (bundle,web,data)=fixture(&temp.0,"web");
    let mut backend=Backend::launch_from_dir(&bundle,&web,&data).unwrap();
    assert!(backend.origin().starts_with("http://127.0.0.1:"));
    let script=backend.initialization_script().unwrap();
    assert!(script.contains("window.top === window"));
    assert!(script.contains(backend.origin()));
    assert!(script.contains("localStorage.removeItem('winkterm-access-key')"));
    assert!(!script.contains("localStorage.setItem"));
    assert!(script.contains("X-Winkterm-Session"));
    assert!(script.contains("removeItem('winkterm-backend-url')"));
    assert!(!backend.origin().contains('?'));
    assert!(navigation_allowed(backend.origin(),&format!("{}/",backend.origin())));
    assert!(!navigation_allowed(backend.origin(),&format!("{}/api/auth/status",backend.origin())));
    assert!(!navigation_allowed(backend.origin(),&format!("{}/?key=x",backend.origin())));
    assert!(!navigation_allowed(backend.origin(),"https://example.invalid"));
    assert_eq!(backend.shutdown(),Shutdown::Graceful);
    assert_eq!(fs::read_to_string(data.join("runtime-v1/home/eof.txt")).unwrap(),"closed");
}

#[test]
fn wrong_auth_or_readiness_never_returns_a_window() {
    for mode in ["bad-auth","invalid-ready"] {
        let temp=Temp::new();
        let (bundle,web,data)=fixture(&temp.0,mode);
        let start=Instant::now();
        assert!(Backend::launch_from_dir(&bundle,&web,&data).is_err());
        assert!(start.elapsed()<Duration::from_secs(10));
        assert_eq!(fs::read_to_string(data.join("runtime-v1/home/eof.txt")).unwrap(),"closed");
    }
}

#[cfg(unix)]
#[test]
fn symlink_sidecar_and_unsafe_state_are_rejected() {
    use std::os::unix::fs::{symlink,PermissionsExt};
    let temp=Temp::new();
    let (bundle,web,data)=fixture(&temp.0,"web");
    let exe=bundle.join("winkterm-rust");
    let original=temp.0.join("elsewhere");
    fs::rename(&exe,&original).unwrap();
    symlink(&original,&exe).unwrap();
    assert!(Backend::launch_from_dir(&bundle,&web,&data).is_err());
    fs::remove_file(&exe).unwrap();
    fs::rename(&original,&exe).unwrap();
    fs::create_dir_all(data.join("runtime-v1")).unwrap();
    fs::set_permissions(data.join("runtime-v1"),fs::Permissions::from_mode(0o777)).unwrap();
    assert!(Backend::launch_from_dir(&bundle,&web,&data).is_err());
}

#[test]
fn optional_real_sidecar_handshake_and_graceful_eof() {
    let binary=std::env::var_os("WINKTERM_REAL_SIDECAR");
    let web=std::env::var_os("WINKTERM_REAL_WEB");
    let (Some(binary),Some(web))=(binary.clone(),web.clone()) else {
        assert!(binary.is_none()&&web.is_none(),"Configure both WINKTERM_REAL_SIDECAR and WINKTERM_REAL_WEB");
        eprintln!("Real sidecar acceptance not configured; synthetic child tests still run.");
        return;
    };
    let temp=Temp::new();
    let bundle=temp.0.join("actual-bundle");
    fs::create_dir(&bundle).unwrap();
    fs::copy(PathBuf::from(binary),bundle.join(if cfg!(windows){"winkterm-rust.exe"}else{"winkterm-rust"})).unwrap();
    let web=PathBuf::from(web);
    let data=temp.0.join("actual-data");
    let mut backend=Backend::launch_from_dir(&bundle,&web,&data).unwrap();
    let address=backend.origin().strip_prefix("http://").unwrap().parse::<std::net::SocketAddr>().unwrap();
    assert!(backend.initialization_script().unwrap().contains(backend.origin()));
    assert_eq!(backend.shutdown(),Shutdown::Graceful);
    assert!(std::net::TcpStream::connect_timeout(&address,Duration::from_millis(200)).is_err(),"Backend listener remained open after EOF");
    // Reuse the actual initialized DB. No CLI pre-init or fixture ACL is used.
    assert!(data.join("runtime-v1/winkterm.sqlite3").is_file());
    let mut again=Backend::launch_from_dir(&bundle,&web,&data).unwrap();
    assert_eq!(again.shutdown(),Shutdown::Graceful);
    eprintln!("Actual bundled Rust daemon first launch, persisted DB relaunch, authentication and EOF exit passed.");
}

#[test]
fn nonzero_child_eof_is_not_graceful() {
    let temp=Temp::new();
    let (bundle,web,data)=fixture(&temp.0,"bad-exit");
    let mut backend=Backend::launch_from_dir(&bundle,&web,&data).unwrap();
    assert_eq!(backend.shutdown(),Shutdown::Unclean);
}

#[cfg(unix)]
#[test]
fn symlinked_app_data_root_is_rejected_before_child_start() {
    use std::os::unix::fs::{symlink,PermissionsExt};
    let temp=Temp::new();
    let (bundle,web,data)=fixture(&temp.0,"web");
    let external=temp.0.join("unrelated-state");
    fs::create_dir(&external).unwrap();
    fs::set_permissions(&external,fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&external,&data).unwrap();
    assert!(Backend::launch_from_dir(&bundle,&web,&data).is_err());
    assert!(!external.join("runtime-v1").exists());
}

#[cfg(windows)]
#[test]
fn refuses_inherited_legacy_runtime_without_modifying_user_data() {
    let temp=Temp::new();
    let (bundle,web,data)=fixture(&temp.0,"web");
    let mut first=Backend::launch_from_dir(&bundle,&web,&data).unwrap();
    assert_eq!(first.shutdown(),Shutdown::Graceful);
    // Model a previous release beneath a normal per-user, inherited app
    // container. Even an otherwise private runtime may not inherit its DACL.
    let legacy=data.join("older-app");
    let runtime=legacy.join("runtime-v1");
    fs::create_dir_all(&runtime).unwrap();
    fs::write(runtime.join("keep-me"),b"original").unwrap();
    for _ in 0..2 {
        let error=Backend::launch_from_dir(&bundle,&web,&legacy).err().unwrap();
        assert!(error.to_string().contains("Unsafe Windows app data directory"));
        assert_eq!(fs::read(runtime.join("keep-me")).unwrap(), b"original");
        assert!(!runtime.join("home").exists());
        assert!(!runtime.join("winkterm.sqlite3").exists());
    }
    // A safe inherited container, unlike the DB directory, may preexist.
    let existing=data.join("empty-app");
    fs::create_dir(&existing).unwrap();
    let mut clean=Backend::launch_from_dir(&bundle,&web,&existing).unwrap();
    assert_eq!(clean.shutdown(),Shutdown::Graceful);
}
