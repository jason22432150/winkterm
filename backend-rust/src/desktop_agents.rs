//! Explicit desktop-only official agent CLI bridge. Never accepts arbitrary
//! argv or launches a shell. Codex's own read-only sandbox is required; HOME
//! separation and process groups are NOT additional filesystem sandboxes.
use axum::{
    extract::{DefaultBodyLimit, Path as RoutePath, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use crate::server::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::Duration};
use tokio::sync::oneshot;
use uuid::Uuid;

#[path = "desktop_agent_terminal.rs"]
mod terminal;
#[path = "desktop_account.rs"]
mod account;
#[path = "desktop_cli_chat.rs"]
mod cli_chat;
use axum::extract::Query;

const MAX_RECORDS: usize = 32;
const MAX_PROMPT: usize = 8192;
const MAX_ANSWER: usize = 8192;
const DEADLINE: Duration = Duration::from_secs(120);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Provider { Codex, Cursor, Claude }
impl Provider {
    fn names(self) -> &'static [&'static str] {
        #[cfg(windows)]
        if self==Self::Codex {return &["codex.exe","codex-x86_64-pc-windows-msvc.exe","codex-aarch64-pc-windows-msvc.exe"]}
        match self { Self::Codex => &["codex"], Self::Cursor => &["cursor-agent", "agent"], Self::Claude => &["claude"] }
    }
    fn key(self) -> &'static str { match self { Self::Codex => "codex", Self::Cursor => "cursor", Self::Claude => "claude" } }
    fn run_supported(self) -> bool {
        cfg!(any(target_os="linux",target_os="macos"))
    }
    fn chat_supported(self) -> bool {
        self.run_supported() || (cfg!(windows) && self==Self::Codex)
    }
    fn mode(self)->&'static str { if self==Self::Codex {"read_only"} else {"interactive"} }
    fn login_args(self) -> &'static [&'static str] {
        match self { Self::Codex => &["login"], Self::Cursor => &["login"], Self::Claude => &["auth", "login"] }
    }
}
#[derive(Clone, PartialEq, Eq)]
struct Identity {
    path: PathBuf,
    #[cfg(unix)] dev: u64,
    #[cfg(unix)] ino: u64,
    // File fingerprints detect executable replacement. Directory membership
    // changes do not invalidate a project; directory identity is checked.
    file: bool,
    len: u64,
    modified: Option<std::time::SystemTime>,
}
impl Identity {
    fn capture(path: &Path, file: bool) -> anyhow::Result<Self> {
        anyhow::ensure!(path.is_absolute(), "Absolute path required");
        let path = path.canonicalize()?;
        let m = std::fs::metadata(&path)?;
        anyhow::ensure!(if file { m.is_file() } else { m.is_dir() }, "Wrong file type");
        #[cfg(unix)] {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if file { anyhow::ensure!(m.permissions().mode() & 0o111 != 0, "Not executable"); }
            Ok(Self {path,dev:m.dev(),ino:m.ino(),file,len:if file {m.len()} else {0}, modified:if file {m.modified().ok()} else {None}})
        }
        #[cfg(not(unix))]
        Ok(Self {path,file,len:if file {m.len()} else {0},modified:if file {m.modified().ok()} else {None}})
    }
    fn valid(&self) -> bool { Self::capture(&self.path,self.file).is_ok_and(|current| current == *self) }
}
#[derive(Clone)]
struct Binary { identity: Identity, version: String, selection: Uuid, chat_account: Arc<Mutex<Option<[u8;32]>>> }
#[derive(Clone, Serialize)]
struct ProjectView { id: Uuid, path: String }
#[derive(Clone)]
struct Project { identity: Identity, view: ProjectView }
#[derive(Clone, Serialize)]
struct TaskView {
    id: Uuid, provider: Provider, project_id: Uuid, model: String,
    state: &'static str, answer: Option<String>, can_resume: bool, mode: &'static str,
}
struct Task {
    view: TaskView, cancel: Option<oneshot::Sender<()>>,
    thread: Option<String>, binary: Identity, terminal: Option<Arc<terminal::Tui>>,
}
#[derive(Default)]
struct Records {
    // Windows model metadata shares the isolated account profile. A failed
    // contained-process cleanup owns this slot until desktop restart.
    catalog_active: bool,
    account: Option<account::Attempt>,
    chats: HashMap<Uuid, cli_chat::ChatRecord>,
    projects: HashMap<Uuid, Project>, binaries: HashMap<Provider, Binary>, tasks: HashMap<Uuid, Task>,
}
pub struct DesktopAgents {
    root: PathBuf,
    real_home: Option<PathBuf>,
    account_check: tokio::sync::Mutex<()>,
    selector_slot: Arc<tokio::sync::Semaphore>,
    records: Mutex<Records>,
}
fn private_dir(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)] {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        if let Err(e) = std::fs::DirBuilder::new().mode(0o700).create(path) {
            if e.kind() != std::io::ErrorKind::AlreadyExists { return Err(e.into()); }
        }
        let m = std::fs::symlink_metadata(path)?;
        anyhow::ensure!(m.is_dir() && m.permissions().mode() & 0o077 == 0 &&
            m.uid() == unsafe { libc::geteuid() }, "Private directory required");
    }
    #[cfg(not(unix))]
    {
        // No execution on Windows in this phase. Don't create credentials.
        anyhow::ensure!(std::fs::metadata(path.parent().unwrap_or(path))?.is_dir(), "Private root unavailable");
    }
    Ok(())
}
impl DesktopAgents {
    pub fn new(root: &Path) -> anyhow::Result<Self> {
        anyhow::ensure!(root.is_absolute(), "Absolute app data directory required");
        let root = root.canonicalize()?.join("agents-v1");
        private_dir(&root)?;
        let real_home = std::env::var_os("WINKTERM_DESKTOP_OPERATOR_HOME")
            .or_else(||std::env::var_os("HOME")).or_else(||std::env::var_os("USERPROFILE"))
            .map(PathBuf::from).filter(|p|p.is_absolute()).and_then(|p|p.canonicalize().ok())
            .filter(|p|p.is_dir()&&p.parent().is_some());
        Ok(Self { root, real_home, account_check:Default::default(), selector_slot:Arc::new(tokio::sync::Semaphore::new(1)), records: Mutex::new(Records::default()) })
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Records> {
        self.records.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn provider_dir(&self, provider: Provider) -> anyhow::Result<PathBuf> {
        #[cfg(windows)]
        {
            // Windows project-mode adapters remain disabled. Only the
            // verified Codex Chat binary receives its private ACL root.
            anyhow::ensure!(provider==Provider::Codex,"Native CLI bridge unavailable");
            use crate::ai_windows_exec::{prepare_codex_root,verify_codex_root};
            let root=self.root.with_file_name("codex-chat-win-v1");
            return Ok(match std::fs::symlink_metadata(&root) {
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>prepare_codex_root(&root)?,
                Ok(_)=>verify_codex_root(&root)?,
                Err(e)=>return Err(e.into()),
            });
        }
        #[cfg(not(windows))]
        {
            anyhow::ensure!(cfg!(unix), "Native CLI bridge unavailable");
            private_dir(&self.root)?;
            let dir = self.root.join(provider.key());
            private_dir(&dir)?;
            for child in ["home", "config", "cache", "data", "tmp", "codex"] { private_dir(&dir.join(child))?; }
            if provider==Provider::Claude { private_dir(&dir.join("config").join("claude"))?; }
            Ok(dir)
        }
    }
    fn project_identity(&self, path: &Path) -> anyhow::Result<Identity> {
        let id = Identity::capture(path, false)?;
        let path = &id.path;
        anyhow::ensure!(path.parent().is_some(), "Root is not a project");
        let app_data = self.root.parent().unwrap_or(&self.root);
        anyhow::ensure!(!path.starts_with(app_data) && !app_data.starts_with(path), "App data is not a project");
        if let Some(home) = &self.real_home {
            anyhow::ensure!(!home.starts_with(path), "Home is not a project");
        }
        // Explicit project roots only. Avoid credential directories, hidden
        // config roots, and startup configuration inherited from ancestors.
        anyhow::ensure!(!path.components().any(|c| {
            let name = c.as_os_str().to_string_lossy();
            name.starts_with('.') && name != "."
        }), "Hidden/credential directories are not project roots");
        for ancestor in path.ancestors() {
            for name in [".codex", ".cursor", ".claude", ".mcp.json"] {
                // Home config is not inherited (isolated HOME). Reject
                // project/ancestor startup configuration outside it.
                if self.real_home.as_deref() == Some(ancestor) { continue; }
                anyhow::ensure!(matches!(std::fs::symlink_metadata(ancestor.join(name)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound),
                    "Project startup configuration not supported by restricted adapter");
            }
        }
        Ok(id)
    }
}
fn fail(code: StatusCode, message: &'static str) -> Response { (code, Json(json!({"error":message}))).into_response() }
fn invalid() -> Response { fail(StatusCode::BAD_REQUEST, "Invalid or unsafe request") }
fn conflict() -> Response { fail(StatusCode::CONFLICT, "Selection changed or task busy") }
fn missing() -> Response { fail(StatusCode::NOT_FOUND, "Local desktop agent unavailable") }
fn unsupported() -> Response { fail(StatusCode::NOT_IMPLEMENTED, "Restricted native adapter unavailable; use official interactive CLI") }

type Ext = Option<Extension<Arc<DesktopAgents>>>;
async fn context(state: &AppState, headers: &HeaderMap, ext: Ext) -> Result<Arc<DesktopAgents>, Response> {
    let Extension(agent) = ext.ok_or_else(missing)?;
    crate::desktop_ai::authorize(headers,state).await?;
    Ok(agent)
}
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/desktop-ai/agents", get(list))
        .route("/api/desktop-ai/agents/chat", post(cli_chat::start))
        .route("/api/desktop-ai/agents/project", post(project))
        .route("/api/desktop-ai/agents/discover", post(discover))
        .route("/api/desktop-ai/agents/pick-path", post(pick_path))
        .route("/api/desktop-ai/agents/model-catalog", post(model_catalog))
        .route("/api/desktop-ai/agents/account/status", post(account::status))
        .route("/api/desktop-ai/agents/account/start", post(account::start))
        .route("/api/desktop-ai/agents/account/cancel", post(account::cancel))
        .route("/api/desktop-ai/agents/login", post(login))
        .route("/api/desktop-ai/agents/start", post(start))
        .route("/api/desktop-ai/agents/{id}", get(status))
        .route("/api/desktop-ai/agents/{id}/resume", post(resume))
        .route("/api/desktop-ai/agents/{id}/cancel", post(cancel))
        .route("/api/desktop-ai/agents/{id}/terminal", get(terminal_frame))
        .route("/api/desktop-ai/agents/{id}/input", post(terminal_input))
        .layer(DefaultBodyLimit::max(16 * 1024))
}
// Metadata only, known named CLI locations. Never walk a user directory,
// arbitrary PATH, credential files, or execute on discovery.
fn binary_identity(provider:Provider,path:&Path)->anyhow::Result<Identity>{
    anyhow::ensure!(path.file_name().and_then(|n|n.to_str()).is_some_and(|n|provider.names().contains(&n)),"Unexpected CLI name");
    let id=Identity::capture(path,true)?;
    anyhow::ensure!(id.path.file_name().and_then(|n|n.to_str()).is_some_and(|n|provider.names().contains(&n)),"Unexpected CLI target");
    Ok(id)
}
fn candidates_in(provider:Provider,dirs:impl IntoIterator<Item=PathBuf>)->Vec<String>{
    let mut out=Vec::new();
    for dir in dirs{
        if !dir.is_absolute(){continue}
        for name in provider.names(){
            if let Ok(id)=binary_identity(provider,&dir.join(name)){
                #[cfg(windows)]
                let display=crate::terminal::windows_local_path(&id.path);
                #[cfg(not(windows))]
                let display=id.path.to_str().filter(|p|p.len()<=4096&&!p.chars().any(char::is_control)).map(str::to_owned);
                if let Some(path)=display {
                    if !out.contains(&path){out.push(path);}
                }
                if out.len()>=16{return out}
            }
        }
    }
    out
}
// Windows Cursor's official installer provides command launchers, not
// standalone .exe binaries. Discovery is metadata-only: the interactive
// native terminal is the user's existing shell, never the isolated bridge.
#[cfg(any(windows,test))]
fn windows_cursor_candidates(local_app_data:Option<&Path>)->Vec<String>{
    let Some(local)=local_app_data.filter(|p|p.is_absolute()) else{return Vec::new()};
    let Ok(local)=local.canonicalize() else{return Vec::new()};
    let Ok(dir)=local.join("cursor-agent").canonicalize() else{return Vec::new()};
    if dir.parent()!=Some(local.as_path())||dir.file_name()!=Some(std::ffi::OsStr::new("cursor-agent")){
        return Vec::new()
    }
    let mut out=Vec::new();
    for name in ["agent.cmd","cursor-agent.cmd"]{
        let path=dir.join(name);
        let Ok(meta)=std::fs::symlink_metadata(&path) else{continue};
        if !meta.is_file()||meta.file_type().is_symlink(){continue}
        let Ok(target)=path.canonicalize() else{continue};
        if target.parent()!=Some(dir.as_path())||target.file_name()!=path.file_name(){continue}
        #[cfg(windows)]
        let display=crate::terminal::windows_local_path(&target);
        #[cfg(not(windows))]
        let display=target.to_str().filter(|p|p.len()<=4096&&!p.chars().any(char::is_control)).map(str::to_owned);
        if let Some(display)=display{out.push(display);}

    }
    out
}
fn candidates(provider:Provider,home:Option<&Path>)->Vec<String>{
    if !provider.chat_supported(){return Vec::new()}
    #[cfg(windows)]
    {
        let mut dirs=Vec::new();
        if let Some(home)=home{
            for name in [".local/bin","bin",".cargo/bin","AppData/Local/Programs/Codex","AppData/Local/Programs/OpenAI/Codex/bin","AppData/Local/Microsoft/WinGet/Links",
                "AppData/Roaming/npm/node_modules/@openai/codex/vendor/x86_64-pc-windows-msvc/bin",
                "AppData/Roaming/npm/node_modules/@openai/codex/vendor/aarch64-pc-windows-msvc/bin",
                "AppData/Roaming/npm/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin",
                "AppData/Roaming/npm/node_modules/@openai/codex-win32-arm64/vendor/aarch64-pc-windows-msvc/bin",
                "AppData/Roaming/npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin",
                "AppData/Roaming/npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-arm64/vendor/aarch64-pc-windows-msvc/bin",
                "AppData/Roaming/npm/node_modules/@openai/codex/vendor/x86_64-pc-windows-msvc/codex",
                "AppData/Roaming/npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/codex",
                "AppData/Roaming/npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-arm64/vendor/aarch64-pc-windows-msvc/codex"]{
                dirs.push(home.join(name));
            }
        }
        return candidates_in(provider,dirs);
    }
    #[cfg(not(windows))]
    let mut dirs=vec![PathBuf::from("/opt/homebrew/bin"),PathBuf::from("/usr/local/bin"),PathBuf::from("/usr/bin")];
    #[cfg(not(windows))]
    {
    if let Some(home)=home{
        for name in [".local/bin","bin",".npm-global/bin",".cargo/bin"]{dirs.push(home.join(name))}
    }
    candidates_in(provider,dirs)
    }
}
const VENDOR_DEFAULT:&str="__vendor_default__";
fn observed_models(records:&Records,provider:Provider)->Vec<String>{
    let mut values=records.tasks.values().filter(|t|t.view.provider==provider&&t.view.state=="completed"&&valid_model(&t.view.model))
        .map(|t|t.view.model.clone()).collect::<Vec<_>>();
    values.sort();values.dedup();values.truncate(32);values
}
fn vendor_aliases(provider:Provider)->&'static [&'static str]{
    // Official Claude Code CLI --model aliases. They resolve at runtime;
    // account availability is not guaranteed.
    if provider==Provider::Claude{&["sonnet","opus","haiku"]}else{&[]}
}
// These paths are instructions for the user's explicit native CLI command,
// never active environment variables, and never used to read login files.
#[cfg(windows)]
fn operator_dir(key:&str)->Option<PathBuf>{
    let path=PathBuf::from(std::env::var_os(key)?);
    path.is_absolute().then_some(())?;
    let path=path.canonicalize().ok()?;
    (path.is_dir()&&path.parent().is_some()).then_some(path)
}
#[cfg(windows)]
fn native_codex_info(home:&Path)->Option<(String,Option<String>)>{
    use crate::terminal::windows_local_path;
    let display=windows_local_path(home)?;
    let codex=PathBuf::from(display).join(".codex").to_str()?.to_owned();
    // Do not inspect the .codex directory (even its existence). Offer only
    // an already-existing, real project directory. No mkdir or trust.
    let project=home.join("WinkTerm-chat");
    let suggested=project.canonicalize().ok()
        .filter(|p| p==&project&&p.is_dir())
        .and_then(|p|windows_local_path(&p));
    Some((codex,suggested))
}
#[cfg(windows)]
fn native_cursor_info(home:&Path,local_app_data:&Path,app_data:&Path)->Option<Value>{
    use crate::terminal::windows_local_path;
    Some(json!({"home":windows_local_path(home)?,
        "local_app_data":windows_local_path(local_app_data)?,
        "app_data":windows_local_path(app_data)?}))
}
async fn list(State(state): State<AppState>, headers: HeaderMap, ext: Ext) -> Result<Json<Value>, Response> {
    let engine = context(&state,&headers,ext).await?;
    let records = engine.lock();
    let providers: Vec<_> = [Provider::Codex,Provider::Cursor,Provider::Claude].into_iter().map(|p| {
        let binary = records.binaries.get(&p).filter(|b| b.identity.valid());
        #[cfg(windows)]
        let operator_home=operator_dir("WINKTERM_DESKTOP_OPERATOR_HOME");
        #[cfg(windows)]
        let codex_info=(p==Provider::Codex).then(||native_codex_info(operator_home.as_deref()?)).flatten();
        #[cfg(not(windows))]
        let codex_info:Option<(String,Option<String>)>=None;
        #[cfg(windows)]
        let cursor_info=(p==Provider::Cursor).then(||native_cursor_info(operator_home.as_deref()?,
            &operator_dir("WINKTERM_DESKTOP_OPERATOR_LOCAL_APP_DATA")?,
            &operator_dir("WINKTERM_DESKTOP_OPERATOR_APP_DATA")?)).flatten();
        #[cfg(not(windows))]
        let cursor_info:Option<Value>=None;
        #[cfg(windows)]
        let found=if p==Provider::Cursor {
            // Follow actual host known-folder metadata, including redirected
            // AppData. If metadata is absent/unsafe, offer no guessed launchers.
            windows_cursor_candidates(operator_dir("WINKTERM_DESKTOP_OPERATOR_LOCAL_APP_DATA").as_deref())
        }else{candidates(p,engine.real_home.as_deref())};
        #[cfg(not(windows))]
        let found=candidates(p,engine.real_home.as_deref());
        json!({"provider":p,"names":p.names(),"available":binary.is_some(),
            "chat_capability":cli_chat::capability(p,binary),"chat_selection":binary.map(|b|b.selection),
            "version":binary.map(|b|&b.version),"path":binary.map(|b|&b.identity.path),"candidates":found,
            "native_terminal_available":cfg!(windows)&&p==Provider::Cursor,
            "native_windows":cfg!(windows)&&p==Provider::Codex,
            "native_codex_home":codex_info.as_ref().map(|info|&info.0),
            "native_project":codex_info.as_ref().and_then(|info|info.1.as_ref()),
            "native_cursor_profile":cursor_info,
            "recent_models":observed_models(&records,p),"vendor_aliases":vendor_aliases(p),
            "run_supported":p.run_supported(),"mode":p.mode(),"streaming":p.mode()=="interactive"})
    }).collect();
    Ok(Json(json!({"native_picker":cfg!(target_os="macos")&&Path::new("/usr/bin/osascript").is_file(),"providers":providers,"projects":records.projects.values().map(|p|&p.view).collect::<Vec<_>>(),
        "tasks":records.tasks.values().map(|t|&t.view).collect::<Vec<_>>()})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectRequest { path: PathBuf, confirmed: bool }
async fn project(State(state): State<AppState>, headers: HeaderMap, ext: Ext, Json(req): Json<ProjectRequest>) -> Result<Json<ProjectView>,Response> {
    let engine=context(&state,&headers,ext).await?;
    if !req.confirmed { return Err(invalid()); }
    let identity=engine.project_identity(&req.path).map_err(|_|invalid())?;
    let mut records=engine.lock();
    if let Some(existing)=records.projects.values().find(|p|p.identity==identity) { return Ok(Json(existing.view.clone())); }
    if records.projects.len() >= MAX_RECORDS { return Err(conflict()); }
    let view=ProjectView{id:Uuid::new_v4(),path:identity.path.to_string_lossy().into_owned()};
    records.projects.insert(view.id,Project{identity,view:view.clone()});
    Ok(Json(view))
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all="snake_case")]
enum PickKind{Executable,Project}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PickRequest{kind:PickKind,provider:Option<Provider>,confirmed:bool}
#[cfg(any(target_os="macos",test))]
fn selected_path(engine:&DesktopAgents,kind:&PickKind,provider:Option<Provider>,raw:&[u8])->Result<String,Response>{
    let raw=std::str::from_utf8(raw).map_err(|_|invalid())?;
    let value=raw.strip_suffix("\r\n").or_else(||raw.strip_suffix("\n")).unwrap_or(raw);
    if value.is_empty()||value.len()>4096||value.chars().any(char::is_control){return Err(invalid())}
    let path=Path::new(value);
    let identity=match kind{
        PickKind::Executable=>binary_identity(provider.ok_or_else(invalid)?,path),
        PickKind::Project=>engine.project_identity(path),
    }.map_err(|_|invalid())?;
    identity.path.to_str().filter(|s|s.len()<=4096&&!s.chars().any(char::is_control)).map(str::to_owned).ok_or_else(invalid)
}
async fn pick_path(State(state):State<AppState>,headers:HeaderMap,ext:Ext,Json(req):Json<PickRequest>)->Result<Json<Value>,Response>{
    let engine=context(&state,&headers,ext).await?;
    if !req.confirmed||matches!(req.kind,PickKind::Executable)!=req.provider.is_some(){return Err(invalid())}
    #[cfg(not(target_os="macos"))]
    {let _=engine;Err(unsupported())}
    #[cfg(target_os="macos")]
    {
        let permit=engine.selector_slot.clone().try_acquire_owned().map_err(|_|conflict())?;
        // Fixed Standard Additions modal only. No Finder/System Events,
        // arbitrary AppleScript, user-supplied shell, path, or interpolation.
        let script=match req.kind{
            PickKind::Executable=>r#"POSIX path of (choose file with prompt "Choose the installed official Agent CLI")"#,
            PickKind::Project=>r#"POSIX path of (choose folder with prompt "Choose a project folder")"#,
        };
        let mut cmd=tokio::process::Command::new("/usr/bin/osascript");
        cmd.args(["-e",script]).env_clear().env("PATH","/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME",&engine.root).current_dir(&engine.root)
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let group=crate::ai_local_exec::spawn_group(cmd).map_err(|_|unsupported())?;
        let (tx,rx)=oneshot::channel();
        let worker=tokio::spawn(async move{let _permit=permit;crate::ai_local_exec::supervise_group(group,Duration::from_secs(120),tx,None).await});
        let result=rx.await;let _=worker.await;
        let output=result.ok().and_then(Result::ok).ok_or_else(invalid)?;
        crate::desktop_ai::authorize(&headers,&state).await?;
        if output.exit_code!=Some(0){
            // AppleScript cancellation has error number -128. Never expose
            // raw UI or script diagnostics (which could contain a path).
            if output.stderr.windows(6).any(|b|b==b"(-128)"){return Ok(Json(json!({"path":null})))}
            return Err(invalid())
        }
        let path=selected_path(&engine,&req.kind,req.provider,&output.stdout)?;
        // No store update and no trust or execution, just the chosen path.
        Ok(Json(json!({"path":path})))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogRequest{provider:Provider,confirmed:bool,selection:Option<Uuid>}
#[derive(Debug,PartialEq,Eq)]
struct ModelCatalog{models:Vec<String>,default_model:Option<String>}
fn codex_models(body:&Value)->Option<ModelCatalog>{
    let data=body.get("data")?.as_array()?;
    let mut models=Vec::new();
    let mut defaults=Vec::new();
    for model in data.iter().take(100){
        // Legacy picker responses may omit hidden/default metadata. Reject
        // malformed hidden flags rather than displaying uncertain entries.
        if model.get("hidden").is_some_and(|v|v.as_bool()!=Some(false)){continue}
        if let Some(id)=model["model"].as_str().filter(|s|valid_model(s)){
            if !models.iter().any(|x|x==id){models.push(id.to_owned());}
            if model["isDefault"].as_bool()==Some(true)&&!defaults.iter().any(|x|x==id){
                defaults.push(id.to_owned());
            }
        }
    }
    let default_model=if defaults.len()==1{defaults.pop()}else{None};
    Some(ModelCatalog{models,default_model})
}
fn catalog_json(models:Option<ModelCatalog>,include_null_default:bool)->Value{
    let mut out=match models{
        Some(ModelCatalog{models,default_model})=>{
            let mut v=json!({"models":models,"source":"vendor_catalog"});
            if default_model.is_some()||include_null_default{v["default_model"]=json!(default_model);}
            v
        }
        None=>json!({"models":[],"source":"unavailable"})
    };
    if include_null_default&&out.get("default_model").is_none(){out["default_model"]=Value::Null;}
    out
}
fn cursor_models(bytes:&[u8])->Option<Vec<String>>{
    // CLI's stable command is documented, but not a machine-readable schema.
    // Accept only a recognisable catalogue header & model-ID/list-label rows;
    // fail closed for novel format instead of guessing IDs from diagnostics.
    let text=std::str::from_utf8(bytes).ok()?;
    let mut header=false;let mut out=Vec::new();
    for raw in text.lines(){
        let line=raw.trim();
        if matches!(line.to_ascii_lowercase().as_str(),"available models:"|"available models"){header=true;continue}
        if !header||line.is_empty(){continue}
        let line=line.strip_prefix("- ").unwrap_or(line);
        if let Some((id,label))=line.split_once(" - "){
            if valid_model(id)&&!label.trim().is_empty()&&!label.chars().any(char::is_control)&&!out.iter().any(|x|x==id){out.push(id.into())}
        }else if (raw.starts_with("  ")||raw.starts_with("- "))&&valid_model(line)&&!out.iter().any(|x|x==line){
            out.push(line.into());
        }
        if out.len()>=100{break}
    }
    header.then_some(out)
}
async fn model_catalog(State(state):State<AppState>,headers:HeaderMap,ext:Ext,Json(req):Json<CatalogRequest>)->Result<Json<Value>,Response>{
    let engine=context(&state,&headers,ext).await?;
    if !req.confirmed{return Err(invalid())}
    if req.provider==Provider::Claude{return Ok(Json(json!({"models":vendor_aliases(req.provider),"source":"official_aliases"})))}
    #[cfg(not(any(unix,windows)))]
    {let _=engine;Err(unsupported())}
    #[cfg(windows)]
    {
        if req.provider!=Provider::Codex{return Err(unsupported())}
        let selection=req.selection.ok_or_else(invalid)?;
        let permit=engine.selector_slot.clone().try_acquire_owned().map_err(|_|conflict())?;
        let (binary,cwd,group)={
            // A status probe holds account_check until its process cleanup;
            // active account sign-in/chat operations own a Records slot.
            let _account=engine.account_check.try_lock().map_err(|_|conflict())?;
            let mut r=engine.lock();
            if r.catalog_active||r.account.as_ref().is_some_and(|a|a.active())||
                r.chats.values().any(|c|c.busy()){return Err(conflict())}
            let binary=r.binaries.get(&Provider::Codex)
                .filter(|b|b.selection==selection&&b.identity.valid()).cloned().ok_or_else(conflict)?;
            if cli_chat::capability(Provider::Codex,Some(&binary))!="text_only"{return Err(unsupported())}
            let dir=engine.provider_dir(Provider::Codex).map_err(|_|invalid())?;
            let cwd=cli_chat::disposable_cwd(&dir).map_err(|_|conflict())?;
            let group=match crate::ai_windows_exec::spawn_codex_app_server(&binary.identity.path,&dir,&cwd){
                Ok(group)=>group,Err(_)=>{let _=std::fs::remove_dir(&cwd);return Err(conflict())}
            };
            if !binary.identity.valid(){
                drop(group);let _=std::fs::remove_dir(&cwd);return Err(conflict());
            }
            r.catalog_active=true;
            (binary,cwd,group)
        };
        let e=engine.clone();
        let binding=binary.chat_account.clone();
        let (mut tx,rx)=oneshot::channel();
        let worker=tokio::spawn(async move{
            let _permit=permit;
            let result=crate::ai_local_exec::desktop_codex_rpc::catalog::windows_process(group,binding,tx.closed()).await;
            let _=std::fs::remove_dir(&cwd);
            let mut r=e.lock();
            // Like Chat/account, block a subsequent launch if the contained
            // child/descendants could not be confirmed gone.
            if !matches!(&result,Err("cleanup_failed")){r.catalog_active=false;}
            if matches!(&result,Err("changed"|"login_required")){r.account=None;}
            let _=tx.send(result);
        });
        let response=rx.await;let _=worker.await;
        crate::desktop_ai::authorize(&headers,&state).await?;
        if !binary.identity.valid()||!engine.lock().binaries.get(&Provider::Codex)
            .is_some_and(|b|b.selection==selection){return Err(conflict())}
        // Re-query account status rather than presenting a stale connected
        // picker when the bound account changed or is signed out.
        if matches!(&response,Ok(Err("changed"|"login_required"))){return Err(conflict())}
        if matches!(&response,Ok(Err("cleanup_failed"))){
            return Ok(Json(json!({"models":[],"default_model":null,"source":"unavailable","failure_reason":"cleanup_failed"})));
        }
        let models=response.ok().and_then(Result::ok).and_then(|body|codex_models(&body));
        Ok(Json(catalog_json(models,true)))
    }
    #[cfg(unix)]
    {
        // Preserve legacy project-mode catalog compatibility. The Windows
        // isolated Chat path above uses the account-bound restricted server.
        let binary=engine.lock().binaries.get(&req.provider)
            .filter(|b|b.identity.valid()&&req.selection.is_none_or(|s|s==b.selection))
            .cloned().ok_or_else(missing)?;
        let permit=engine.selector_slot.clone().try_acquire_owned().map_err(|_|conflict())?;
        let dir=engine.provider_dir(req.provider).map_err(|_|invalid())?;
        let mut cmd=command(&binary.identity.path,&dir,&dir);
        let models=if req.provider==Provider::Codex{
            cmd.args(["app-server","--listen","stdio://"]).stderr(std::process::Stdio::null());
            let group=crate::ai_local_exec::spawn_group(cmd).map_err(|_|invalid())?;
            let (tx,rx)=oneshot::channel();
            let worker=tokio::spawn(async move{let _permit=permit;crate::ai_local_exec::supervise_codex_catalog(group,tx).await});
            let response=rx.await;let _=worker.await;
            response.ok().and_then(Result::ok).and_then(|body|codex_models(&body))
        }else{
            cmd.arg("--list-models").stdin(std::process::Stdio::null());
            let group=crate::ai_local_exec::spawn_group(cmd).map_err(|_|invalid())?;
            let (tx,rx)=oneshot::channel();
            let worker=tokio::spawn(async move{let _permit=permit;crate::ai_local_exec::supervise_group(group,Duration::from_secs(15),tx,None).await});
            let response=rx.await;let _=worker.await;
            response.ok().and_then(Result::ok).filter(|o|o.exit_code==Some(0)).and_then(|o|cursor_models(&o.stdout))
                .map(|models|ModelCatalog{models,default_model:None})
        };
        crate::desktop_ai::authorize(&headers,&state).await?;
        if !binary.identity.valid()||!engine.lock().binaries.get(&req.provider).is_some_and(|b|b.selection==binary.selection){return Err(conflict())}
        Ok(Json(catalog_json(models,false)))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiscoverRequest { provider: Provider, path: PathBuf, confirmed: bool }
fn valid_model(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.as_bytes()[0].is_ascii_alphanumeric() &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:/".contains(&b))
}
fn valid_version(provider: Provider, s: &str) -> bool {
    if s.is_empty() || s.len()>128 || s.chars().any(char::is_control) { return false; }
    let lower=s.to_ascii_lowercase();
    let numeric=s.split_ascii_whitespace().any(|part| part.as_bytes().first().is_some_and(u8::is_ascii_digit) && part.contains('.'));
    numeric && match provider {
        Provider::Codex => lower.contains("codex"),
        Provider::Cursor => lower.contains("cursor") || s.as_bytes()[0].is_ascii_digit(),
        Provider::Claude => lower.contains("claude") || s.as_bytes()[0].is_ascii_digit(),
    }
}
#[cfg(unix)]
fn command(binary: &Path, dir:&Path, cwd:&Path) -> tokio::process::Command {
    use std::process::Stdio;
    let mut cmd=tokio::process::Command::new(binary);
    cmd.current_dir(cwd).env_clear().env("PATH","/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME",dir.join("home")).env("CODEX_HOME",dir.join("codex"))
        .env("XDG_CONFIG_HOME",dir.join("config")).env("XDG_CACHE_HOME",dir.join("cache"))
        .env("XDG_DATA_HOME",dir.join("data")).env("TMPDIR",dir.join("tmp"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}
async fn discover(State(state): State<AppState>, headers: HeaderMap, ext: Ext, Json(req): Json<DiscoverRequest>) -> Result<Json<Value>,Response> {
    let engine=context(&state,&headers,ext).await?;
    #[cfg(not(any(unix,windows)))]
    { let _=(engine,req); Err(unsupported()) }
    #[cfg(windows)]
    {
        if !req.confirmed||req.provider!=Provider::Codex{return Err(invalid())}
        let permit=engine.selector_slot.clone().try_acquire_owned().map_err(|_|conflict())?;
        if engine.lock().catalog_active{return Err(conflict())}
        let identity=binary_identity(req.provider,&req.path).map_err(|_|invalid())?;
        let dir=engine.provider_dir(req.provider).map_err(|_|invalid())?;
        let group=crate::ai_windows_exec::spawn_codex_probe(&identity.path,&dir,false).map_err(|_|invalid())?;
        let (tx,rx)=oneshot::channel();
        let worker=tokio::spawn(async move{let _permit=permit;crate::ai_windows_exec::supervise(group,Duration::from_secs(10),tx).await});
        let result=rx.await;let _=worker.await;
        let output=result.ok().and_then(Result::ok).filter(|o|o.exit_code==Some(0)).ok_or_else(invalid)?;
        let version=std::str::from_utf8(&output.stdout).map_err(|_|invalid())?.trim().to_string();
        if !valid_version(req.provider,&version)||!identity.valid(){return Err(invalid())}
        crate::desktop_ai::authorize(&headers,&state).await?;
        let mut records=engine.lock();
        if records.catalog_active||records.chats.values().any(|t|t.busy())||records.account.as_ref().is_some_and(|a|a.active()){return Err(conflict())}
        // Deliberate, explicitly confirmed re-verification may reset the
        // account binding; background status never changes the selection.
        records.binaries.insert(req.provider,Binary{identity:identity.clone(),version:version.clone(),selection:Uuid::new_v4(),chat_account:Default::default()});
        Ok(Json(json!({"provider":req.provider,"path":identity.path,"version":version,"run_supported":false,"available":true,"mode":req.provider.mode(),"streaming":false})))
    }
    #[cfg(unix)] {
        if !req.confirmed{return Err(invalid())}
        let identity=binary_identity(req.provider,&req.path).map_err(|_|invalid())?;
        let dir=engine.provider_dir(req.provider).map_err(|_|invalid())?;
        let mut cmd=command(&identity.path,&dir,&dir);
        cmd.arg("--version").stdin(std::process::Stdio::null());
        let group=crate::ai_local_exec::spawn_group(cmd).map_err(|_|invalid())?;
        let (tx,rx)=oneshot::channel();
        let worker=tokio::spawn(crate::ai_local_exec::supervise_group(group,Duration::from_secs(5),tx,None));
        let result=rx.await;
        let _=worker.await;
        let output=result.ok().and_then(Result::ok).filter(|o|o.exit_code==Some(0)).ok_or_else(invalid)?;
        let version=std::str::from_utf8(&output.stdout).map_err(|_|invalid())?.trim().to_string();
        if !valid_version(req.provider,&version) || !identity.valid() { return Err(invalid()); }
        let mut records=engine.lock();
        if records.catalog_active||records.chats.values().any(|t|t.busy())||records.account.as_ref().is_some_and(|a|a.active()){return Err(conflict())}
        records.binaries.insert(req.provider,Binary{identity:identity.clone(),version:version.clone(),selection:Uuid::new_v4(),chat_account:Default::default()});
        Ok(Json(json!({"provider":req.provider,"path":identity.path,"version":version,"run_supported":req.provider.run_supported(),"available":true,"mode":req.provider.mode(),"streaming":req.provider.mode()=="interactive"})))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest { provider: Provider }
async fn login(State(state): State<AppState>, headers: HeaderMap, ext: Ext, Json(req): Json<LoginRequest>) -> Result<Json<Value>,Response> {
    let engine=context(&state,&headers,ext).await?;
    #[cfg(not(unix))]
    { let _=(engine,req); Err(unsupported()) }
    #[cfg(unix)]
    {
        let binary=engine.lock().binaries.get(&req.provider).filter(|b|b.identity.valid()).cloned().ok_or_else(missing)?;
        let dir=engine.provider_dir(req.provider).map_err(|_|unsupported())?;
        // Advanced fallback only. Native ChatGPT authorization is preferred.
        Ok(Json(json!({"manual":true,"executable":binary.identity.path,"args":req.provider.login_args(),"cwd":dir,
            "env":{"PATH":"/usr/bin:/bin:/usr/sbin:/sbin","HOME":dir.join("home"),"CODEX_HOME":dir.join("codex"),
                "XDG_CONFIG_HOME":dir.join("config"),"XDG_CACHE_HOME":dir.join("cache"),"XDG_DATA_HOME":dir.join("data"),"TMPDIR":dir.join("tmp"),"CLAUDE_CONFIG_DIR":dir.join("config").join("claude")}})))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartRequest { provider: Provider, project_id: Uuid, model: String, prompt: String, mode: String, confirmed: bool }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResumeRequest { prompt: String, confirmed: bool }
fn valid_prompt(prompt:&str)->bool { !prompt.trim().is_empty() && prompt.len() <= MAX_PROMPT && !prompt.contains('\0') }
#[cfg(unix)]
fn parse_turn(output: crate::ai_local_exec::LocalOutput, expected_thread: Option<&str>) -> Option<(String,String)> {
    if output.exit_code != Some(0) { return None; }
    let mut thread=None;
    let mut answer=String::new();
    let mut completed=false;
    for line in output.stdout.split(|b|*b==b'\n').filter(|l|!l.is_empty()) {
        let event:Value=serde_json::from_slice(line).ok()?;
        if completed { return None; }
        match event["type"].as_str()? {
            "thread.started" => {
                let id=event["thread_id"].as_str()?;
                Uuid::parse_str(id).ok()?;
                if thread.is_some() || expected_thread.is_some_and(|e|e!=id) { return None; }
                thread=Some(id.to_string());
            }
            "item.completed" if event["item"]["type"]=="agent_message" => {
                let text=event["item"]["text"].as_str()?;
                if text.len().saturating_add(answer.len()).saturating_add(1)>MAX_ANSWER { return None; }
                if !answer.is_empty(){answer.push('\n');}
                // UI renders plain text. Never expose raw stdout/stderr,
                // reasoning, login output or executable events.
                answer.push_str(text);
            }
            "turn.completed" => completed=true,
            "turn.failed" | "error" => return None,
            _ => {}
        }
    }
    if !completed || answer.is_empty(){return None;}
    Some((thread?,answer))
}
async fn start(State(state): State<AppState>, headers:HeaderMap, ext:Ext, Json(req):Json<StartRequest>)->Result<Json<TaskView>,Response>{
    let engine=context(&state,&headers,ext).await?;
    if !req.confirmed||req.mode!=req.provider.mode()||!(valid_model(&req.model)||req.model==VENDOR_DEFAULT)||!valid_prompt(&req.prompt){return Err(invalid());}
    launch(engine,req.provider,req.project_id,req.model,req.prompt,None,None).map(Json)
}
async fn resume(State(state):State<AppState>,headers:HeaderMap,ext:Ext,RoutePath(id):RoutePath<Uuid>,Json(req):Json<ResumeRequest>)->Result<Json<TaskView>,Response>{
    let engine=context(&state,&headers,ext).await?;
    if !req.confirmed||!valid_prompt(&req.prompt){return Err(invalid());}
    let (provider,project,model,thread,binary)={
        let records=engine.lock();
        let task=records.tasks.get(&id).filter(|t|t.view.can_resume&&t.view.state=="completed").ok_or_else(conflict)?;
        (task.view.provider,task.view.project_id,task.view.model.clone(),task.thread.clone().ok_or_else(conflict)?,task.binary.clone())
    };
    launch(engine,provider,project,model,req.prompt,Some(thread),Some(binary)).map(Json)
}
fn launch(engine:Arc<DesktopAgents>,provider:Provider,project_id:Uuid,model:String,prompt:String,thread:Option<String>,expected_binary:Option<Identity>)->Result<TaskView,Response>{
    if !provider.run_supported(){return Err(unsupported());}
    #[cfg(not(unix))]
    { let _=(engine,project_id,model,prompt,thread,expected_binary); Err(unsupported()) }
    #[cfg(unix)] {
        let mut records=engine.lock();
        if records.tasks.len()>=MAX_RECORDS || records.tasks.values().any(|t|matches!(t.view.state,"running"|"cancelling"|"cleanup_failed")){return Err(conflict());}
        let project=records.projects.get(&project_id).ok_or_else(missing)?.clone();
        let identity=engine.project_identity(&project.identity.path).map_err(|_|conflict())?;
        if identity!=project.identity{return Err(conflict());}
        let binary=records.binaries.get(&provider).filter(|b|b.identity.valid()).ok_or_else(missing)?.clone();
        if expected_binary.is_some_and(|id|id!=binary.identity){return Err(conflict());}
        let dir=engine.provider_dir(provider).map_err(|_|invalid())?;
        if provider!=Provider::Codex {
            let id=Uuid::new_v4();
            let session=if provider==Provider::Claude {
                Some(thread.clone().unwrap_or_else(||Uuid::new_v4().to_string()))
            }else{None};
            // Real vendor UI in its own terminal. Ask/plan mode is a
            // starting mode, NOT a claim of independent OS confinement.
            // No auto-confirm, trust, force, skip-permissions, MCP or cloud
            // flags. The interactive operator handles all vendor prompts.
            let args=match provider {
                Provider::Cursor=>{let mut args=vec!["--mode=ask".to_string()];if model!=VENDOR_DEFAULT{args.extend(["--model".into(),model.clone()]);}args},
                Provider::Claude=>{
                    let mut args=vec!["--permission-mode".into(),"plan".into(),"--no-chrome".into()];
                    if model!=VENDOR_DEFAULT{args.extend(["--model".into(),model.clone()]);}
                    args.push(if thread.is_some(){"--resume".into()}else{"--session-id".into()});
                    args.push(session.clone().ok_or_else(invalid)?);
                    args
                }
                Provider::Codex=>unreachable!(),
            };
            // Initial prompt is NOT delivered automatically: avoids sending
            // text into a login or permission dialog. User manually presses
            // Send task / types in the vendor terminal when ready.
            let _=prompt;
            let tui=Arc::new(terminal::Tui::new());
            let view=TaskView{id,provider,project_id,model,state:"running",answer:None,can_resume:false,mode:"interactive"};
            let completion=engine.clone();
            let completion_session=session.clone();
            terminal::launch(&binary.identity.path,&args,&identity.path,&dir,tui.clone(),move|state|{
                if let Some(task)=completion.lock().tasks.get_mut(&id){
                    task.view.state=state;
                    task.view.can_resume=state=="completed"&&completion_session.is_some();
                    task.thread=completion_session;
                }
            }).map_err(|_|invalid())?;
            records.tasks.insert(id,Task{view:view.clone(),cancel:None,thread:session,binary:binary.identity,terminal:Some(tui)});
            drop(records);
            return Ok(view);
        }
        let mut cmd=command(&binary.identity.path,&dir,&identity.path);
        cmd.args(["--ask-for-approval","never","exec","--ignore-user-config","--json","--sandbox","read-only","--skip-git-repo-check"]);
        if model!=VENDOR_DEFAULT{cmd.args(["--model",&model]);}
        if let Some(ref session)=thread {cmd.args(["resume",session]);}
        cmd.arg("-");
        // Bounded output and process group supervision. A disconnected UI
        // can reattach by polling; user cancel requests cleanup immediately.
        let group=crate::ai_local_exec::spawn_group(cmd).map_err(|_|invalid())?;
        let id=Uuid::new_v4();
        let view=TaskView{id,provider,project_id,model,state:"running",answer:None,can_resume:false,mode:"read_only"};
        let (cancel_tx,cancel_rx)=oneshot::channel();
        records.tasks.insert(id,Task{view:view.clone(),cancel:Some(cancel_tx),thread:None,binary:binary.identity,terminal:None});
        drop(records);
        tokio::spawn(async move {
            let (tx,rx)=oneshot::channel();
            let worker=tokio::spawn(crate::ai_local_exec::supervise_group_with_cancel(group,DEADLINE,tx,Some(prompt.into_bytes()),Some(cancel_rx)));
            let result=rx.await;
            let joined=worker.await.is_ok();
            if let Some(task)=engine.lock().tasks.get_mut(&id) {
                task.cancel=None;
                if !joined {task.view.state="cleanup_failed";}
                else {match result {
                    Ok(Err("Local command cancelled"))=>task.view.state="cancelled",
                    Ok(Err("Local command timed out"))=>task.view.state="timeout",
                    Ok(Err("Local process group cleanup could not be verified"|"Local process group cleanup failed"|"Local command cleanup failed"))|Err(_)=>task.view.state="cleanup_failed",
                    Ok(Ok(output)) if task.view.state!="cancelling"=>{
                        if let Some((session,answer))=parse_turn(output,thread.as_deref()){
                            task.view.state="completed";task.view.answer=Some(answer);task.view.can_resume=true;task.thread=Some(session);
                        }else{task.view.state="failed";}
                    }
                    Ok(Ok(_))=>task.view.state="cancelled",
                    _=>task.view.state="failed",
                }}
            };
        });
        Ok(view)
    }
}
async fn status(State(state):State<AppState>,headers:HeaderMap,ext:Ext,RoutePath(id):RoutePath<Uuid>)->Result<Json<Value>,Response>{
    let engine=context(&state,&headers,ext).await?;
    let records=engine.lock();
    if let Some(chat)=records.chats.get(&id){return Ok(Json(chat.view()))}
    let result=records.tasks.get(&id).map(|t|Json(json!(t.view))).ok_or_else(missing);
    result
}
async fn cancel(State(state):State<AppState>,headers:HeaderMap,ext:Ext,RoutePath(id):RoutePath<Uuid>)->Result<Json<Value>,Response>{
    let engine=context(&state,&headers,ext).await?;
    let mut records=engine.lock();
    if let Some(chat)=records.chats.get_mut(&id){return Ok(Json(chat.stop()))}
    let task=records.tasks.get_mut(&id).ok_or_else(missing)?;
    if let Some(tx)=task.cancel.take(){task.view.state="cancelling";let _=tx.send(());}
    if task.view.state=="running"{if let Some(tui)=&task.terminal{task.view.state="cancelling";tui.cancel();}}
    Ok(Json(json!(task.view)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameRequest { offset:u64 }
async fn terminal_frame(State(state):State<AppState>,headers:HeaderMap,ext:Ext,RoutePath(id):RoutePath<Uuid>,Query(req):Query<FrameRequest>)->Result<Json<terminal::Frame>,Response>{
    let engine=context(&state,&headers,ext).await?;
    let tui=engine.lock().tasks.get(&id).and_then(|t|t.terminal.clone()).ok_or_else(missing)?;
    Ok(Json(tui.frame(req.offset)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputRequest { text:String }
async fn terminal_input(State(state):State<AppState>,headers:HeaderMap,ext:Ext,RoutePath(id):RoutePath<Uuid>,Json(req):Json<InputRequest>)->Result<Json<Value>,Response>{
    let engine=context(&state,&headers,ext).await?;
    let tui=engine.lock().tasks.get(&id).filter(|t|t.view.state=="running").and_then(|t|t.terminal.clone()).ok_or_else(conflict)?;
    if !tui.input(req.text){return Err(conflict());}
    Ok(Json(json!({"accepted":true})))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_is_not_a_flag_and_prompt_is_bounded(){
        assert!(valid_model("gpt-6.2"));
        for invalid in ["","--dangerously-bypass-approvals-and-sandbox","x\ny","foo bar"] {assert!(!valid_model(invalid));}
        assert!(!valid_prompt(&"a".repeat(MAX_PROMPT+1)));
    }
    #[test]
    fn no_unverified_headless_adapters(){
        assert_eq!(Provider::Cursor.mode(),"interactive");
        assert_eq!(Provider::Claude.mode(),"interactive");
        assert_eq!(Provider::Codex.mode(),"read_only");
    }
    #[cfg(unix)]
    #[test]
    fn only_completed_thread_answer_is_exposed(){
        let session=Uuid::new_v4().to_string();
        let output=||crate::ai_local_exec::LocalOutput{exit_code:Some(0),stdout:format!(
            "{{\"type\":\"thread.started\",\"thread_id\":\"{}\"}}\n{{\"type\":\"item.completed\",\"item\":{{\"type\":\"reasoning\",\"text\":\"PRIVATE\"}}}}\n{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"OK\"}}}}\n{{\"type\":\"turn.completed\"}}\n",session).into_bytes(),stderr:b"secret".to_vec()};
        assert_eq!(parse_turn(output(),Some(&session)),Some((session.clone(),"OK".into())));
        assert!(parse_turn(output(),Some("other")).is_none());
        let mut incomplete=output();incomplete.stdout.truncate(40);assert!(parse_turn(incomplete,None).is_none());
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn actual_fake_cli_environment_and_cancellation(){
        use std::os::unix::fs::PermissionsExt;
        let root=std::env::temp_dir().join(format!("winkterm-agents-{}",Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let app=root.join("app");std::fs::create_dir(&app).unwrap();
        let project=root.join("project");std::fs::create_dir(&project).unwrap();
        let engine=Arc::new(DesktopAgents::new(&app).unwrap());
        let identity=engine.project_identity(&project).unwrap();
        let id=Uuid::new_v4();
        let path=root.join("codex");
        std::fs::write(&path,"#!/bin/sh\nset -eu\ntest \"$1\" = --ask-for-approval\ntest \"$2\" = never\ntest \"$3\" = exec\ntest \"$4\" = --ignore-user-config\ntest \"$5\" = --json\ntest \"$6\" = --sandbox\ntest \"$7\" = read-only\ntest \"${OPENAI_API_KEY-unset}\" = unset\ntest \"${SSH_AUTH_SOCK-unset}\" = unset\ntest \"$(cat)\" = test\n(while [ ! -f release ]; do sleep 0.05; done; printf bad > late) &\nprintf ready > ready\nwait\n").unwrap();
        std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o700)).unwrap();
        {
            let mut r=engine.lock();
            r.projects.insert(id,Project{identity,view:ProjectView{id,path:project.to_string_lossy().into_owned()}});
            r.binaries.insert(Provider::Codex,Binary{identity:Identity::capture(&path,true).unwrap(),version:"codex-cli 1.0".into(),selection:Uuid::new_v4(),chat_account:Default::default()});
        }
        let task=launch(engine.clone(),Provider::Codex,id,"test".into(),"test".into(),None,None).map_err(|_|"launch").unwrap();
        tokio::time::timeout(Duration::from_secs(3),async{
            while !project.join("ready").exists(){tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.unwrap();
        {
            let mut r=engine.lock();let t=r.tasks.get_mut(&task.id).unwrap();t.view.state="cancelling";t.cancel.take().unwrap().send(()).unwrap();
        }
        tokio::time::timeout(Duration::from_secs(5),async{
            loop{if engine.lock().tasks[&task.id].view.state=="cancelled"{break;}tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.unwrap();
        std::fs::write(project.join("release"),b"release").unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!project.join("late").exists());
        // Replaced project or startup hooks must not be reused.
        std::fs::create_dir(project.join(".codex")).unwrap();
        assert!(engine.project_identity(&project).is_err());
        assert!(launch(engine,Provider::Codex,id,"test".into(),"test".into(),None,None).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test,unix))]
mod selector_tests {
    use super::*;
    #[test]fn catalog_rejects_diagnostics_duplicates_hidden_and_flags(){
        assert_eq!(codex_models(&json!({"data":[{"model":"model-1"},{"model":"model-1","isDefault":true},{"model":"hidden","hidden":true,"isDefault":true},{"model":"--flag"},{"id":"guessed"},{"model":"malformed","hidden":"false"}]})).unwrap(),
            ModelCatalog{models:vec!["model-1".to_string()],default_model:Some("model-1".to_string())});
        assert_eq!(codex_models(&json!({"data":[{"model":"one","isDefault":true},{"model":"two","isDefault":true}]})).unwrap().default_model,None);
        assert!(codex_models(&json!({"error":"not a catalog"})).is_none());
        assert_eq!(cursor_models(b"Available models:\nmodel-2 - A model\n--flag - Bad\nmodel-2 - Duplicate\n").unwrap(),vec!["model-2".to_string()]);
        assert!(cursor_models(b"Error - Not authenticated\n").is_none());
    }
    #[test]fn native_selection_only_validates_exact_path_without_trust_or_execution(){
        use std::os::unix::fs::{PermissionsExt,symlink};
        let root=std::env::temp_dir().join(format!("selector-fixture-{}",Uuid::new_v4()));
        let app=root.join("app");std::fs::create_dir_all(&app).unwrap();
        let engine=DesktopAgents::new(&app).unwrap();
        let bin=root.join("bin");std::fs::create_dir_all(&bin).unwrap();
        let cli=bin.join("codex");std::fs::write(&cli,"fixture").unwrap();std::fs::set_permissions(&cli,std::fs::Permissions::from_mode(0o700)).unwrap();
        let wrong=bin.join("agent");symlink(&cli,&wrong).unwrap();
        let none=Vec::<PathBuf>::new();assert!(candidates_in(Provider::Codex,none).is_empty());
        let second=root.join("other-bin");std::fs::create_dir(&second).unwrap();
        let second_cli=second.join("codex");std::fs::write(&second_cli,"fixture 2").unwrap();std::fs::set_permissions(&second_cli,std::fs::Permissions::from_mode(0o700)).unwrap();
        let list=candidates_in(Provider::Codex,[bin.clone(),bin.clone(),second]);
        assert_eq!(list,vec![cli.canonicalize().unwrap().to_str().unwrap().to_string(),second_cli.canonicalize().unwrap().to_str().unwrap().to_string()]);
        assert!(candidates_in(Provider::Cursor,[bin.clone()]).is_empty());
        assert!(selected_path(&engine,&PickKind::Executable,Some(Provider::Codex),cli.to_str().unwrap().as_bytes()).is_ok());
        assert!(selected_path(&engine,&PickKind::Executable,Some(Provider::Cursor),wrong.to_str().unwrap().as_bytes()).is_err());
        assert!(selected_path(&engine,&PickKind::Executable,Some(Provider::Codex),b"codex").is_err());
        assert!(selected_path(&engine,&PickKind::Project,None,app.to_str().unwrap().as_bytes()).is_err());
        {let records=engine.lock();assert!(records.binaries.is_empty()&&records.projects.is_empty());}
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
#[test]
fn windows_cursor_launcher_metadata_never_executes_or_accepts_other_names(){
    let home=std::env::temp_dir().join(format!("cursor-launcher-{}",Uuid::new_v4()));
    let dir=home.join("AppData/Local/cursor-agent");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("agent.cmd"),"not executed").unwrap();
    std::fs::write(dir.join("cursor-agent.cmd"),"not executed").unwrap();
    std::fs::write(dir.join("agent.ps1"),"not executed").unwrap();
    std::fs::write(dir.join("agent.exe"),"not executed").unwrap();
    let found=windows_cursor_candidates(dir.parent());
    assert_eq!(found.len(),2);
    assert!(found[0].ends_with("agent.cmd")&&found[1].ends_with("cursor-agent.cmd"));
    #[cfg(windows)] assert!(!found[0].starts_with(r"\\?\"));
    assert!(windows_cursor_candidates(None).is_empty());
    assert!(windows_cursor_candidates(Some(Path::new("."))).is_empty());
    #[cfg(windows)]{
        assert!(candidates(Provider::Cursor,Some(&home)).is_empty());
        assert!(!Provider::Cursor.chat_supported()&&!Provider::Cursor.run_supported());
    }
    std::fs::remove_dir_all(home).unwrap();
}
