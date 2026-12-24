//! Process-local, fixed-lifetime session credentials. Only token hashes are
//! retained, never authentication keys or cookie contents.
use crate::{auth::Principal, config::Config, server::AppState};
use axum::{extract::{Request, State}, http::{header, HeaderMap, HeaderValue, Method, StatusCode}, middleware::Next, response::{IntoResponse, Response}};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Mutex, time::{Instant, Duration}};
use uuid::Uuid;

pub const TTL: Duration = Duration::from_secs(30 * 60);
const MAX: usize = 4096;
const MARKER_PREFIX: &str = "winkterm-session-id-";
const TOKEN_PREFIX: &str = "winkterm-session-token-";
pub const MODE_HEADER: &str = "x-winkterm-session";
#[derive(Clone)]
pub struct Session {
    pub parent: [u8; 32],
    pub marker: String,
    pub browser: bool,
    expires: Instant,
}
#[derive(Default)]
pub struct Registry(Mutex<HashMap<[u8; 32], Session>>);
impl Registry {
    pub fn create(&self, parent: [u8;32], browser: bool) -> Option<(String, Session)> {
        let now = Instant::now();
        let mut map = self.0.lock().ok()?;
        map.retain(|_, s| s.expires > now);
        if map.len() >= MAX { return None; }
        let token = format!("{TOKEN_PREFIX}{}{}",Uuid::new_v4().simple(),Uuid::new_v4().simple());
        let digest = hash(&token);
        if map.contains_key(&digest) { return None; }
        let session = Session {parent, marker: format!("{MARKER_PREFIX}{}",Uuid::new_v4().simple()), browser, expires: now + TTL};
        map.insert(digest,session.clone());
        Some((token, session))
    }
    pub fn get(&self,digest:&[u8;32])->Option<Session> {
        let map=self.0.lock().ok()?;
        map.get(digest).filter(|s|s.expires>Instant::now()).cloned()
    }
    pub fn revoke(&self,digest:&[u8;32]) {
        if let Ok(mut map)=self.0.lock(){ map.remove(digest); }
    }
    // A random expired session digest cannot match its underlying credential;
    // never substitute the parent in a long-lived lease/ticket itself.
    pub fn origin_digest(&self,digest:&[u8;32])->[u8;32]{
        self.get(digest).map(|s|s.parent).unwrap_or(*digest)
    }
}
pub fn hash(token:&str)->[u8;32]{Sha256::digest(token.as_bytes()).into()}

fn request_origin(headers:&HeaderMap)->Option<reqwest::Url>{
    let origin=headers.get(header::ORIGIN)?.to_str().ok()?;
    let url=reqwest::Url::parse(origin).ok()?;
    if url.origin().ascii_serialization()!=origin || !matches!(url.scheme(),"https"|"http"){return None}
    Some(url)
}
fn host_origin_match(headers:&HeaderMap,url:&reqwest::Url)->bool {
    let host=match headers.get(header::HOST).and_then(|v|v.to_str().ok()){Some(h)=>h,None=>return false};
    let expected=match reqwest::Url::parse(&format!("{}://{}",url.scheme(),host)){Ok(u)=>u,Err(_)=>return false};
    expected.origin()==url.origin() && expected.username().is_empty() && expected.password().is_none() && expected.path()=="/" && expected.query().is_none() && expected.fragment().is_none()
}
fn loopback_http(url:&reqwest::Url)->bool{
    url.scheme()=="http" && matches!(url.host_str(),Some("127.0.0.1"|"localhost"|"[::1]"))
}
pub fn browser_origin(headers:&HeaderMap,cfg:&Config)->Option<reqwest::Url>{
    let url=request_origin(headers)?;
    if !crate::auth::origin_allowed(headers,cfg) || !host_origin_match(headers,&url)
        || (!(url.scheme()=="https" || loopback_http(&url)))
        || headers.get("sec-fetch-site").is_some_and(|v|v!="same-origin"){return None}
    Some(url)
}
fn cookie_name(headers:&HeaderMap)->String {
    // Browser cookie scoping ignores ports. Keep loopback desktop instances
    // separate, including their API cookies.
    let port=headers.get(header::HOST).and_then(|h|h.to_str().ok())
        .and_then(|h|h.parse::<axum::http::uri::Authority>().ok()).and_then(|a|a.port_u16()).unwrap_or(0);
    format!("winkterm_session_{port}")
}
pub fn cookie_token(headers:&HeaderMap)->Option<String> {
    let name=cookie_name(headers);
    let mut found=None;
    for header in headers.get_all(header::COOKIE).iter(){
        for pair in header.to_str().ok()?.split(';'){
            if let Some((k,v))=pair.trim().split_once('='){
                if k==name {
                    if found.is_some() || !v.starts_with(TOKEN_PREFIX) || v.len()!=TOKEN_PREFIX.len()+64
                        || !v[TOKEN_PREFIX.len()..].bytes().all(|b|b.is_ascii_hexdigit()){return None}
                    found=Some(v.to_string());
                }
            }
        }
    }
    found
}
pub fn set_cookie(headers:&HeaderMap,origin:&reqwest::Url,token:&str,seconds:u64)->HeaderValue{
    HeaderValue::from_str(&format!("{}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={seconds}{}",cookie_name(headers),
        if origin.scheme()=="https"{"; Secure"}else{""})).expect("fixed cookie syntax")
}
pub fn mode(headers:&HeaderMap)->Option<&str>{headers.get(MODE_HEADER)?.to_str().ok()}
pub fn deny()->Response{(StatusCode::FORBIDDEN,axum::Json(serde_json::json!({"detail":"SESSION_ORIGIN_REJECTED"}))).into_response()}
pub fn no_store(mut response:Response)->Response{
    response.headers_mut().insert(header::CACHE_CONTROL,HeaderValue::from_static("no-store"));response
}
pub fn status_fields(headers:&HeaderMap,store:&crate::storage::Store)->Option<String>{
    let digest=crate::auth::token_digest_from_header(headers)?;
    store.web_sessions.get(&digest).map(|s|s.marker)
}
pub fn original_login_key(key:&str,cfg:&Config,store:&crate::storage::Store)->Option<Principal>{
    // Sessions cannot mint new sessions even if a client extracts a bearer.
    if key.starts_with(TOKEN_PREFIX)||key.starts_with(MARKER_PREFIX){return None}
    crate::auth::principal_for_key_live(key,cfg,store)
}

pub async fn enforce(State(state):State<AppState>,mut request:Request,next:Next)->Response {
    let path=request.uri().path();
    if !path.starts_with("/api/"){return next.run(request).await}
    let headers=request.headers();
    let supplied=headers.get("x-access-key").and_then(|v|v.to_str().ok()).unwrap_or("");
    if supplied.starts_with(TOKEN_PREFIX){
        // Browser session secrets only travel in HttpOnly cookies. Bearer
        // sessions are for explicitly opted-in cross-origin native clients.
        if state.store.web_sessions.get(&hash(supplied)).is_some_and(|s|s.browser){return no_store(deny())}
    }
    if path=="/api/auth/login"{return next.run(request).await}
    if supplied.starts_with(MARKER_PREFIX) || (supplied.is_empty() && path=="/api/auth/status"){
        let Some(token)=cookie_token(headers) else{
            if supplied.is_empty(){return no_store(next.run(request).await)}
            return no_store(StatusCode::UNAUTHORIZED.into_response());
        };
        let Some(session)=state.store.web_sessions.get(&hash(&token)).filter(|s|s.browser) else{
            if supplied.is_empty(){return no_store(next.run(request).await)}
            return no_store(StatusCode::UNAUTHORIZED.into_response());
        };
        if !supplied.is_empty() && supplied!=session.marker{return no_store(StatusCode::UNAUTHORIZED.into_response())}
        // Mutations require an exact same-origin, HTTPS (or local loopback)
        // browser Origin. Same-origin GETs can omit Origin, but never allow
        // a cross-origin fetch to read cookie-authenticated responses.
        let origin_ok=if headers.contains_key(header::ORIGIN) {browser_origin(headers,&state.config).is_some()}
            else {matches!(*request.method(),Method::GET|Method::HEAD)
                && !headers.get("sec-fetch-site").is_some_and(|v|v!="same-origin" && v!="none")};
        if !origin_ok{return no_store(deny())}
        request.headers_mut().insert("x-access-key",HeaderValue::from_str(&token).expect("validated session token"));
    }
    no_store(next.run(request).await)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn expiry_revoke_and_nonsecret_marker(){
        let registry=Registry::default();let parent=[9;32];
        let (token,session)=registry.create(parent,true).unwrap();
        assert_ne!(token,session.marker);assert_ne!(hash(&token),parent);assert_eq!(registry.origin_digest(&hash(&token)),parent);
        registry.0.lock().unwrap().get_mut(&hash(&token)).unwrap().expires=Instant::now();
        assert!(registry.get(&hash(&token)).is_none()); assert_eq!(registry.origin_digest(&hash(&token)),hash(&token));
        let (token,_)=registry.create(parent,false).unwrap();registry.revoke(&hash(&token));assert!(registry.get(&hash(&token)).is_none());
    }
}
