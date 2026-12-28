// SPDX-License-Identifier: LicenseRef-MITNC-1.0
//! Native launch boundary. No webview browser IPC, shell wrapper, or user executable
//! lookup. Only the adjacent packaged sidecar receives the ephemeral key.
use reqwest::{blocking::Client,header::HeaderValue};
use serde_json::Value;
use std::{
    env,fmt,fs,
    io::{BufRead,BufReader,Read,Write},
    path::{Path,PathBuf},
    process::{Child,ChildStdin,Command,Stdio},
    sync::{mpsc,Arc,Mutex,atomic::{AtomicBool,Ordering}},
    thread,
    time::{Duration,Instant},
};

mod browser;

const MAX_READY: usize=512;
const MAX_PROBE: u64=8192;
const READY_TIMEOUT: Duration=Duration::from_secs(10);
const SHUTDOWN_TIMEOUT: Duration=Duration::from_secs(10);

#[derive(Debug)]
pub struct LaunchError(&'static str);
impl fmt::Display for LaunchError { fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(self.0)} }
impl std::error::Error for LaunchError {}
type Result<T>=std::result::Result<T,LaunchError>;

pub fn parse_ready(bytes:&[u8])->Result<String>{
    let invalid=||LaunchError("Invalid backend readiness frame.");
    if bytes.len()>MAX_READY{return Err(invalid())}
    let value:Value=serde_json::from_slice(bytes).map_err(|_|invalid())?;
    if value.as_object().is_none_or(|object|object.len()!=2)||value["event"]!="ready"{return Err(invalid())}
    let origin=value["origin"].as_str().ok_or_else(invalid)?;
    let port=origin.strip_prefix("http://127.0.0.1:").ok_or_else(invalid)?
        .parse::<u16>().map_err(|_|invalid())?;
    // An OS-assigned loopback port is nonzero, nonprivileged and explicit.
    if port<1024||origin!=format!("http://127.0.0.1:{port}"){return Err(invalid())}
    Ok(origin.to_owned())
}

pub fn navigation_allowed(origin:&str,url:&str)->bool{
    // Native UI is a single static document. Reject credentials, query,
    // external protocols, API paths, and all other document navigations.
    let Ok(parsed)=reqwest::Url::parse(url) else{return false};
    parsed.origin().ascii_serialization()==origin
        && parsed.username().is_empty()&&parsed.password().is_none()
        && parsed.query().is_none()
        && matches!(parsed.path(),"/"|"/index.html")
}

#[cfg(not(windows))]
fn validate_private_dir(path:&Path)->Result<PathBuf>{
    if !path.is_absolute(){return Err(LaunchError("Private data directory must be absolute."))}
    let mut builder=fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]{
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path).map_err(|_|LaunchError("Cannot create private app data directory."))?;
    let meta=fs::symlink_metadata(path).map_err(|_|LaunchError("App data directory unavailable."))?;
    if !meta.is_dir()||meta.file_type().is_symlink(){return Err(LaunchError("App data directory must not be a link."))}
    #[cfg(unix)]{
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode()&0o077!=0{return Err(LaunchError("App data directory permissions must be private."))}
    }
    path.canonicalize().map_err(|_|LaunchError("App data directory unavailable."))
}

// One directory-admission implementation for both sides of the Windows
// desktop boundary, including protected-at-creation DACLs (never chmod later).
#[cfg(windows)]
#[allow(dead_code)] // handle-specific checker is used by the backend
#[path = "../../../backend-rust/src/vault_windows_acl/directory.rs"]
mod windows_directory;

#[cfg(windows)]
fn windows_data_dir(path: &Path, app_container: bool) -> Result<PathBuf> {
    use std::{io::ErrorKind, os::windows::fs::MetadataExt, path::{Component, Prefix}};
    let unavailable = || LaunchError("A local, non-reparse app data path is required.");
    if !path.is_absolute()
        || !matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        || path.file_name().is_none() { return Err(unavailable()); }
    // The OS-provided local app data parent must already exist. Fail before
    // creating anything if a junction redirects an ancestor.
    for ancestor in path.ancestors().skip(1) {
        let meta = fs::symlink_metadata(ancestor).map_err(|_| unavailable())?;
        if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 { return Err(unavailable()); }
    }
    match fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if let Err(e) = windows_directory::create_private_directory(path) {
                // Another launch can win CreateDirectoryW. Only continue if
                // the exact pre-existing target passes readback below.
                if e.downcast_ref::<std::io::Error>().map(|x| x.kind()) != Some(ErrorKind::AlreadyExists) {
                    return Err(LaunchError("Cannot create protected Windows app data directory."));
                }
            }
        }
        Err(_) => return Err(unavailable()),
    }
    let check = if app_container { windows_directory::verify_app_container(path) }
                else { windows_directory::verify_private(path, true) };
    check.map_err(|_| LaunchError("Unsafe Windows app data directory. Close WinkTerm, back up and move the old app data aside; existing permissions and data were not changed."))?;
    path.canonicalize().map_err(|_| unavailable())
}

#[cfg(windows)]
fn validate_private_dir(path: &Path) -> Result<PathBuf> {
    windows_data_dir(path, false)
}

fn regular_file(path:&Path)->Result<PathBuf>{
    let meta=fs::symlink_metadata(path).map_err(|_|LaunchError("Bundled application file is missing."))?;
    if !meta.is_file()||meta.file_type().is_symlink(){return Err(LaunchError("Bundled application file must be regular."))}
    path.canonicalize().map_err(|_|LaunchError("Bundled application file unavailable."))
}

fn key()->Result<String>{
    let mut entropy=[0u8;32];
    getrandom::getrandom(&mut entropy).map_err(|_|LaunchError("Cannot generate desktop access key."))?;
    Ok(entropy.iter().map(|byte|format!("{byte:02x}")).collect())
}

fn probe_get(client:&Client,origin:&str,path:&str,key:Option<&str>)->Result<Value>{
    let mut request=client.get(format!("{origin}{path}"));
    if let Some(key)=key {
        let mut header=HeaderValue::from_str(key).map_err(|_|LaunchError("Invalid desktop access key."))?;
        header.set_sensitive(true);
        request=request.header("X-Access-Key",header);
    }
    let response=request.send().map_err(|_|LaunchError("Bundled backend probe failed."))?;
    if response.status()!=reqwest::StatusCode::OK||response.content_length().is_some_and(|size|size>MAX_PROBE){
        return Err(LaunchError("Bundled backend probe rejected."));
    }
    let mut bytes=Vec::new();
    response.take(MAX_PROBE+1).read_to_end(&mut bytes).map_err(|_|LaunchError("Bundled backend probe failed."))?;
    if bytes.len() as u64>MAX_PROBE{return Err(LaunchError("Bundled backend probe exceeds size limit."))}
    serde_json::from_slice(&bytes).map_err(|_|LaunchError("Invalid bundled backend probe response."))
}

fn verify_backend(origin:&str,key:&str)->Result<()>{
    let client=Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .referer(false).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(3))
        .build().map_err(|_|LaunchError("Cannot initialize backend probe."))?;
    let health=probe_get(&client,origin,"/health",None)?;
    if health["engine"]!="rust"||health["status"]!="ok"{return Err(LaunchError("Bundled backend health not verified."))}
    let anonymous=probe_get(&client,origin,"/api/auth/status",None)?;
    let authorized=probe_get(&client,origin,"/api/auth/status",Some(key))?;
    if anonymous["authenticated"]!=false||anonymous["configured"]!=true
        || authorized["authenticated"]!=true||authorized["configured"]!=true
        || authorized["rbac_enabled"]!=false||authorized["role"]!="admin" {
        return Err(LaunchError("Bundled backend authentication not verified."));
    }
    Ok(())
}

fn ready_frame(stdout: &mut impl BufRead)->Result<String>{
    let mut bytes=Vec::new();
    stdout.take((MAX_READY+2) as u64).read_until(b'\n',&mut bytes)
        .map_err(|_|LaunchError("Cannot read bundled backend readiness frame."))?;
    if bytes.pop()!=Some(b'\n'){return Err(LaunchError("Incomplete or oversized backend readiness frame."))}
    if bytes.last()==Some(&b'\r'){bytes.pop();}
    parse_ready(&bytes)
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Shutdown{Graceful,Unclean,Forced,AlreadyStopped}

pub struct Backend{
    child:Option<Child>,
    stdin:Arc<Mutex<Option<ChildStdin>>>,
    browser_enabled:Arc<AtomicBool>,
    origin:String,
    key:String,
}

impl Backend{
    pub fn launch_adjacent(resources:&Path,app_data:&Path)->Result<Self>{
        let exe=env::current_exe().and_then(fs::canonicalize).map_err(|_|LaunchError("Native executable location unavailable."))?;
        let dir=exe.parent().ok_or(LaunchError("Native executable directory unavailable."))?;
        Self::launch_from_dir(dir,resources,app_data)
    }

    /// Rust-side bundling boundary. The native entry point passes only its
    /// own executable directory; integration tests use an isolated fixture.
    /// This function is not exposed to webview IPC or command-line options.
    pub fn launch_from_dir(bundle:&Path,resources:&Path,app_data:&Path)->Result<Self>{
        if !bundle.is_absolute()||!resources.is_absolute(){return Err(LaunchError("Bundle paths must be absolute."))}
        let bundle=bundle.canonicalize().map_err(|_|LaunchError("Bundled executable directory unavailable."))?;
        let sidecar=regular_file(&bundle.join(if cfg!(windows){"winkterm-rust.exe"}else{"winkterm-rust"}))?;
        if sidecar.parent()!=Some(bundle.as_path()){return Err(LaunchError("Sidecar must be adjacent to native executable."))}
        let resources=resources.canonicalize().map_err(|_|LaunchError("Static resources unavailable."))?;
        let index=regular_file(&resources.join("index.html"))?;
        if index.parent()!=Some(resources.as_path()){return Err(LaunchError("Static export not verified."))}
        // Validate the app-local root before creating any descendant; do not
        // follow a linked app-data root into another application directory.
        #[cfg(windows)]
        let app_data=windows_data_dir(app_data, true)?;
        #[cfg(not(windows))]
        let app_data=validate_private_dir(app_data)?;
        // Retain only canonical operator-profile path metadata for narrow
        // CLI discovery and explicit native command guidance. The actual
        // child HOME remains private (and the real APPDATA is not inherited).
        let operator_home=if cfg!(windows){env::var_os("USERPROFILE")}else{
            env::var_os("HOME").or_else(||env::var_os("USERPROFILE"))
        }.map(PathBuf::from).filter(|p|p.is_absolute())
            .and_then(|p|p.canonicalize().ok()).filter(|p|p.is_dir());
        if let Some(home)=&operator_home {
            let old=home.join(".winkterm");let old=old.canonicalize().unwrap_or(old);
            if app_data.starts_with(&old){return Err(LaunchError("Legacy WinkTerm state is not a desktop data directory."))}
        }
        let runtime=validate_private_dir(&app_data.join("runtime-v1"))?;
        if runtime.parent()!=Some(app_data.as_path()){return Err(LaunchError("Runtime path escapes app data root."))}
        let home=validate_private_dir(&runtime.join("home"))?;
        let temp=validate_private_dir(&runtime.join("tmp"))?;
        if home.parent()!=Some(runtime.as_path())||temp.parent()!=Some(runtime.as_path()){
            return Err(LaunchError("Private directory escapes runtime root."));
        }
        let db=runtime.join("winkterm.sqlite3");
        if let Ok(meta)=fs::symlink_metadata(&db){
            if !meta.is_file()||meta.file_type().is_symlink(){return Err(LaunchError("App database must be a regular file."))}
        }
        let key=key()?;
        let mut command=Command::new(sidecar);
        command.env_clear().current_dir(&home)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // No inherited API/provider tokens, WINKTERM_* or SSH agent. Keep
        // only OS/runtime essentials; HOME is private and never the old app.
        for name in ["PATH","LANG","LC_ALL","LC_CTYPE","SHELL","SYSTEMROOT","WINDIR","SYSTEMDRIVE","COMSPEC","PATHEXT","DBUS_SESSION_BUS_ADDRESS","XDG_RUNTIME_DIR"] {
            if let Some(value)=env::var_os(name){command.env(name,value);}
        }
        command.env("HOME",&home).env("USERPROFILE",&home)
            .env("TMPDIR",&temp).env("TEMP",&temp).env("TMP",&temp)
            .env("WINKTERM_DESKTOP_READY","1").env("WINKTERM_BIND","127.0.0.1:0")
            .env("WINKTERM_WEB_ACCESS_KEY",&key).env("WINKTERM_DB_PATH",&db)
            .env("WINKTERM_STATIC_DIR",&resources);
        if let Some(path)=operator_home {
            // No user configuration or credential values are passed.
            command.env("WINKTERM_DESKTOP_OPERATOR_HOME",path);
        }
        #[cfg(windows)]{
            // Metadata-only bridge for a manual interactive Cursor command;
            // never pass these directories as HOME, APPDATA or LOCALAPPDATA.
            for (name,metadata) in [("APPDATA","WINKTERM_DESKTOP_OPERATOR_APP_DATA"),
                ("LOCALAPPDATA","WINKTERM_DESKTOP_OPERATOR_LOCAL_APP_DATA")] {
                if let Some(path)=env::var_os(name).map(PathBuf::from).filter(|p|p.is_absolute())
                    .and_then(|p|p.canonicalize().ok()).filter(|p|p.is_dir()) {
                    command.env(metadata,path);
                }
            }

            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child=command.spawn().map_err(|_|LaunchError("Cannot launch adjacent bundled Rust backend."))?;
        let stdin=Arc::new(Mutex::new(child.stdin.take()));
        let browser_enabled=Arc::new(AtomicBool::new(false));
        let mut backend=Self{child:Some(child),stdin:stdin.clone(),browser_enabled:browser_enabled.clone(),origin:String::new(),key};
        let stdout=backend.child.as_mut().and_then(|child|child.stdout.take())
            .ok_or(LaunchError("Backend readiness pipe unavailable."))?;
        let (tx,rx)=mpsc::sync_channel(1);
        thread::Builder::new().name("winkterm-ready".into()).spawn(move||{
            let mut reader=BufReader::new(stdout);
            let ready=ready_frame(&mut reader);
            let valid=ready.is_ok();
            if tx.send(ready).is_err()||!valid{return}
            browser::serve(reader,|ack|{
                let Ok(mut pipe)=stdin.lock() else{return false};
                pipe.as_mut().is_some_and(|pipe|pipe.write_all(ack).and_then(|_|pipe.flush()).is_ok())
            },|url|browser_enabled.load(Ordering::Acquire)&&browser::open_default(url));
        })
            .map_err(|_|LaunchError("Cannot start readiness reader."))?;
        backend.origin=rx.recv_timeout(READY_TIMEOUT).map_err(|_|LaunchError("Bundled backend readiness timed out."))??;
        backend.ensure_alive()?;
        verify_backend(&backend.origin,&backend.key)?;
        backend.ensure_alive()?;
        backend.browser_enabled.store(true,Ordering::Release);
        Ok(backend)
    }

    fn ensure_alive(&mut self)->Result<()>{
        match self.child.as_mut().map(Child::try_wait){
            Some(Ok(None))=>Ok(()),
            _=>Err(LaunchError("Bundled backend exited before desktop startup.")),
        }
    }

    pub fn origin(&self)->&str{&self.origin}

    pub fn initialization_script(&self)->Result<String>{
        let origin=serde_json::to_string(&self.origin).map_err(|_|LaunchError("Cannot create desktop initialization script."))?;
        let key=serde_json::to_string(&self.key).map_err(|_|LaunchError("Cannot create desktop initialization script."))?;
        Ok(format!("(()=>{{if(window.top === window && window.location.origin === {origin} && (window.location.pathname==='/' || window.location.pathname==='/index.html')){{try{{localStorage.removeItem('winkterm-backend-url');localStorage.removeItem('winkterm-access-key');}}catch{{}}window.__winktermDesktopReady=(async()=>{{const status=await fetch('/api/auth/status',{{credentials:'same-origin',redirect:'error',cache:'no-store'}});if(!status.ok)throw Error('Desktop session unavailable');const current=await status.json();if(current.authenticated&&current.session_id)return;const result=await fetch('/api/auth/login',{{method:'POST',credentials:'same-origin',redirect:'error',cache:'no-store',headers:{{'Content-Type':'application/json','X-Winkterm-Session':'browser'}},body:JSON.stringify({{key:{key}}})}});if(!result.ok)throw Error('Desktop session unavailable');}})();}}}})();"))
    }

    pub fn shutdown(&mut self)->Shutdown{
        let Some(mut child)=self.child.take() else{return Shutdown::AlreadyStopped};
        // EOF is the only graceful-shutdown signal. Disable browser handling
        // and close our private control pipe; no HTTP shutdown endpoint.
        self.browser_enabled.store(false,Ordering::Release);
        if let Ok(mut pipe)=self.stdin.lock(){drop(pipe.take());}
        let deadline=Instant::now()+SHUTDOWN_TIMEOUT;
        loop{
            match child.try_wait(){
                Ok(Some(status))=>return if status.success(){Shutdown::Graceful}else{Shutdown::Unclean},
                Ok(None) if Instant::now()<deadline=>thread::sleep(Duration::from_millis(25)),
                _=>break,
            }
        }
        let _=child.kill();
        let _=child.wait();
        Shutdown::Forced
    }
}
impl Drop for Backend { fn drop(&mut self){let _=self.shutdown();} }
