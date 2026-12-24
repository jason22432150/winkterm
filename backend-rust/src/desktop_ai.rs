#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transport_policy_rejects_ambiguous_urls_and_public_plain_http() {
        for bad in [
            "http://example.test/v1",
            "http://127.1/v1",
            "http://0x7f000001/v1",
            "http://192.168.1.1/v1?x=1",
            "https://u:p@example.test/v1",
            "https://example.test/%2e%2e/v1",
            "https://example.test/a/../v1",
            "http://127.0.0.1\\v1",
        ] {
            assert!(validate_base(bad, false).is_err(), "{bad}");
        }
        assert!(validate_base("http://100.64.0.1:8080/v1", false).is_ok());
        assert!(validate_base("http://100.64.0.1:8080/v1", true).is_err());
        assert!(validate_base("http://127.0.0.1:8080/v1", true).is_ok());
        assert!(validate_base("https://example.test/v1", true).is_ok());
    }
}

pub use crate::desktop_secrets::DesktopSecrets;
use crate::{
    ai_profiles::ModelProfiles, ai_provider::ProviderKind, config::Role, server::AppState,
};
use axum::{
    extract::{DefaultBodyLimit, Path as RoutePath, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Extension, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zeroize::{Zeroize, Zeroizing};
type Error = &'static str;
const MAX: usize = 16;
const CONFIG_LIMIT: usize = 65536;
fn response(code: StatusCode, detail: &str) -> Response {
    (
        code,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"detail":detail})),
    )
        .into_response()
}
fn ok(v: Value) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response()
}
fn desktop_scope(headers: &HeaderMap, c: &crate::config::Config, desktop: bool) -> bool {
    let origin = format!("http://{}", c.bind);
    desktop
        && c.rbac_accounts.is_none()
        && c.access_key.len() >= 32
        && c.bind.ip() == IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
        && c.bind.port() != 0
        && c.allowed_origins == vec![origin]
        && headers.get(header::HOST).and_then(|h| h.to_str().ok())
            == Some(c.bind.to_string().as_str())
        && crate::auth::origin_allowed(headers, c)
        && headers
            .get("sec-fetch-site")
            .is_none_or(|h| h == "same-origin" || h == "none")
}
pub(crate) async fn authorize(headers: &HeaderMap, state: &AppState) -> Result<(), Response> {
    let c = &state.config;
    if !desktop_scope(
        headers,
        c,
        std::env::var("WINKTERM_DESKTOP_READY").as_deref() == Ok("1"),
    ) {
        return Err(response(StatusCode::NOT_FOUND, "Desktop AI unavailable"));
    }
    match crate::auth::live_principal_async(headers, c, &state.store).await {
        Ok(Some(p)) if p.role == Role::Admin => Ok(()),
        _ => Err(response(
            StatusCode::UNAUTHORIZED,
            "Desktop authorization required",
        )),
    }
}
pub(crate) fn validate_base(raw: &str, credential: bool) -> Result<reqwest::Url, Error> {
    if raw.is_empty()
        || raw.len() > 2048
        || raw.trim() != raw
        || raw.chars().any(char::is_whitespace)
        || raw.contains(['\\', '%', '?', '#'])
    {
        return Err("Invalid model base URL");
    }
    let url = reqwest::Url::parse(raw).map_err(|_| "Invalid model base URL")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Invalid model base URL");
    }
    let (_, rest) = raw.split_once("://").ok_or("Invalid model base URL")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.contains('@')
        || path.split('/').any(|s| {
            s == "."
                || s == ".."
                || (!s.is_empty()
                    && !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
        })
    {
        return Err("Invalid model base URL");
    }
    if url.scheme() == "http" {
        let host = url.host_str().ok_or("Invalid model base URL")?;
        let ip: IpAddr = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse()
            .map_err(|_| "HTTP requires explicit trusted private IP")?;
        let spelling = if ip.is_ipv6() {
            format!("[{ip}]")
        } else {
            ip.to_string()
        };
        if authority != spelling
            && !authority
                .strip_prefix(&spelling)
                .is_some_and(|s| s.starts_with(':') && s[1..].bytes().all(|b| b.is_ascii_digit()))
        {
            return Err("Use canonical numeric IP");
        }
        let trusted = match ip {
            IpAddr::V4(v) => {
                v.is_private()
                    || v.is_loopback()
                    || (v.octets()[0] == 100 && (64..=127).contains(&v.octets()[1]))
            }
            IpAddr::V6(v) => v.is_loopback() || v.is_unique_local(),
        };
        if !trusted {
            return Err("HTTP requires trusted private IP");
        }
        if credential && !matches!(host, "127.0.0.1" | "[::1]") {
            return Err("API key requires HTTPS or numeric loopback");
        }
    }
    Ok(url)
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DesktopProfile {
    pub(crate) id: String,
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) base_url: String,
    pub(crate) default: bool,
    pub(crate) credential_id: Option<String>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    revision: i64,
    profiles: Vec<DesktopProfile>,
}
fn valid_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|x| x.to_string() == id)
}
fn validate(p: &DesktopProfile) -> Result<(), Error> {
    if !valid_id(&p.id) || p.credential_id.as_ref().is_some_and(|id| !valid_id(id)) {
        return Err("Invalid profile reference");
    }
    let kind = ProviderKind::parse(&p.provider)?;
    if kind.name() != p.provider
        || p.model.is_empty()
        || p.model.len() > 160
        || p.model.trim() != p.model
        || p.model.chars().any(char::is_control)
    {
        return Err("Invalid model configuration");
    }
    let base = validate_base(&p.base_url, p.credential_id.is_some())?;
    // Anthropic's real API always needs an x-api-key. Do not persist it keyless;
    // a local compatible endpoint should instead use OpenAI-compatible mode.
    if kind == ProviderKind::Anthropic && p.credential_id.is_none() {
        return Err("Anthropic requires an API key");
    }
    if matches!(
        kind,
        ProviderKind::OpenAiCompatible | ProviderKind::Anthropic
    ) && !base.path().trim_end_matches('/').ends_with("/v1")
    {
        return Err("Base URL must include /v1");
    }
    Ok(())
}
fn validate_registry(r: &Registry) -> Result<(), Error> {
    if r.revision < 0
        || r.profiles.len() > MAX
        || (!r.profiles.is_empty() && r.profiles.iter().filter(|p| p.default).count() != 1)
    {
        return Err("Invalid model registry");
    }
    for (i, p) in r.profiles.iter().enumerate() {
        validate(p)?;
        if r.profiles[..i].iter().any(|q| {
            q.id == p.id
                || (q.provider == p.provider && q.model == p.model)
                || p.credential_id.is_some() && q.credential_id == p.credential_id
        }) {
            return Err("Duplicate model or credential");
        }
    }
    Ok(())
}
pub struct DesktopModels {
    path: PathBuf,
    registry: Mutex<Registry>,
    pub secrets: Arc<DesktopSecrets>,
    generation: Arc<std::sync::atomic::AtomicI64>,
}
impl DesktopModels {
    pub fn new(root: &Path) -> anyhow::Result<Self> {
        let path = root.join("desktop-ai-models-v1.json");
        let reg = if path.exists() {
            let meta = fs::symlink_metadata(&path)?;
            anyhow::ensure!(
                meta.is_file()
                    && !meta.file_type().is_symlink()
                    && meta.len() <= CONFIG_LIMIT as u64,
                "Unsafe desktop model registry"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                anyhow::ensure!(
                    meta.permissions().mode() & 0o077 == 0,
                    "Desktop model registry is not private"
                );
            }
            let mut bytes = Vec::new();
            fs::File::open(&path)?
                .take(CONFIG_LIMIT as u64 + 1)
                .read_to_end(&mut bytes)?;
            anyhow::ensure!(bytes.len() <= CONFIG_LIMIT, "Registry too large");
            serde_json::from_slice(&bytes)?
        } else {
            Registry::default()
        };
        validate_registry(&reg).map_err(anyhow::Error::msg)?;
        let generation = Arc::new(std::sync::atomic::AtomicI64::new(reg.revision));
        Ok(Self {
            path,
            registry: Mutex::new(reg),
            secrets: Arc::new(DesktopSecrets::new(root)),
            generation,
        })
    }
    fn persist(&self, r: &Registry) -> Result<(), Error> {
        let bytes = serde_json::to_vec(r).map_err(|_| "Registry encoding failed")?;
        if bytes.len() > CONFIG_LIMIT {
            return Err("Registry too large");
        }
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let write = || -> std::io::Result<()> {
            let mut options = OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut f = options.open(&tmp)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp, &self.path)?;
            Ok(())
        };
        if write().is_err() {
            let _ = fs::remove_file(&tmp);
            return Err("Cannot persist profile");
        }
        #[cfg(unix)]
        if let Some(root) = self.path.parent() {
            let _ = fs::File::open(root).and_then(|f| f.sync_all());
        }
        Ok(())
    }
    pub(crate) fn snapshot(&self) -> anyhow::Result<(Option<ModelProfiles>, Option<i64>)> {
        let r = self
            .registry
            .lock()
            .map_err(|_| anyhow::anyhow!("Desktop registry busy"))?;
        let profiles = ModelProfiles::desktop(
            &r.profiles,
            self.secrets.clone(),
            self.generation.clone(),
            r.revision,
        )
        .map_err(anyhow::Error::msg)?;
        Ok((profiles, Some(r.revision)))
    }
    pub(crate) fn revision(&self) -> Option<i64> {
        self.registry.lock().ok().map(|r| r.revision)
    }
    fn inventory(&self) -> Result<Value, Error> {
        let r = self.registry.lock().map_err(|_| "Registry unavailable")?;
        Ok(
            json!({"revision":r.revision,"profiles":r.profiles.iter().map(|p|json!({"id":p.id,"provider":p.provider,"model":p.model,"base_url":p.base_url,"default":p.default,"has_key":p.credential_id.is_some()})).collect::<Vec<_>>()}),
        )
    }
    fn write(&self, id: Option<String>, body: &ProfileWrite) -> Result<Value, Error> {
        let mut r = self.registry.lock().map_err(|_| "Registry unavailable")?;
        if body.revision != r.revision {
            return Err("Registry changed; reload");
        }
        let mut next = r.clone();
        let old = id
            .as_ref()
            .map(|id| {
                r.profiles
                    .iter()
                    .find(|p| &p.id == id)
                    .cloned()
                    .ok_or("Model not found")
            })
            .transpose()?;
        let mut p = DesktopProfile {
            id: old
                .as_ref()
                .map(|p| p.id.clone())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            provider: body.provider.clone(),
            model: body.model.clone(),
            base_url: body.base_url.clone(),
            default: body.default,
            credential_id: None,
        };
        let changed = old.as_ref().is_some_and(|o| {
            o.base_url != p.base_url || o.provider != p.provider || o.model != p.model
        });
        let new_secret = match body.secret_action.as_str() {
            "retain" => {
                if body.api_key.is_some() {
                    return Err("Unexpected key");
                }
                if changed && old.as_ref().is_some_and(|o| o.credential_id.is_some()) {
                    return Err("Changed endpoint or model requires explicit replacement/removal");
                }
                p.credential_id = old.as_ref().and_then(|o| o.credential_id.clone());
                None
            }
            "remove" => {
                if body.api_key.is_some() {
                    return Err("Unexpected key");
                }
                None
            }
            "replace" => {
                let id = uuid::Uuid::new_v4().to_string();
                p.credential_id = Some(id.clone());
                Some(id)
            }
            _ => return Err("Invalid credential action"),
        };
        validate(&p)?;
        if next.profiles.is_empty() {
            p.default = true
        }
        if p.default {
            for q in &mut next.profiles {
                q.default = false
            }
        }
        if let Some(idx) = next.profiles.iter().position(|q| q.id == p.id) {
            next.profiles[idx] = p.clone()
        } else {
            next.profiles.push(p.clone())
        }
        if !next.profiles.iter().any(|p| p.default) {
            next.profiles[0].default = true
        }
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or("Registry revision exhausted")?;
        validate_registry(&next)?;
        if let Some(new_id) = new_secret.as_ref() {
            self.secrets
                .set(new_id, body.api_key.as_deref().ok_or("Missing API key")?)?;
        }
        if let Err(err) = self.persist(&next) {
            if let Some(id) = new_secret {
                let _ = self.secrets.delete(&id);
            }
            return Err(err);
        }
        *r = next;
        self.generation
            .store(r.revision, std::sync::atomic::Ordering::Release);
        let cleanup = old
            .and_then(|o| o.credential_id)
            .filter(|id| Some(id) != p.credential_id.as_ref())
            .is_none_or(|id| self.secrets.delete(&id).is_ok());
        Ok(json!({"success":true,"revision":r.revision,"credential_cleanup":cleanup}))
    }
    fn delete(&self, id: &str, revision: i64) -> Result<Value, Error> {
        let mut r = self.registry.lock().map_err(|_| "Registry unavailable")?;
        if revision != r.revision {
            return Err("Registry changed; reload");
        }
        let mut next = r.clone();
        let index = next
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or("Model not found")?;
        let removed = next.profiles.remove(index);
        if !next.profiles.is_empty() && !next.profiles.iter().any(|p| p.default) {
            next.profiles[0].default = true
        }
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or("Registry revision exhausted")?;
        self.persist(&next)?;
        *r = next;
        self.generation
            .store(r.revision, std::sync::atomic::Ordering::Release);
        let cleanup = removed
            .credential_id
            .is_none_or(|id| self.secrets.delete(&id).is_ok());
        Ok(json!({"success":true,"revision":r.revision,"credential_cleanup":cleanup}))
    }
    fn selected(&self, id: &str) -> Result<(DesktopProfile, Option<Zeroizing<String>>), Error> {
        let r = self.registry.lock().map_err(|_| "Registry unavailable")?;
        let p = r
            .profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or("Model not found")?;
        let key = p
            .credential_id
            .as_ref()
            .map(|id| {
                self.secrets
                    .get(id)
                    .and_then(|k| k.ok_or("Secure credential missing"))
            })
            .transpose()?;
        Ok((p, key))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileWrite {
    revision: i64,
    provider: String,
    model: String,
    base_url: String,
    default: bool,
    secret_action: String,
    api_key: Option<String>,
}
impl Drop for ProfileWrite {
    fn drop(&mut self) {
        if let Some(s) = &mut self.api_key {
            s.zeroize()
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    revision: i64,
}
async fn checked(
    headers: &HeaderMap,
    state: &AppState,
    ext: Option<Extension<Arc<DesktopModels>>>,
) -> Result<Arc<DesktopModels>, Response> {
    authorize(headers, state).await?;
    ext.map(|Extension(x)| x)
        .ok_or(response(StatusCode::NOT_FOUND, "Desktop AI unavailable"))
}
async fn job<F: FnOnce() -> Result<Value, Error> + Send + 'static>(f: F) -> Response {
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(v)) => ok(v),
        Ok(Err(e)) => response(StatusCode::BAD_REQUEST, e),
        Err(_) => response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Desktop model operation unavailable",
        ),
    }
}
async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    ext: Option<Extension<Arc<DesktopModels>>>,
) -> Response {
    let m = match checked(&headers, &s, ext).await {
        Ok(m) => m,
        Err(e) => return e,
    };
    job(move || m.inventory()).await
}
async fn create(
    State(s): State<AppState>,
    headers: HeaderMap,
    ext: Option<Extension<Arc<DesktopModels>>>,
    Json(b): Json<ProfileWrite>,
) -> Response {
    let m = match checked(&headers, &s, ext).await {
        Ok(m) => m,
        Err(e) => return e,
    };
    job(move || m.write(None, &b)).await
}
async fn update(
    State(s): State<AppState>,
    headers: HeaderMap,
    ext: Option<Extension<Arc<DesktopModels>>>,
    RoutePath(id): RoutePath<String>,
    Json(b): Json<ProfileWrite>,
) -> Response {
    let m = match checked(&headers, &s, ext).await {
        Ok(m) => m,
        Err(e) => return e,
    };
    job(move || m.write(Some(id), &b)).await
}
async fn remove(
    State(s): State<AppState>,
    headers: HeaderMap,
    ext: Option<Extension<Arc<DesktopModels>>>,
    RoutePath(id): RoutePath<String>,
    Json(b): Json<Revision>,
) -> Response {
    let m = match checked(&headers, &s, ext).await {
        Ok(m) => m,
        Err(e) => return e,
    };
    job(move || m.delete(&id, b.revision)).await
}
async fn discover(
    State(s): State<AppState>,
    headers: HeaderMap,
    ext: Option<Extension<Arc<DesktopModels>>>,
    RoutePath(id): RoutePath<String>,
) -> Response {
    let m = match checked(&headers, &s, ext).await {
        Ok(m) => m,
        Err(e) => return e,
    };
    let Ok(Ok((p, key))) = tokio::task::spawn_blocking(move || m.selected(&id)).await else {
        return response(
            StatusCode::BAD_REQUEST,
            "Model or secure credential unavailable",
        );
    };
    match discover_models(&p, key.as_ref().map(|x| x.as_str())).await {
        Ok(models) => ok(json!({"models":models})),
        Err(e) => response(StatusCode::BAD_GATEWAY, e),
    }
}
async fn discover_models(p: &DesktopProfile, key: Option<&str>) -> Result<Vec<String>, Error> {
    discover_endpoint(&p.provider,&p.base_url,key).await
}
async fn discover_endpoint(provider:&str,base_url:&str,key:Option<&str>)->Result<Vec<String>,Error>{
    let kind=ProviderKind::parse(provider)?;
    if kind.name()!=provider{return Err("Invalid model provider")}
    let base=validate_base(base_url,key.is_some())?;
    if kind==ProviderKind::Anthropic&&key.is_none(){return Err("Anthropic requires API key")}
    if matches!(kind,ProviderKind::OpenAiCompatible|ProviderKind::Anthropic)&&!base.path().trim_end_matches('/').ends_with("/v1"){
        return Err("Base URL must include /v1");
    }
    let suffix = if kind == ProviderKind::Ollama {
        "api/tags"
    } else {
        "models"
    };
    let (client, endpoint, bearer) = crate::ai_http::model_transport(base_url, key, suffix)?;
    let mut req = client
        .get(endpoint)
        .timeout(std::time::Duration::from_secs(15));
    if kind == ProviderKind::Anthropic {
        let mut value =
            reqwest::header::HeaderValue::from_str(key.ok_or("Anthropic requires API key")?)
                .map_err(|_| "Invalid key")?;
        value.set_sensitive(true);
        req = req
            .header("x-api-key", value)
            .header("anthropic-version", "2023-06-01");
    } else if let Some(b) = bearer {
        req = req.header(reqwest::header::AUTHORIZATION, b);
    }
    let mut r = req.send().await.map_err(|_| "Model discovery failed")?;
    if !r.status().is_success() {
        return Err("Provider rejected model discovery");
    }
    let mut buf = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|_| "Model discovery interrupted")? {
        if chunk.len() > 262144usize.saturating_sub(buf.len()) {
            return Err("Model response too large");
        }
        buf.extend_from_slice(&chunk)
    }
    let body: Value = serde_json::from_slice(&buf).map_err(|_| "Invalid model list")?;
    let entries = body[if kind == ProviderKind::Ollama {
        "models"
    } else {
        "data"
    }]
    .as_array()
    .ok_or("Invalid model list")?;
    let mut models = Vec::new();
    for item in entries.iter().take(512) {
        if let Some(id) = item[if kind == ProviderKind::Ollama {
            "name"
        } else {
            "id"
        }]
        .as_str()
        {
            if !id.is_empty()
                && id.len() <= 160
                && id.trim()==id
                && !id.chars().any(char::is_control)
                && !models.iter().any(|s| s == id)
            {
                models.push(id.to_owned())
            }
        }
    }
    Ok(models)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftDiscovery {
    revision:i64, provider:String, base_url:String, profile_id:Option<String>,
    secret_action:String, api_key:Option<String>, confirmed:bool,
}
impl Drop for DraftDiscovery {
    fn drop(&mut self){if let Some(s)=&mut self.api_key{s.zeroize()}}
}
async fn discover_draft(
    State(s):State<AppState>,headers:HeaderMap,ext:Option<Extension<Arc<DesktopModels>>>,
    Json(mut b):Json<DraftDiscovery>,
)->Response{
    let m=match checked(&headers,&s,ext).await{Ok(m)=>m,Err(e)=>return e};
    if !b.confirmed || m.revision()!=Some(b.revision) {
        return response(StatusCode::BAD_REQUEST,"Confirm endpoint and refresh model registry");
    }
    // No draft is saved, and retained credentials may only be sent to the
    // exact previously selected provider and base URL. No model is needed.
    let provider=b.provider.clone();let base=b.base_url.clone();
    let credential=match b.secret_action.as_str(){
        "remove" if b.api_key.is_none()=>None,
        "replace"=>match b.api_key.take(){Some(k) if !k.is_empty()=>Some(Zeroizing::new(k)),_=>return response(StatusCode::BAD_REQUEST,"New API key required")},
        "retain" if b.api_key.is_none()=>{
            if let Some(id)=b.profile_id.clone(){
                let model=m.clone();let expected=b.revision;
                let exact_provider=provider.clone();let exact_base=base.clone();
                let result=tokio::task::spawn_blocking(move||{
                    let r=model.registry.lock().map_err(|_|"Registry unavailable")?;
                    if r.revision!=expected{return Err("Registry changed; reload")}
                    let p=r.profiles.iter().find(|p|p.id==id).ok_or("Model not found")?;
                    if p.credential_id.is_some()&&(p.provider!=exact_provider||p.base_url!=exact_base){return Err("Changed endpoint requires explicit replacement/removal")}
                    p.credential_id.as_ref().map(|id|model.secrets.get(id).and_then(|k|k.ok_or("Secure credential missing"))).transpose()
                }).await;
                match result{Ok(Ok(k))=>k,_=>return response(StatusCode::BAD_REQUEST,"Retained credential or endpoint unavailable")}
            }else{None}
        },
        _=>return response(StatusCode::BAD_REQUEST,"Invalid discovery credential action"),
    };
    if m.revision()!=Some(b.revision){return response(StatusCode::BAD_REQUEST,"Registry changed; reload")}
    match discover_endpoint(&provider,&base,credential.as_ref().map(|k|k.as_str())).await{
        Ok(models) if m.revision()==Some(b.revision)=>ok(json!({"models":models})),
        Ok(_)=>response(StatusCode::CONFLICT,"Registry changed; reload"),
        Err(e)=>response(StatusCode::BAD_REQUEST,e),
    }
}
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/desktop-ai/models", get(list).post(create))
        .route("/api/desktop-ai/models/{id}", put(update).delete(remove))
        .route("/api/desktop-ai/models/{id}/discover", post(discover))
        .route("/api/desktop-ai/models/discover-draft", post(discover_draft))
        .layer(DefaultBodyLimit::max(16384))
}

#[cfg(test)]
#[path = "desktop_model_tests.rs"]
mod security_tests;
