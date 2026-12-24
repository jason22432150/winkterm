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
        match self { Self::Codex => &["codex"], Self::Cursor => &["cursor-agent", "agent"], Self::Claude => &["claude"] }
    }
    fn key(self) -> &'static str { match self { Self::Codex => "codex", Self::Cursor => "cursor", Self::Claude => "claude" } }
    fn run_supported(self) -> bool {
        cfg!(any(target_os="linux",target_os="macos"))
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
struct Binary { identity: Identity, version: String }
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
    projects: HashMap<Uuid, Project>, binaries: HashMap<Provider, Binary>, tasks: HashMap<Uuid, Task>,
}
pub struct DesktopAgents {
    root: PathBuf,
    real_home: Option<PathBuf>,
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
        let real_home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
            .and_then(|value| PathBuf::from(value).canonicalize().ok());
        Ok(Self { root, real_home, records: Mutex::new(Records::default()) })
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Records> {
        self.records.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn provider_dir(&self, provider: Provider) -> anyhow::Result<PathBuf> {
        anyhow::ensure!(cfg!(unix), "Native CLI bridge unavailable");
        private_dir(&self.root)?;
        let dir = self.root.join(provider.key());
        private_dir(&dir)?;
        for child in ["home", "config", "cache", "data", "tmp", "codex"] { private_dir(&dir.join(child))?; }
        if provider==Provider::Claude { private_dir(&dir.join("config").join("claude"))?; }
        Ok(dir)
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
        .route("/api/desktop-ai/agents/project", post(project))
        .route("/api/desktop-ai/agents/discover", post(discover))
        .route("/api/desktop-ai/agents/login", post(login))
        .route("/api/desktop-ai/agents/start", post(start))
        .route("/api/desktop-ai/agents/{id}", get(status))
        .route("/api/desktop-ai/agents/{id}/resume", post(resume))
        .route("/api/desktop-ai/agents/{id}/cancel", post(cancel))
        .route("/api/desktop-ai/agents/{id}/terminal", get(terminal_frame))
        .route("/api/desktop-ai/agents/{id}/input", post(terminal_input))
        .layer(DefaultBodyLimit::max(16 * 1024))
}
// Listing checks only named executable files in explicit absolute PATH entries.
 // It never executes a candidate until the user confirms its displayed path.
fn candidates(provider:Provider)->Vec<String>{
    if !provider.run_supported(){return Vec::new()}
    let mut dirs=vec![PathBuf::from("/opt/homebrew/bin"),PathBuf::from("/usr/local/bin"),PathBuf::from("/usr/bin")];
    if let Some(path)=std::env::var_os("PATH"){dirs.extend(std::env::split_paths(&path).take(48).filter(|p|p.is_absolute()));}
    let mut out=Vec::new();
    for dir in dirs{
        for name in provider.names(){
            let path=dir.join(name);
            if let Ok(id)=Identity::capture(&path,true){
                if id.path.file_name().and_then(|n|n.to_str()).is_some_and(|n|provider.names().contains(&n)){
                    let text=path.to_string_lossy().into_owned();if !out.contains(&text){out.push(text);}
                    if out.len()>=8{return out}
                }
            }
        }
    }
    out
}
async fn list(State(state): State<AppState>, headers: HeaderMap, ext: Ext) -> Result<Json<Value>, Response> {
    let engine = context(&state,&headers,ext).await?;
    let records = engine.lock();
    let providers: Vec<_> = [Provider::Codex,Provider::Cursor,Provider::Claude].into_iter().map(|p| {
        let binary = records.binaries.get(&p).filter(|b| b.identity.valid());
        json!({"provider":p,"names":p.names(),"available":binary.is_some(),
            "version":binary.map(|b|&b.version),"path":binary.map(|b|&b.identity.path),"candidates":candidates(p),
            "run_supported":p.run_supported(),"mode":p.mode(),"streaming":p.mode()=="interactive"})
    }).collect();
    Ok(Json(json!({"providers":providers,"projects":records.projects.values().map(|p|&p.view).collect::<Vec<_>>(),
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
    #[cfg(not(unix))]
    { let _=(engine,req); Err(unsupported()) }
    #[cfg(unix)] {
        if !req.confirmed || !req.path.file_name().and_then(|n|n.to_str()).is_some_and(|name|req.provider.names().contains(&name)) { return Err(invalid()); }
        let identity=Identity::capture(&req.path,true).map_err(|_|invalid())?;
        // No symlink to a differently named executable. Paths chosen by the
        // local operator are trusted binaries, not cryptographically attested.
        if !identity.path.file_name().and_then(|n|n.to_str()).is_some_and(|name|req.provider.names().contains(&name)) { return Err(invalid()); }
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
        engine.lock().binaries.insert(req.provider,Binary{identity:identity.clone(),version:version.clone()});
        Ok(Json(json!({"provider":req.provider,"path":identity.path,"version":version,"run_supported":req.provider.run_supported(),"available":true,"mode":req.provider.mode(),"streaming":req.provider.mode()=="interactive"})))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest { provider: Provider }
async fn login(State(state): State<AppState>, headers: HeaderMap, ext: Ext, Json(req): Json<LoginRequest>) -> Result<Json<Value>,Response> {
    let engine=context(&state,&headers,ext).await?;
    let binary=engine.lock().binaries.get(&req.provider).filter(|b|b.identity.valid()).cloned().ok_or_else(missing)?;
    let dir=engine.provider_dir(req.provider).map_err(|_|unsupported())?;
    // Login is deliberately manual in a trusted terminal; no tokens/status,
    // no auto-opening browser, no inherited home or credentials.
    Ok(Json(json!({"manual":true,"executable":binary.identity.path,"args":req.provider.login_args(),"cwd":dir,
        "env":{"PATH":"/usr/bin:/bin:/usr/sbin:/sbin","HOME":dir.join("home"),"CODEX_HOME":dir.join("codex"),
            "XDG_CONFIG_HOME":dir.join("config"),"XDG_CACHE_HOME":dir.join("cache"),"XDG_DATA_HOME":dir.join("data"),"TMPDIR":dir.join("tmp"),"CLAUDE_CONFIG_DIR":dir.join("config").join("claude")}})))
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
    if !req.confirmed||req.mode!=req.provider.mode()||!valid_model(&req.model)||!valid_prompt(&req.prompt){return Err(invalid());}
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
                Provider::Cursor=>vec!["--mode=ask".to_string(),"--model".into(),model.clone()],
                Provider::Claude=>{
                    let mut args=vec!["--permission-mode".into(),"plan".into(),"--model".into(),model.clone(),"--no-chrome".into()];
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
        cmd.args(["--ask-for-approval","never","exec","--ignore-user-config","--json","--sandbox","read-only","--skip-git-repo-check","--model",&model]);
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
async fn status(State(state):State<AppState>,headers:HeaderMap,ext:Ext,RoutePath(id):RoutePath<Uuid>)->Result<Json<TaskView>,Response>{
    let engine=context(&state,&headers,ext).await?;
    let result=engine.lock().tasks.get(&id).map(|t|Json(t.view.clone())).ok_or_else(missing);
    result
}
async fn cancel(State(state):State<AppState>,headers:HeaderMap,ext:Ext,RoutePath(id):RoutePath<Uuid>)->Result<Json<TaskView>,Response>{
    let engine=context(&state,&headers,ext).await?;
    let mut records=engine.lock();
    let task=records.tasks.get_mut(&id).ok_or_else(missing)?;
    if let Some(tx)=task.cancel.take(){task.view.state="cancelling";let _=tx.send(());}
    if task.view.state=="running"{if let Some(tui)=&task.terminal{task.view.state="cancelling";tui.cancel();}}
    Ok(Json(task.view.clone()))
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
            r.binaries.insert(Provider::Codex,Binary{identity:Identity::capture(&path,true).unwrap(),version:"codex-cli 1.0".into()});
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
