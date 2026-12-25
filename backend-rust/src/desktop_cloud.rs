//! Desktop-only Cursor Cloud Agents v1. Only narrow, typed operations are exposed.
//! Reference: https://docs.grok.com/build/agents-window/cloud-agent/api/endpoints
use crate::{
    desktop_ai::{authorize, DesktopSecrets},
    server::AppState,
};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Extension, Json, Router,
};
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use uuid::Uuid;
use zeroize::Zeroizing;
const ROOT: &str = "https://api.cursor.com/v1";
const KEY: &str = "cursor-cloud";
const TTL: Duration = Duration::from_secs(120);
type ErrCode = (StatusCode, &'static str);
type Out<T> = Result<T, ErrCode>;
const BAD: ErrCode = (StatusCode::BAD_REQUEST, "invalid_input");
const UP: ErrCode = (StatusCode::BAD_GATEWAY, "provider_response");
const STORE: ErrCode = (StatusCode::SERVICE_UNAVAILABLE, "credential_store");
const BUSY: ErrCode = (StatusCode::TOO_MANY_REQUESTS, "busy");
const EXPIRED: ErrCode = (StatusCode::CONFLICT, "preview_expired");
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Launch {
    repo: String,
    branch: String,
    prompt: String,
    model: Option<String>,
}
fn atom(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}
fn repo_ok(s: &str) -> bool {
    // Require exact canonical HTTPS origin and safe path components; don't fetch repo URLs.
    [
        "https://github.com/",
        "https://origin.cursor.com/",
        "https://gitlab.com/",
        "https://bitbucket.org/",
    ]
    .iter()
    .any(|prefix| {
        let Some(path) = s.strip_prefix(prefix) else {
            return false;
        };
        let parts: Vec<_> = path.split('/').collect();
        (2..=8).contains(&parts.len())
            && (*prefix == "https://gitlab.com/" || parts.len() == 2)
            && parts.iter().all(|p| {
                atom(p)
                    && !p.starts_with('.')
                    && !p.ends_with('.')
                    && !p.eq_ignore_ascii_case(".git")
            })
    })
}
fn branch_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 240
        && !s.starts_with('-')
        && !s.contains("..")
        && !s.ends_with('.')
        && s.split('/')
            .all(|w| atom(w) && !w.starts_with('.') && !w.ends_with(".lock"))
}
fn model_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-:/".contains(&b))
}
fn safe_id(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix)
        .is_some_and(|id| id.len() == 36 && Uuid::parse_str(id).is_ok())
}
fn clean(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(u32::from(*c),0x202a..=0x202e|0x2066..=0x2069))
        .take(max)
        .collect()
}
fn task_url(id: &str) -> Out<String> {
    if !safe_id(id, "bc-") {
        return Err(BAD);
    }
    Ok(format!("https://cursor.com/agents/{id}"))
}
// Navigation in the privileged webview remains locked to loopback. Never
// accept a URL/command/path from a caller; explicitly open the user's browser.
async fn open_task(id: &str) -> Out<Value> {
    let url = task_url(id)?;
    open_native_browser(url).await
}
// Private callers provide their own strict URL validators; not an HTTP URL opener.
pub(crate) async fn open_native_browser(url: String) -> Out<Value> {
    let unavailable = (StatusCode::SERVICE_UNAVAILABLE, "browser_unavailable");
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        #[cfg(target_os = "macos")]
        let bin = "/usr/bin/open";
        #[cfg(target_os = "linux")]
        let bin = "/usr/bin/xdg-open";
        let mut cmd = tokio::process::Command::new(bin);
        cmd.env_clear().env("PATH", "/usr/bin:/bin");
        for k in [
            "HOME",
            "USER",
            "LANG",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "XDG_CURRENT_DESKTOP",
            "XAUTHORITY",
        ] {
            if let Some(v) = std::env::var_os(k) {
                cmd.env(k, v);
            }
        }
        let status = tokio::time::timeout(
            Duration::from_secs(6),
            cmd.arg(url)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .status(),
        )
        .await
        .map_err(|_| unavailable)?
        .map_err(|_| unavailable)?;
        if !status.success() {
            return Err(unavailable);
        }
    }
    #[cfg(windows)]
    {
        // No shell or PATH lookup: pass a constant verb and fixed HTTPS URL to ShellExecuteW.
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                op: *const u16,
                file: *const u16,
                params: *const u16,
                dir: *const u16,
                show: i32,
            ) -> isize;
        }
        let ok = tokio::task::spawn_blocking(move || {
            let verb: Vec<u16> = "open".encode_utf16().chain([0]).collect();
            let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
            unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    verb.as_ptr(),
                    target.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    1,
                ) > 32
            }
        })
        .await
        .map_err(|_| unavailable)?;
        if !ok {
            return Err(unavailable);
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = url;
        return Err(unavailable);
    }
    #[allow(unreachable_code)]
    Ok(json!({"opened":true}))
}
impl Launch {
    fn valid(&self) -> bool {
        repo_ok(&self.repo)
            && branch_ok(&self.branch)
            && !self.prompt.trim().is_empty()
            && self.prompt.len() <= 8192
            && !self.prompt.contains('\0')
            && self.model.as_deref().is_none_or(model_ok)
    }
    fn payload(&self, id: &str) -> Value {
        let mut p = json!({"agentId":id,"prompt":{"text":self.prompt},"repos":[{"url":self.repo,"startingRef":self.branch}],"autoCreatePR":false,"workOnCurrentBranch":false});
        if let Some(m) = &self.model {
            p["model"] = json!({"id":m});
        }
        p
    }
}
#[derive(Default)]
struct Pending(HashMap<String, (Instant, [u8; 32], Launch)>);
impl Pending {
    fn put(&mut self, x: Launch, fp: [u8; 32], now: Instant) -> Out<String> {
        self.0.retain(|_, (t, _, _)| now.duration_since(*t) < TTL);
        if self.0.len() >= 32 {
            return Err(BUSY);
        }
        let id = Uuid::new_v4().to_string();
        self.0.insert(id.clone(), (now, fp, x));
        Ok(id)
    }
    fn take(&mut self, id: &str, fp: [u8; 32], now: Instant) -> Out<Launch> {
        let (t, f, x) = self.0.remove(id).ok_or(EXPIRED)?;
        if f != fp || now.duration_since(t) >= TTL {
            return Err(EXPIRED);
        }
        Ok(x)
    }
}
pub struct DesktopCloud {
    secrets: Arc<DesktopSecrets>,
    client: Option<Client>,
    pending: Mutex<Pending>,
    slots: Semaphore,
    #[cfg(test)]
    mock_key: Option<String>,
    #[cfg(test)]
    mock_root: Option<String>,
}
impl DesktopCloud {
    pub fn new(secrets: Arc<DesktopSecrets>) -> Self {
        Self {
            secrets,
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .connect_timeout(Duration::from_secs(7))
                .timeout(Duration::from_secs(35))
                .build()
                .ok(),
            pending: Default::default(),
            slots: Semaphore::new(4),
            #[cfg(test)]
            mock_key: None,
            #[cfg(test)]
            mock_root: None,
        }
    }
    async fn api(&self, method: Method, path: &str, key: &str, body: Option<Value>) -> Out<Value> {
        let root = ROOT;
        #[cfg(test)]
        let root = self.mock_root.as_deref().unwrap_or(root);
        let mut req = self
            .client
            .as_ref()
            .ok_or(UP)?
            .request(method, format!("{root}/{path}"))
            .bearer_auth(key);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let mut res = req
            .send()
            .await
            .map_err(|_| (StatusCode::BAD_GATEWAY, "provider_unreachable"))?;
        if !res.status().is_success() {
            return Err(match res.status().as_u16() {
                401 | 403 => (StatusCode::FORBIDDEN, "provider_denied"),
                404 => (StatusCode::NOT_FOUND, "provider_not_found"),
                409 => (StatusCode::CONFLICT, "provider_conflict"),
                429 => (StatusCode::TOO_MANY_REQUESTS, "provider_rate_limit"),
                _ => UP,
            });
        }
        let mut buf = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| UP)? {
            if buf.len() + chunk.len() > 1024 * 1024 {
                return Err(UP);
            }
            buf.extend_from_slice(&chunk);
        }
        let v = serde_json::from_slice(&buf).map_err(|_| UP)?;
        Ok(v)
    }
    async fn key(&self) -> Out<Option<Zeroizing<String>>> {
        #[cfg(test)]
        if let Some(key) = &self.mock_key {
            return Ok(Some(Zeroizing::new(key.clone())));
        }
        let store = self.secrets.clone();
        tokio::task::spawn_blocking(move || store.get(KEY))
            .await
            .map_err(|_| STORE)?
            .map_err(|_| STORE)
    }
    async fn dispatch(&self, op: &str, b: &[u8]) -> Out<Value> {
        let _permit = self.slots.try_acquire().map_err(|_| BUSY)?;
        if op == "open-task" {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Open {
                agent: String,
            }
            return open_task(&serde_json::from_slice::<Open>(b).map_err(|_| BAD)?.agent).await;
        }
        if op == "save-key" {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct K {
                key: String,
            }
            let k = Zeroizing::new(serde_json::from_slice::<K>(b).map_err(|_| BAD)?.key);
            if !(12..=2048).contains(&k.len()) || !k.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(BAD);
            }
            let store = self.secrets.clone();
            tokio::task::spawn_blocking(move || store.set(KEY, &k))
                .await
                .map_err(|_| STORE)?
                .map_err(|_| STORE)?;
            self.pending.lock().map_err(|_| STORE)?.0.clear();
            return Ok(json!({"configured":true}));
        }
        if op == "forget-key" {
            let store = self.secrets.clone();
            tokio::task::spawn_blocking(move || store.delete(KEY))
                .await
                .map_err(|_| STORE)?
                .map_err(|_| STORE)?;
            self.pending.lock().map_err(|_| STORE)?.0.clear();
            return Ok(json!({"configured":false}));
        }
        let key = self.key().await?;
        if op == "key-status" {
            return Ok(json!({"configured":key.is_some()}));
        }
        let key = key.ok_or((StatusCode::PRECONDITION_REQUIRED, "missing_key"))?;
        let fp: [u8; 32] = Sha256::digest(key.as_bytes()).into();
        let v: Value = serde_json::from_slice(b).map_err(|_| BAD)?;
        let a = v["agent"].as_str().unwrap_or("");
        let r = v["run"].as_str().unwrap_or("");
        let output = match op {
            "models" => {
                let raw = self.api(Method::GET, "models", &key, None).await?;
                json!({"items":items(&raw)?.iter().filter_map(|i|i["id"].as_str().filter(|id|model_ok(id))).take(256).collect::<Vec<_>>()})
            }
            "repositories" => {
                let raw = self.api(Method::GET, "repositories", &key, None).await?;
                json!({"items":items(&raw)?.iter().filter_map(|i|i["url"].as_str().filter(|u|repo_ok(u))).take(500).collect::<Vec<_>>()})
            }
            "agents" => {
                let raw = self
                    .api(
                        Method::GET,
                        "agents?limit=50&includeArchived=false",
                        &key,
                        None,
                    )
                    .await?;
                json!({"items":items(&raw)?.iter().filter_map(agent_view).take(50).collect::<Vec<_>>()})
            }
            "runs" if safe_id(a, "bc-") => {
                let raw = self
                    .api(
                        Method::GET,
                        &format!("agents/{a}/runs?limit=50"),
                        &key,
                        None,
                    )
                    .await?;
                json!({"items":items(&raw)?.iter().filter_map(run_view).take(50).collect::<Vec<_>>()})
            }
            "usage" if safe_id(a, "bc-") => {
                let raw = self
                    .api(Method::GET, &format!("agents/{a}/usage"), &key, None)
                    .await?;
                let u = &raw["totalUsage"];
                json!({"totalTokens":u["totalTokens"].as_u64().ok_or(UP)?,"inputTokens":u["inputTokens"].as_u64(),"outputTokens":u["outputTokens"].as_u64()})
            }
            "preview" => {
                let x: Launch = serde_json::from_value(v).map_err(|_| BAD)?;
                if !x.valid() {
                    return Err(BAD);
                }
                let id =
                    self.pending
                        .lock()
                        .map_err(|_| STORE)?
                        .put(x.clone(), fp, Instant::now())?;
                json!({"ticket":id,"agent":format!("bc-{id}"),"request":x,"expiresInSeconds":120})
            }
            "launch" if v["acceptCostAndBranch"].as_bool() == Some(true) => {
                let t = v["ticket"].as_str().ok_or(BAD)?;
                let x = self
                    .pending
                    .lock()
                    .map_err(|_| STORE)?
                    .take(t, fp, Instant::now())?;
                let id = format!("bc-{t}");
                let raw = self
                    .api(Method::POST, "agents", &key, Some(x.payload(&id)))
                    .await?;
                if raw["agent"]["id"].as_str() != Some(id.as_str()) {
                    return Err(UP);
                }
                json!({"agent":agent_view(&raw["agent"]).ok_or(UP)?,"run":run_view(&raw["run"]).ok_or(UP)?})
            }
            "cancel"
                if safe_id(a, "bc-")
                    && safe_id(r, "run-")
                    && v["confirm"].as_bool() == Some(true) =>
            {
                let raw = self
                    .api(
                        Method::POST,
                        &format!("agents/{a}/runs/{r}/cancel"),
                        &key,
                        None,
                    )
                    .await?;
                if raw["id"].as_str() != Some(r) {
                    return Err(UP);
                }
                json!({"accepted":true})
            }
            _ => return Err(BAD),
        };
        if output.to_string().contains(key.as_str()) {
            return Err(UP);
        }
        Ok(output)
    }
}
fn items(v: &Value) -> Out<&Vec<Value>> {
    v["items"].as_array().ok_or(UP)
}
fn agent_view(v: &Value) -> Option<Value> {
    let id = v["id"].as_str().filter(|s| safe_id(s, "bc-"))?;
    Some(
        json!({"id":id,"name":clean(v["name"].as_str().unwrap_or(""),100),"status":match v["status"].as_str(){Some(s@("ACTIVE"|"IDLE"|"ARCHIVED"))=>s,_=>"UNKNOWN"}}),
    )
}
fn run_view(v: &Value) -> Option<Value> {
    let id = v["id"].as_str().filter(|s| safe_id(s, "run-"))?;
    Some(
        json!({"id":id,"status":match v["status"].as_str(){Some(s@("CREATING"|"RUNNING"|"WAITING_FOR_BACKGROUND_WORK"|"FINISHED"|"ERROR"|"CANCELLED"|"EXPIRED"))=>s,_=>"UNKNOWN"},"durationMs":v["durationMs"].as_u64()}),
    )
}
async fn handler(
    State(s): State<AppState>,
    ext: Option<Extension<Arc<DesktopCloud>>>,
    Path(op): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(e) = authorize(&headers, &s).await {
        return e;
    }
    let res = match ext {
        None => Err((StatusCode::NOT_FOUND, "desktop_only")),
        Some(Extension(c)) => c.dispatch(&op, &body).await,
    };
    let mut resp = match res {
        Ok(v) => Json(v).into_response(),
        Err((status, code)) => (status, Json(json!({"code":code}))).into_response(),
    };
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/desktop-ai/cloud/{action}", post(handler))
        .layer(DefaultBodyLimit::max(16 * 1024))
}
#[cfg(test)]
mod tests;
