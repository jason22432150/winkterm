use crate::{
    auth::{origin_allowed, live_principal_async, principal_for_key_async,
        principal_for_digest_live, principal_for_digest_async, auth_unavailable_response,
        token_digest_from_header, ApiLease, Principal},
    config::Role,
    config::Config,
    storage::{ModelRoute, Store, StaleAdminAuthorization, StaleStorageAuthorization},
    vault::CredentialInfo,
    ssh::{self, HostTrust, PinResult, SshCredential, SshTarget},
    ssh_terminal::{RemoteSessions, RemoteTerminal},
    sftp,
    sftp_chunk::{self, UploadActor, UploadRegistry},
    terminal::{parse_input, ClientInput, Sessions, Terminal, InputCheck},
    tickets::Tickets,
    work_limit::WorkLimiter,
    ws_lifecycle::{SocketLimiter, Heartbeat, HeartbeatAction, send_bounded},
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri},
    response::{IntoResponse, Response, sse::{Event, Sse}},
    routing::{get, post, put},
    Extension, Json, Router, extract::DefaultBodyLimit,
};
use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;
use subtle::ConstantTimeEq;
use serde_json::{json, Value};
use std::sync::Arc;
use tracing::{info, warn};
use tower_http::cors::CorsLayer;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub sessions: Arc<Sessions>,
    pub ssh_sessions: Arc<RemoteSessions>,
    pub upload_sessions: Arc<UploadRegistry>,
    pub tickets: Arc<Tickets>,
    pub store: Arc<Store>,
}

#[derive(Debug, Deserialize)]
struct KeyRequest {
    key: String,
}

#[derive(Debug, Default, Deserialize)]
struct WsArgs {
    ticket: Option<String>,
    #[serde(default)]
    r#type: Option<String>,
    connection_id: Option<String>,
}

fn forbidden(message: &'static str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({"detail":message}))).into_response()
}

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({"detail":"AUTH_REQUIRED"}))).into_response()
}

async fn require_role(headers: &HeaderMap, state: &AppState, required: Role) -> Result<Principal, Response> {
    match live_principal_async(headers, &state.config, &state.store).await {
        Err(_) => Err(auth_unavailable_response()),
        Ok(None) => Err(unauthorized()),
        Ok(Some(identity)) if identity.role.permits(required) => Ok(identity),
        Ok(Some(_)) => Err(forbidden("Insufficient role for this API")),
    }
}

/// Authenticate the initial request and capture its exact non-secret
/// credential digest. A user rotated to a different key cannot borrow
/// the newer token to complete an operation that used the old one.
pub(crate) async fn require_transfer_lease(
    headers: &HeaderMap, state: &AppState,
) -> Result<(Principal, ApiLease), Response> {
    let principal = require_role(headers, state, Role::Operator).await?;
    let digest = token_digest_from_header(headers).ok_or_else(unauthorized)?;
    let lease = ApiLease::new(
        state.config.clone(), state.store.clone(),
        &principal, digest, Role::Operator,
    );
    lease.check_async().await.map_err(|_| unauthorized())?;
    Ok((principal, lease))
}

pub fn router(state: AppState) -> Router {
    router_with_chat(state, None)
}

pub fn router_with_chat(state: AppState, chat: Option<Arc<crate::ai_ws::ChatRuntime>>) -> Router {
    router_with_chat_and_vnc(state, chat, false)
}

/// VNC transport is opt-in until actual browser and cross-platform acceptance.
pub fn router_with_chat_and_vnc(state: AppState, chat: Option<Arc<crate::ai_ws::ChatRuntime>>, vnc: bool) -> Router {
    // Explicit browser origins for the separate React dev server and desktop UI.
    // Keep this aligned with the WebSocket Origin allowlist.
    let origins = state
        .config
        .allowed_origins
        .iter()
        .filter_map(|origin| HeaderValue::from_str(origin).ok())
        .collect::<Vec<_>>();
    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
                .allow_headers([
            header::CONTENT_TYPE,
            HeaderName::from_static("x-access-key"),
            HeaderName::from_static("x-ssh-connection-id"),
            HeaderName::from_static("x-winkterm-session"),
        ])
        .expose_headers([header::RETRY_AFTER]);
    let identity_admission = crate::rate_limit::IdentityAdmission::new(
        state.config.clone(), state.store.clone(),
    );
    let routes = Router::new().merge(crate::desktop_ai::routes()).merge(crate::desktop_agents::routes()).merge(crate::desktop_cloud::routes()).merge(crate::shared_pty::routes())
        .route("/", get(root))
        .route("/health", get(health))
        .route("/api/auth/status", get(auth_status))
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/logout", post(auth_logout))
        .route("/api/auth/ws-ticket", post(issue_ws_ticket))
        .route("/api/auth/vnc-ticket", post(issue_vnc_ticket).layer(DefaultBodyLimit::max(2048)))
        .route("/api/auth/setup", post(auth_setup_disabled))
        .route("/api/admin/accounts", get(list_api_accounts))
        .route("/api/admin/accounts/{id}/rotate", post(rotate_api_account))
        .route("/api/admin/accounts/{id}/revoke", post(revoke_api_account))
        .route("/api/sessions", get(list_sessions))
        .route("/api/session-events", get(session_events))
        .route("/api/sessions/{id}", axum::routing::delete(close_session))
        .route("/api/ai/routes", get(list_routes))
        .route("/api/ai/models", get(model_inventory))
        .route("/api/ai/profiles", get(get_managed_profiles).put(put_managed_profiles).layer(DefaultBodyLimit::max(65536)))
        .route("/api/ai/models/probe", post(probe_ai_model).layer(DefaultBodyLimit::max(2048)))
        .route("/api/ai/reviewer", post(review_text).layer(DefaultBodyLimit::max(65536)))
        .route("/api/ai/keys", get(list_ai_keys))
        .route("/api/ai/keys/{id}", put(save_ai_key).delete(delete_ai_key).layer(DefaultBodyLimit::max(8192)))
        .route("/api/chat/conversations", get(list_chat_conversations))
        .route("/api/chat/conversations/{id}", get(read_chat_conversation).delete(delete_chat_conversation))
        .route("/api/chat/conversations/{id}/title", post(rename_chat_conversation))
        .route("/api/chat/conversations/{id}/suggest-title", post(suggest_chat_title).layer(DefaultBodyLimit::max(1024)))
        .route("/api/ssh/host-key/probe", post(probe_ssh_host))
        .route("/api/ssh/host-key/trust", post(trust_ssh_host))
        .route("/api/ssh/sessions", post(start_ssh_session))
        .route("/api/ssh/credentials", get(list_saved_ssh_credentials)
            .post(save_ssh_credential))
        .route("/api/ssh/credentials/{id}", axum::routing::delete(delete_ssh_credential))
        .route("/api/ssh/credentials/{id}/label", put(rename_ssh_credential).layer(DefaultBodyLimit::max(2048)))
        .route("/api/ssh/credentials/{id}/replace", post(replace_ssh_credential).layer(DefaultBodyLimit::max(512 * 1024)))
        .route("/api/ssh/sftp/list", post(list_sftp_directory))
        .route("/api/ssh/sftp/mkdir", post(create_sftp_directory).layer(DefaultBodyLimit::max(512 * 1024)))
        .route("/api/ssh/sftp/rename", post(rename_sftp_entry).layer(DefaultBodyLimit::max(512 * 1024)))
        .route("/api/ssh/sftp/delete", post(delete_sftp_entry).layer(DefaultBodyLimit::max(512 * 1024)))
        .route("/api/ssh/sftp/download", post(download_sftp_file))
        .route("/api/ssh/sftp/download/range", post(download_sftp_range))
        .route("/api/ssh/sftp/upload", post(upload_sftp_file))
        .route("/api/ssh/sftp/chunk/start", post(start_chunk_upload))
        .route("/api/ssh/sftp/chunk/write", post(write_chunk_upload))
        .route("/api/ssh/sftp/chunk/status", post(status_chunk_upload))
        .route("/api/ssh/sftp/chunk/list", post(list_chunk_uploads))
        .route("/api/ssh/sftp/chunk/finish", post(finish_chunk_upload))
        .route("/api/ssh/sftp/chunk/abort", post(abort_chunk_upload))
        .route("/api/ai/routes/{mode}", put(save_route).delete(delete_route))
        .route("/ws/terminal/{id}", get(terminal_ws))
        .route("/ws/chat", get(chat_ws));
    let session_state=state.clone();
    let routes = if vnc { routes.route("/ws/vnc/{id}", get(vnc_ws)) } else { routes };
    routes.fallback(static_fallback).with_state(state)
        .layer(Extension(chat))
        .layer(Extension(Arc::new(WorkLimiter::default())))
        .layer(Extension(SessionFeedLimiter::default()))
        .layer(Extension(Arc::new(crate::vnc_limit::VncLimiter::default())))
        .layer(Extension(Arc::new(SocketLimiter::default())))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(axum::middleware::from_fn_with_state(
            identity_admission, crate::rate_limit::limit_identity,
        ))
        // Outside handler/body extraction; CORS remains outermost so
        // browser clients receive CORS headers on rate-limit responses.
        .layer(axum::middleware::from_fn_with_state(
            Arc::new(crate::rate_limit::RequestLimiter::default()),
            crate::rate_limit::limit_requests,
        ))
        .layer(axum::middleware::from_fn_with_state(session_state, crate::web_session::enforce))
        .layer(cors)
}

async fn root(web: Option<Extension<Arc<crate::static_web::StaticWeb>>>, method: Method) -> Response {
    if let Some(Extension(web)) = web { return web.response(&method, "/"); }
    Json(json!({"name":"WinkTerm Rust migration", "status":"alpha",
        "note":"Legacy Python backend remains the default until API/SSH/AI parity passes."})).into_response()
}

async fn static_fallback(web: Option<Extension<Arc<crate::static_web::StaticWeb>>>,
    method: Method, uri: Uri) -> Response {
    let path = uri.path();
    if path == "/api" || path == "/ws" || path.starts_with("/api/") || path.starts_with("/ws/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match web {
        Some(Extension(web)) => web.response(&method, path),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn health() -> Json<Value> {
    Json(json!({"status":"ok","version":"0.5.0-alpha.1","engine":"rust"}))
}

async fn auth_status(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let caller = match live_principal_async(&headers, &state.config, &state.store).await {
        Ok(caller) => caller,
        Err(_) => return auth_unavailable_response(),
    };
    Json(json!({
        "local":false, "configured":true, "authenticated":caller.is_some(),
        "rbac_enabled":state.config.rbac_accounts.is_some(),
        "user_id":caller.as_ref().map(|p| p.id.as_str()),
        "role":caller.as_ref().map(|p| p.role.as_str()),
        "session_id":caller.as_ref().and_then(|_| crate::web_session::status_fields(&headers,&state.store)),
    })).into_response()
}

async fn auth_login(State(state): State<AppState>, headers: HeaderMap, Json(body): Json<KeyRequest>) -> Response {
    use crate::web_session as ws;
    let mode=ws::mode(&headers);
    let origin=if mode==Some("browser"){
        match ws::browser_origin(&headers,&state.config){Some(url)=>Some(url),None=>return ws::deny()}
    }else{None};
    if !matches!(mode,None|Some("browser"|"bearer")) || (mode==Some("bearer") && !origin_allowed(&headers,&state.config)){
        return ws::deny();
    }
    // Only the original access key may mint a fresh session. Preserve the
    // stateless login probe for non-browser legacy CLI consumers.
    if body.key.starts_with("winkterm-session-token-") || body.key.starts_with("winkterm-session-id-"){return unauthorized()}
    let caller=match principal_for_key_async(&body.key,&state.config,&state.store).await{
        Ok(Some(p))=>p, Ok(None)=>return unauthorized(), Err(_)=>return auth_unavailable_response()
    };
    if mode.is_none(){return ws::no_store(Json(json!({"success":true,"user_id":caller.id,"role":caller.role.as_str()})).into_response())}
    if let Some(old)=ws::cookie_token(&headers){state.store.web_sessions.revoke(&ws::hash(&old));}
    let Some((token,session))=state.store.web_sessions.create(ws::hash(&body.key),origin.is_some())else{return auth_unavailable_response()};
    let token=Zeroizing::new(token);
    let mut response=Json(json!({"success":true,"user_id":caller.id,"role":caller.role.as_str(),"session_id":session.marker,
        "expires_in_seconds":ws::TTL.as_secs(),"session_token":if origin.is_none(){Some(token.as_str())}else{None}})).into_response();
    if let Some(url)=origin{response.headers_mut().insert(header::SET_COOKIE,ws::set_cookie(&headers,&url,&token,ws::TTL.as_secs()));}
    ws::no_store(response)
}
async fn auth_logout(State(state): State<AppState>,headers:HeaderMap)->Response {
    use crate::web_session as ws;
    let Some(digest)=token_digest_from_header(&headers)else{return unauthorized()};
    let Some(session)=state.store.web_sessions.get(&digest)else{return unauthorized()};
    let origin=if session.browser{match ws::browser_origin(&headers,&state.config){Some(url)=>Some(url),None=>return ws::deny()}}else{None};
    state.store.web_sessions.revoke(&digest);
    let mut response=Json(json!({"success":true})).into_response();
    if let Some(url)=origin{response.headers_mut().insert(header::SET_COOKIE,ws::set_cookie(&headers,&url,"",0));}
    ws::no_store(response)
}

#[derive(Deserialize)]
struct WsTicketRequest {
    session_id: String,
    terminal_type: String,
    connection_id: Option<String>,
}

async fn issue_ws_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<WsTicketRequest>,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(p) => p,
        Err(response) => return response,
    };
    // Ticket issuance must verify both terminal kind and owner; the ticket
    // becomes a one-time short-lived capability at websocket upgrade.
    if body.terminal_type == "local" && caller.role != Role::Admin {
        return forbidden("Only admin may create or attach a local PTY");
    }
    if body.terminal_type == "ssh" {
        let cid = body.connection_id.as_deref().unwrap_or("");
        if state.ssh_sessions.get_owned(
            &body.session_id, cid, &caller.id, caller.role == Role::Admin
        ).is_none() {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    let Some(digest) = token_digest_from_header(&headers) else {
        return unauthorized();
    };
    match state.tickets.issue_for(
        &body.session_id, &body.terminal_type, body.connection_id.as_deref(),
        &caller.id, digest,
    ) {
        Ok(ticket) => {
            // A concurrent rotation can happen between the initial role
            // check and insertion. Do not return a known-stale capability.
            if !principal_for_digest_async(&digest, &state.config, &state.store).await.ok().flatten()
                .is_some_and(|p| p.id == caller.id && p.role.permits(Role::Operator)
                    && (body.terminal_type != "local" || p.role == Role::Admin))
            {
                let _ = state.tickets.discard(&ticket);
                return unauthorized();
            }
            let mut response = Json(json!({"ticket":ticket,"expires_in_seconds":30})).into_response();
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(error) => match error.downcast_ref::<crate::tickets::TicketIssueFailure>() {
            Some(crate::tickets::TicketIssueFailure::Capacity { retry_after }) =>
                crate::rate_limit::rate_limited(*retry_after),
            Some(crate::tickets::TicketIssueFailure::Unavailable) =>
                StatusCode::SERVICE_UNAVAILABLE.into_response(),
            None => (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid WebSocket ticket scope"}))).into_response(),
        },
    }
}


#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VncTicketRequest {
    session_id: String,
    credential_id: String,
    port: u16,
}

/// Only the owner's saved credential may be selected. No inline secrets,
/// host/username overrides, PTY capability reuse, or network I/O here.
/// This endpoint is a capability foundation; there is no VNC socket yet.
async fn issue_vnc_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<VncTicketRequest>,
) -> Response {
    let (caller, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
        return forbidden("VNC requires an encrypted SSH vault and RBAC");
    }
    if !crate::terminal::valid_session_id(&body.session_id)
        || uuid::Uuid::parse_str(&body.credential_id).is_err()
        || !(5900..=5999).contains(&body.port)
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid VNC ticket scope"}))).into_response();
    }
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let store = state.store.clone();
    let tickets = state.tickets.clone();
    storage_job(store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        // Metadata is only an admission check. The future upgrade must
        // load and authenticate the exact encrypted record before dialing.
        let owned = || -> anyhow::Result<bool> {
            Ok(store.list_ssh_credentials(&caller.id)?.iter().any(|info|
                info.id == body.credential_id && info.owner_id == caller.id && info.validate().is_ok()))
        };
        match owned() {
            Ok(true) => {}
            Ok(false) => return StatusCode::NOT_FOUND.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
        let ticket = match tickets.issue_vnc_for(
            &body.session_id, &body.credential_id, body.port, &caller.id, digest,
        ) {
            Ok(token) => token,
            Err(error) => return match error.downcast_ref::<crate::tickets::TicketIssueFailure>() {
                Some(crate::tickets::TicketIssueFailure::Capacity { retry_after }) =>
                    crate::rate_limit::rate_limited(*retry_after),
                _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
            },
        };
        // Recheck after insertion; upgrade must independently revalidate
        // to cover a subsequent account rotation or credential deletion.
        let response = if lease.check().is_err() {
            unauthorized()
        } else {
            match owned() {
                Ok(true) => {
                    let mut response = Json(json!({"ticket":ticket,"expires_in_seconds":30})).into_response();
                    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                    return response;
                }
                Ok(false) => StatusCode::NOT_FOUND.into_response(),
                Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        };
        let _ = tickets.discard(&ticket);
        response
    }).await.unwrap_or_else(|response| response)
}

/// A distinct, bounded budget for storage operations. Once admitted, await
/// the actual result, not a deadline which might falsely imply rollback.
async fn storage_job<T: Send + 'static>(
    store: Arc<Store>, job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Response> {
    let permit = store.storage_slots.clone().try_acquire_owned().map_err(|_| {
        let mut response = (StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"detail":"STORAGE_BUSY"}))).into_response();
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    }).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn list_api_accounts(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let caller = match require_role(&headers, &state, Role::Admin).await {
        Ok(caller) => caller,
        Err(response) => return response,
    };
    let Some(digest) = token_digest_from_header(&headers) else {
        return unauthorized();
    };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Admin);
    storage_job(state.store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        match state.store.list_api_accounts(&state.config) {
            Ok(accounts) if lease.check().is_ok() => Json(json!({"accounts":accounts})).into_response(),
            Ok(_) => unauthorized(),
            Err(_) => forbidden("RBAC account management is disabled or unavailable"),
        }
    }).await.unwrap_or_else(|response| response)
}

/// Rotation uses fresh OS-random UUID v4 material and returns the plaintext
/// once. The SQLite row contains only its SHA-256 hash; the original env
/// token is no longer valid for this identity after the transaction commits.
async fn rotate_api_account(
    State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Admin).await {
        Ok(caller) => caller,
        Err(response) => return response,
    };
    let Some(original) = token_digest_from_header(&headers) else {
        return unauthorized();
    };
    if state.config.rbac_accounts.is_none() {
        return forbidden("RBAC account management requires multiuser mode");
    }
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple());
    let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
    // The blocking worker owns both the transaction and its exact-generation
    // cleanup. Disconnecting the HTTP waiter cannot skip post-commit cleanup.
    storage_job(state.store.clone(), move || {
        match state.store.rotate_api_token_checked(&state.config, &caller.id, &original, &id, digest) {
            Ok(displaced) => {
                // Do this only after SQLite commits the new hash. Otherwise a
                // concurrent request could still be authorized by the old key.
                let closed = displaced.as_ref().map_or(Ok(0), |digest| state.ssh_sessions.close_generation(&id, digest));
                let purged = displaced.as_ref().map_or(Ok(0), |digest| state.tickets.purge_generation(&id, digest));
                let clean = closed.is_ok() && purged.is_ok();
                let mut response = Json(json!({
                    "user_id":id,
                    "token":token,
                    "rotated":true,
                    "ssh_sessions_closed":closed.unwrap_or(0),
                    "pending_tickets_purged":purged.unwrap_or(0),
                    "cleanup_complete":clean,
                    "warning":"Save this token securely now; it will not be shown again."
                })).into_response();
                response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            }
            Err(err) if err.is::<StaleAdminAuthorization>() => unauthorized(),
            Err(_) => (StatusCode::CONFLICT, Json(json!({
                "detail":"Cannot rotate this RBAC account"
            }))).into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}


async fn revoke_api_account(
    State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Admin).await {
        Ok(caller) => caller,
        Err(response) => return response,
    };
    let Some(original) = token_digest_from_header(&headers) else {
        return unauthorized();
    };
    if state.config.rbac_accounts.is_none() {
        return forbidden("RBAC account management requires multiuser mode");
    }
    // The blocking worker owns both the transaction and its exact-generation
    // cleanup. Disconnecting the HTTP waiter cannot skip post-commit cleanup.
    storage_job(state.store.clone(), move || {
        match state.store.revoke_api_token_checked(&state.config, &caller.id, &original, &id) {
            Ok(displaced) => {
                let closed = displaced.as_ref().map_or(Ok(0), |digest| state.ssh_sessions.close_generation(&id, digest));
                let purged = displaced.as_ref().map_or(Ok(0), |digest| state.tickets.purge_generation(&id, digest));
                let clean = closed.is_ok() && purged.is_ok();
                Json(json!({
                    "user_id":id,"revoked":true,
                    "ssh_sessions_closed":closed.unwrap_or(0),
                    "pending_tickets_purged":purged.unwrap_or(0),
                    "cleanup_complete":clean,
                })).into_response()
            },
            Err(err) if err.is::<StaleAdminAuthorization>() => unauthorized(),
            Err(_) => (StatusCode::CONFLICT, Json(json!({
                "detail":"Cannot revoke unknown user or final active administrator"
            }))).into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}


async fn auth_setup_disabled() -> Response {
    // Never expose unauthenticated first-visitor-wins setup on the network.
    forbidden("Bootstrap is restricted to WINKTERM_WEB_ACCESS_KEY on the host")
}

/// Saving SSH credentials is explicitly opt-in, requires a server-side
/// 32-byte encryption key, and is available only to individual RBAC users.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveSshCredentialRequest {
    label: String,
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    username: String,
    auth_type: String,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    private_key: Option<String>,
    #[serde(default)]
    passphrase: Option<String>,
}

async fn save_ssh_credential(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<SaveSshCredentialRequest>,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(p) => p, Err(response) => return response,
    };
    if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
        return forbidden("Encrypted SSH vault requires RBAC and a configured master-key file");
    }
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Operator);
    let info = CredentialInfo {
        id: uuid::Uuid::new_v4().to_string(), owner_id: caller.id,
        label: request.label, host: request.host.to_ascii_lowercase(),
        port: request.port, username: request.username, auth_type: request.auth_type.clone(),
    };
    if info.validate().is_err() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SSH credential metadata"})))
            .into_response();
    }
    let credential = match (
        request.auth_type.as_str(),
        request.password.map(Zeroizing::new),
        request.private_key.map(Zeroizing::new),
        request.passphrase.map(Zeroizing::new),
    ) {
        ("password", Some(password), None, None) => SshCredential::Password(password),
        ("key", None, Some(pem), passphrase) => SshCredential::PrivateKey { pem, passphrase },
        _ => return (StatusCode::BAD_REQUEST, Json(json!({
            "detail":"Choose exactly one supported SSH authentication method"
        }))).into_response(),
    };
    if credential.validate().is_err() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SSH secret"}))).into_response();
    }
    storage_job(state.store.clone(), move || {
        match state.store.save_ssh_credential_checked(&info, &credential, &lease) {
        Ok(()) => {
            let mut response = (StatusCode::CREATED, Json(json!({"credential":info}))).into_response();
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(err) if err.is::<StaleStorageAuthorization>() => unauthorized(),
        Err(_) => (StatusCode::CONFLICT, Json(json!({
            "detail":"Cannot save encrypted SSH credential or account limit reached"
        }))).into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}

async fn list_saved_ssh_credentials(
    State(state): State<AppState>, headers: HeaderMap,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(p) => p, Err(response) => return response,
    };
    if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
        return forbidden("Encrypted SSH vault is disabled");
    }
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Operator);
    storage_job(state.store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        match state.store.list_ssh_credentials(&caller.id) {
        Ok(credentials) if lease.check().is_ok() => {
            let mut response = Json(json!({"credentials":credentials})).into_response();
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Ok(_) => unauthorized(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameSshCredentialRequest {
    expected_label: String,
    label: String,
}

async fn rename_ssh_credential(
    State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap,
    Json(request): Json<RenameSshCredentialRequest>,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(p) => p, Err(response) => return response,
    };
    if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
        return forbidden("Encrypted SSH vault is disabled");
    }
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let valid_label = |value: &str| !value.is_empty() && value.len() <= 80 &&
        !value.chars().any(char::is_control);
    if !valid_label(&request.expected_label) || !valid_label(&request.label) ||
        request.label.trim() != request.label {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SSH credential label"}))).into_response();
    }
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Operator);
    storage_job(state.store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        match state.store.rename_ssh_credential_checked(&id, &request.expected_label, &request.label, &lease) {
            Ok(Some(info)) => {
                let mut response = Json(json!({"credential":info})).into_response();
                response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            }
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(err) if err.is::<StaleStorageAuthorization>() => unauthorized(),
            Err(_) => (StatusCode::CONFLICT, Json(json!({
                "detail":"Cannot rename saved SSH credential; refresh the list and verify the vault"
            }))).into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplaceSshCredentialRequest {
    expected_label: String,
    label: String,
    host: String,
    port: u16,
    username: String,
    auth_type: String,
    fingerprint_sha256: String,
    password: Option<String>,
    private_key: Option<String>,
    passphrase: Option<String>,
}

async fn replace_ssh_credential(
    State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap,
    Json(request): Json<ReplaceSshCredentialRequest>,
) -> Response {
    let (caller, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value, Err(response) => return response,
    };
    if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
        return forbidden("Encrypted SSH vault is disabled");
    }
    let replacement = CredentialInfo {
        id: uuid::Uuid::new_v4().to_string(), owner_id: caller.id,
        label: request.label, host: request.host.to_ascii_lowercase(),
        port: request.port, username: request.username, auth_type: request.auth_type.clone(),
    };
    let valid_expected = !request.expected_label.is_empty() && request.expected_label.len() <= 80 &&
        !request.expected_label.chars().any(char::is_control);
    let fingerprint = request.fingerprint_sha256;
    if replacement.validate().is_err() || replacement.label.trim() != replacement.label ||
        !valid_expected || !fingerprint.starts_with("SHA256:") || fingerprint.len() > 128 ||
        fingerprint.chars().any(char::is_control) {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid replacement metadata"}))).into_response();
    }
    let secret = match (request.auth_type.as_str(), request.password.map(Zeroizing::new),
        request.private_key.map(Zeroizing::new), request.passphrase.map(Zeroizing::new)) {
        ("password", Some(password), None, None) => SshCredential::Password(password),
        ("key", None, Some(pem), passphrase) => SshCredential::PrivateKey {pem, passphrase},
        _ => return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Enter a new SSH secret"}))).into_response(),
    };
    if secret.validate().is_err() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SSH secret"}))).into_response();
    }
    storage_job(state.store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        match state.store.replace_ssh_credential_checked(&id,&request.expected_label,&replacement,&secret,&fingerprint,&lease) {
            Ok(Some(info)) => {
                let mut response = Json(json!({"credential":info})).into_response();
                response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            }
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(err) if err.is::<StaleStorageAuthorization>() => unauthorized(),
            Err(_) => (StatusCode::CONFLICT, Json(json!({"detail":"Replacement rejected; refresh the credential and verify host trust"}))).into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}

async fn delete_ssh_credential(
    State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(p) => p, Err(response) => return response,
    };
    if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
        return forbidden("Encrypted SSH vault is disabled");
    }
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Operator);
    storage_job(state.store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        match state.store.delete_ssh_credential_checked(&caller.id, &id, &lease) {
        Ok(true) => Json(json!({"deleted":true,"credential_id":id})).into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(err) if err.is::<StaleStorageAuthorization>() => unauthorized(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}

#[derive(Deserialize)]
struct StartSshSession {
    session_id: String,
    #[serde(default)]
    credential_id: Option<String>,
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    username: String,
    #[serde(default)]
    auth_type: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    private_key: Option<String>,
    #[serde(default)]
    passphrase: Option<String>,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
}

/// Explicitly start a verified remote PTY. Password is only used during SSH
/// authentication and never persisted or sent through a WS query parameter.
struct SshReservation {
    registry: Arc<RemoteSessions>,
    session_id: String,
    connection_id: String,
}

impl Drop for SshReservation {
    fn drop(&mut self) {
        self.registry.cancel(&self.session_id, &self.connection_id);
    }
}

async fn start_ssh_session(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(request): Json<StartSshSession>,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(p) => p,
        Err(response) => return response,
    };
    let original_digest = match token_digest_from_header(&headers) {
        Some(digest) => digest,
        None => return unauthorized(),
    };
    let password = request.password.map(Zeroizing::new);
    let private_key = request.private_key.map(Zeroizing::new);
    let passphrase = request.passphrase.map(Zeroizing::new);
    let target = SshTarget { host: request.host, port: request.port };
    if let Err(err) = target.validate() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response();
    }
    if request.username.trim().is_empty() || request.username.len() > 128
        || request.username.contains('\r') || request.username.contains('\n')
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SSH username"}))).into_response();
    }
    let credential = if let Some(saved_id) = request.credential_id.as_deref() {
        // A saved credential is exclusive with inline authentication fields.
        // ID enumeration never discloses foreign account credentials.
        if request.auth_type.is_some() || password.is_some()
            || private_key.is_some() || passphrase.is_some()
        {
            return (StatusCode::BAD_REQUEST, Json(json!({
                "detail":"Do not combine a saved credential ID with inline secrets"
            }))).into_response();
        }
        if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
            return forbidden("Encrypted SSH vault is disabled");
        }
        let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, original_digest, Role::Operator);
        match load_saved_credential(&state, &caller, &target, &request.username, saved_id, &lease).await {
            Ok(credential) => credential,
            Err(response) => return response,
        }
    } else {
        match (request.auth_type.as_deref().unwrap_or("password"),
            password, private_key, passphrase)
        {
            ("password", Some(password), None, None) => SshCredential::Password(password),
            ("key", None, Some(pem), passphrase) => SshCredential::PrivateKey { pem, passphrase },
            _ => return (StatusCode::BAD_REQUEST, Json(json!({
                "detail":"Choose password, private key or saved credential ID"
            }))).into_response(),
        }
    };
    if credential.validate().is_err() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SSH credentials"}))).into_response();
    }
    let cols = request.cols.unwrap_or(80);
    let rows = request.rows.unwrap_or(24);
    if !(20..=500).contains(&cols) || !(5..=200).contains(&rows) {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SSH PTY size"}))).into_response();
    }
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    // Attachment capabilities are minted by the trusted Rust server. A
    // client-selected connection ID might be predictable or reused.
    let connection_id = format!("conn-{}", uuid::Uuid::new_v4().simple());
    if let Err(err) = state.sessions.reserve_remote_bound(&state.ssh_sessions, &request.session_id, &connection_id, &caller.id, Some(original_digest)) {
        return (StatusCode::CONFLICT, Json(json!({"detail":err.to_string()}))).into_response();
    }

    let session_id = request.session_id;
    // If the HTTP future is dropped while connecting, cancel only this
    // reservation. A later connection using the same ID is not affected.
    let _reservation = SshReservation {
        registry: state.ssh_sessions.clone(), session_id: session_id.clone(),
        connection_id: connection_id.clone(),
    };
    let store = state.store.clone();
    let registry = state.ssh_sessions.clone();
    let cid = connection_id.clone();
    let pending_id = session_id.clone();
    let pending_registry = registry.clone();
    let config = state.config.clone();
    let owner = caller.id.clone();
    let result = permit.spawn(move || {
        let check = || {
            if !pending_registry.reservation_matches(&pending_id, &cid)
                || !principal_for_digest_live(&original_digest, &config, &store)
                    .is_some_and(|p| p.id == owner && p.role.permits(Role::Operator))
            {
                anyhow::bail!("SSH creation authorization expired or reservation cancelled");
            }
            Ok(())
        };
        RemoteTerminal::connect_checked(target, request.username, credential, cid.clone(), cols, rows, store.clone(), &check)
    }).await;

    match result {
        Ok(Ok(terminal)) => {
            // SSH handshakes may take seconds. Never complete a reservation
            // if its issuing token was rotated/revoked while connecting.
            let still_authenticated = principal_for_digest_async(
                &original_digest, &state.config, &state.store
            ).await.ok().flatten().is_some_and(|p| p.id == caller.id && p.role.permits(Role::Operator));
            if !still_authenticated {
                terminal.stop();
                registry.cancel(&session_id, &connection_id);
                return unauthorized();
            }
            match registry.finish(&session_id, terminal) {
            Ok(()) => {
                // A stale reservation inserted after a delayed cleanup
                // must not survive the final publication check.
                if !principal_for_digest_async(&original_digest, &state.config, &state.store).await.ok().flatten()
                    .is_some_and(|p| p.id == caller.id && p.role.permits(Role::Operator)) {
                    registry.close_owned(&session_id, &connection_id, &caller.id, false);
                    return unauthorized();
                }
                (StatusCode::CREATED, Json(json!({
                    "session_id":session_id, "connection_id":connection_id,
                    "type":"ssh", "status":"ready"
                }))).into_response()
            },
            Err(_) => (StatusCode::CONFLICT, Json(json!({
                "detail":"SSH session creation was cancelled"
            }))).into_response(),
            }
        },
        Ok(Err(_)) | Err(_) => {
            registry.cancel(&session_id, &connection_id);
            if !principal_for_digest_async(&original_digest, &state.config, &state.store).await.ok().flatten()
                .is_some_and(|p| p.id == caller.id && p.role.permits(Role::Operator)) {
                return unauthorized();
            }
            // Never put authentication details or server strings in HTTP errors.
            (StatusCode::BAD_GATEWAY, Json(json!({
                "detail":"SSH host validation, authentication or shell startup failed"
            }))).into_response()
        }
    }
}

/// SFTP credential selection is consistent across listing, one-shot file
/// operations and all resumable chunk actions. A saved UUID is a reference,
/// never proof of ownership; decrypt only for the authenticated web user and
/// exact SSH host/port/username. Inline secrets remain transient.
async fn load_saved_credential(
    state: &AppState, caller: &Principal, target: &SshTarget, username: &str,
    saved_id: &str, lease: &ApiLease,
) -> Result<SshCredential, Response> {
    let store = state.store.clone();
    let owner = caller.id.clone();
    let target = target.clone();
    let username = username.to_owned();
    let saved_id = saved_id.to_owned();
    let lease = lease.clone();
    storage_job(store.clone(), move || {
        if lease.check().is_err() { return Err(unauthorized()); }
        let result = store.load_ssh_credential(&owner, &saved_id, &target, &username);
        if lease.check().is_err() { return Err(unauthorized()); }
        match result {
            Ok(Some(secret)) => Ok(secret),
            Ok(None) => Err(StatusCode::NOT_FOUND.into_response()),
            Err(_) => Err((StatusCode::BAD_REQUEST, Json(json!({
                "detail":"Saved SSH credential could not be decrypted"
            }))).into_response()),
        }
    }).await?
}

async fn resolve_sftp_credential(
    state: &AppState, caller: &Principal, target: &SshTarget, username: &str,
    lease: &ApiLease,
    credential_id: Option<String>, auth_type: Option<String>,
    password: Option<String>, private_key: Option<String>, passphrase: Option<String>,
) -> Result<SshCredential, Response> {
    let password = password.map(Zeroizing::new);
    let private_key = private_key.map(Zeroizing::new);
    let passphrase = passphrase.map(Zeroizing::new);
    let credential = if let Some(saved_id) = credential_id {
        if auth_type.is_some() || password.is_some()
            || private_key.is_some() || passphrase.is_some()
        {
            return Err((StatusCode::BAD_REQUEST, Json(json!({
                "detail":"Cannot combine saved credential ID with inline SSH secrets"
            }))).into_response());
        }
        if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
            return Err(forbidden("Encrypted SSH vault is disabled"));
        }
        load_saved_credential(state, caller, target, username, &saved_id, lease).await?
    } else {
        match (auth_type.as_deref().unwrap_or("password"), password, private_key, passphrase) {
            ("password", Some(password), None, None) => SshCredential::Password(password),
            ("key", None, Some(pem), passphrase) => SshCredential::PrivateKey { pem, passphrase },
            _ => return Err((StatusCode::BAD_REQUEST, Json(json!({
                "detail":"Invalid SSH credentials"
            }))).into_response()),
        }
    };
    if credential.validate().is_err() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({
            "detail":"Invalid SSH credentials"
        }))).into_response());
    }
    Ok(credential)
}

#[derive(Deserialize)]
struct SftpListRequest {
    #[serde(default)]
    credential_id: Option<String>,
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    username: String,
    #[serde(default)]
    auth_type: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    private_key: Option<String>,
    #[serde(default)]
    passphrase: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

/// Read-only SFTP list. No credentials or remote paths are retained.
async fn list_sftp_directory(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(request): Json<SftpListRequest>,
) -> Response {
    let (caller, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(authorized) => authorized,
        Err(response) => return response,
    };
    let target = SshTarget { host: request.host, port: request.port };
    let path = request.path.unwrap_or_else(|| ".".to_owned());
    if target.validate().is_err() || sftp::validate_relative_path(&path).is_err()
        || request.username.trim().is_empty() || request.username.len() > 128
        || request.username.contains('\r') || request.username.contains('\n')
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SFTP request"}))).into_response();
    }
    let credential = match resolve_sftp_credential(
        &state, &caller, &target, &request.username, &lease,
        request.credential_id, request.auth_type, request.password,
        request.private_key, request.passphrase,
    ).await {
        Ok(secret) => secret, Err(response) => return response,
    };
    let store = state.store.clone();
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let work_lease = lease.clone();
    let result = permit.spawn(move || {
        sftp::list_directory_checked(
            target, request.username, credential, path, &store,
            &|| work_lease.check(),
        )
    }).await;
    if lease.check_async().await.is_err() { return unauthorized(); }
    match result {
        Ok(Ok(listing)) => Json(json!({"directory":listing})).into_response(),
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY, Json(json!({
            "detail":"SFTP request failed; check host trust, credentials and directory access"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}


#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SftpMkdirRequest {
    credential_id: Option<String>,
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    username: String,
    auth_type: Option<String>,
    password: Option<String>,
    private_key: Option<String>,
    passphrase: Option<String>,
    path: String,
}

async fn create_sftp_directory(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(request): Json<SftpMkdirRequest>,
) -> Response {
    let (caller, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value, Err(response) => return response,
    };
    let target = SshTarget {host:request.host,port:request.port};
    if target.validate().is_err() || sftp::validate_relative_path(&request.path).is_err()
        || request.path == "." || request.username.trim().is_empty()
        || request.username.len() > 128 || request.username.chars().any(char::is_control)
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SFTP directory request"}))).into_response();
    }
    let credential = match resolve_sftp_credential(
        &state,&caller,&target,&request.username,&lease,
        request.credential_id,request.auth_type,request.password,
        request.private_key,request.passphrase,
    ).await {
        Ok(secret) => secret, Err(response) => return response,
    };
    let store = state.store.clone();
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit, Err(response) => return response,
    };
    let work_lease = lease.clone();
    let result = permit.spawn(move || sftp::create_directory_checked(
        target,request.username,credential,request.path,&store,&|| work_lease.check(),
    )).await;
    if lease.check_async().await.is_err() { return unauthorized(); }
    match result {
        Ok(Ok(directory)) => {
            let mut response = (StatusCode::CREATED,Json(json!({"directory":directory}))).into_response();
            response.headers_mut().insert(header::CACHE_CONTROL,HeaderValue::from_static("no-store"));
            response
        }
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY,Json(json!({
            "detail":"Directory creation not confirmed; refresh the remote directory before retrying"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SftpRenameRequest {
    credential_id: Option<String>,
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    username: String,
    auth_type: Option<String>,
    password: Option<String>,
    private_key: Option<String>,
    passphrase: Option<String>,
    path: String,
    new_name: String,
    is_dir: bool,
}

async fn rename_sftp_entry(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(request): Json<SftpRenameRequest>,
) -> Response {
    let (caller,lease) = match require_transfer_lease(&headers,&state).await {
        Ok(value) => value, Err(response) => return response,
    };
    let target = SshTarget {host:request.host,port:request.port};
    if target.validate().is_err() || sftp::validate_rename_path(&request.path,&request.new_name).is_err()
        || request.username.trim().is_empty() || request.username.len() > 128
        || request.username.chars().any(char::is_control)
    {
        return (StatusCode::BAD_REQUEST,Json(json!({"detail":"Invalid SFTP rename request"}))).into_response();
    }
    let credential = match resolve_sftp_credential(
        &state,&caller,&target,&request.username,&lease,
        request.credential_id,request.auth_type,request.password,
        request.private_key,request.passphrase,
    ).await { Ok(secret) => secret, Err(response) => return response };
    let store = state.store.clone();
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit, Err(response) => return response,
    };
    let work_lease = lease.clone();
    let result = permit.spawn(move || sftp::rename_entry_checked(
        target,request.username,credential,request.path,request.new_name,request.is_dir,
        &store,&|| work_lease.check(),
    )).await;
    if lease.check_async().await.is_err() { return unauthorized(); }
    match result {
        Ok(Ok(entry)) => {
            let mut response = Json(json!({"entry":entry})).into_response();
            response.headers_mut().insert(header::CACHE_CONTROL,HeaderValue::from_static("no-store"));
            response
        }
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY,Json(json!({
            "detail":"Rename not confirmed; refresh the remote directory before retrying"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SftpDeleteRequest {
    credential_id: Option<String>,
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    username: String,
    auth_type: Option<String>,
    password: Option<String>,
    private_key: Option<String>,
    passphrase: Option<String>,
    path: String,
    confirmation: String,
    is_dir: bool,
}

async fn delete_sftp_entry(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(request): Json<SftpDeleteRequest>,
) -> Response {
    let (caller,lease) = match require_transfer_lease(&headers,&state).await {
        Ok(value) => value, Err(response) => return response,
    };
    let target = SshTarget {host:request.host,port:request.port};
    if target.validate().is_err() || sftp::validate_delete_path(&request.path,&request.confirmation).is_err()
        || request.username.trim().is_empty() || request.username.len() > 128
        || request.username.chars().any(char::is_control)
    {
        return (StatusCode::BAD_REQUEST,Json(json!({"detail":"Invalid SFTP deletion request or confirmation"}))).into_response();
    }
    let credential = match resolve_sftp_credential(
        &state,&caller,&target,&request.username,&lease,
        request.credential_id,request.auth_type,request.password,
        request.private_key,request.passphrase,
    ).await { Ok(secret) => secret, Err(response) => return response };
    let store = state.store.clone();
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit, Err(response) => return response,
    };
    let work_lease = lease.clone();
    let result = permit.spawn(move || sftp::delete_entry_checked(
        target,request.username,credential,request.path,request.confirmation,request.is_dir,
        &store,&|| work_lease.check(),
    )).await;
    if lease.check_async().await.is_err() { return unauthorized(); }
    match result {
        Ok(Ok(entry)) => {
            let mut response = Json(json!({"entry":entry})).into_response();
            response.headers_mut().insert(header::CACHE_CONTROL,HeaderValue::from_static("no-store"));
            response
        }
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY,Json(json!({
            "detail":"Deletion not confirmed; refresh directory before retrying. Directories must be empty"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
struct SftpFileRequest {
    #[serde(default)]
    credential_id: Option<String>,
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    username: String,
    #[serde(default)]
    auth_type: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    private_key: Option<String>,
    #[serde(default)]
    passphrase: Option<String>,
    path: String,
    #[serde(default)]
    data_base64: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    offset: Option<u64>,
    #[serde(default)]
    expected_total: Option<u64>,
    #[serde(default)]
    expected_modified: Option<u64>,
}

enum FileAction {
    Download,
    Upload,
}

async fn download_sftp_range(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(request): Json<SftpFileRequest>,
) -> Response {
    let (caller, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(authorized) => authorized,
        Err(response) => return response,
    };
    let target = SshTarget { host: request.host, port: request.port };
    if target.validate().is_err() || sftp::validate_relative_path(&request.path).is_err()
        || request.path == "." || request.username.trim().is_empty()
        || request.username.len() > 128 || request.username.contains('\r')
        || request.username.contains('\n') || request.username.contains('\0')
        || request.data_base64.is_some() || request.sha256.is_some()
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SFTP ranged download request"}))).into_response();
    }
    // Reject extreme offsets before even establishing the SSH connection.
    let offset = request.offset.unwrap_or(0);
    if offset >= 32 * 1024 * 1024 || request.expected_total.is_some_and(|n| n > 32 * 1024 * 1024) {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Ranged SFTP file exceeds limit"}))).into_response();
    }
    let credential = match resolve_sftp_credential(
        &state, &caller, &target, &request.username, &lease,
        request.credential_id, request.auth_type, request.password,
        request.private_key, request.passphrase,
    ).await {
        Ok(secret) => secret, Err(response) => return response,
    };
    let store = state.store.clone();
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let work_lease = lease.clone();
    let result = permit.spawn(move || sftp::download_range_checked(
        target, request.username, credential, request.path,
        offset, request.expected_total, request.expected_modified, &store,
        &|| work_lease.check(),
    )).await;
    if lease.check_async().await.is_err() { return unauthorized(); }
    match result {
        Ok(Ok(range)) => Json(json!({"range":range})).into_response(),
        Ok(Err(_)) => (StatusCode::CONFLICT, Json(json!({
            "detail":"SFTP range failed, file changed or exceeded 32 MiB"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn download_sftp_file(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(request): Json<SftpFileRequest>,
) -> Response {
    transfer_sftp_file(state, work, headers, request, FileAction::Download).await
}

async fn upload_sftp_file(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(request): Json<SftpFileRequest>,
) -> Response {
    transfer_sftp_file(state, work, headers, request, FileAction::Upload).await
}

async fn transfer_sftp_file(
    state: AppState,
    work: Arc<WorkLimiter>,
    headers: HeaderMap,
    request: SftpFileRequest,
    action: FileAction,
) -> Response {
    let (caller, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(authorized) => authorized,
        Err(response) => return response,
    };
    let target = SshTarget { host: request.host, port: request.port };
    if target.validate().is_err() || sftp::validate_relative_path(&request.path).is_err()
        || request.path == "." || request.username.trim().is_empty()
        || request.username.len() > 128 || request.username.contains('\r')
        || request.username.contains('\n')
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SFTP file request"}))).into_response();
    }

    // Validate untrusted size, base64 and checksum before opening a socket.
    let upload = match action {
        FileAction::Upload => match (request.data_base64, request.sha256) {
            (Some(data), Some(hash)) => {
                if sftp::validate_upload_payload(&data, &hash).is_err() {
                    return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SFTP file payload or SHA256"}))).into_response();
                }
                Some((data, hash))
            }
            _ => return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Upload data and SHA256 are required"}))).into_response(),
        },
        FileAction::Download => {
            if request.data_base64.is_some() || request.sha256.is_some() {
                return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Download cannot include upload data"}))).into_response();
            }
            None
        }
    };
    let credential = match resolve_sftp_credential(
        &state, &caller, &target, &request.username, &lease,
        request.credential_id, request.auth_type, request.password,
        request.private_key, request.passphrase,
    ).await {
        Ok(secret) => secret, Err(response) => return response,
    };
    let store = state.store.clone();
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let work_lease = lease.clone();
    let result = permit.spawn(move || match upload {
        Some((data, hash)) => sftp::upload_file_checked(
            target, request.username, credential, request.path, data, hash, &store,
            &|| work_lease.check(),
        ).map(|file| json!({"file":file})),
        None => sftp::download_file_checked(
            target, request.username, credential, request.path, &store,
            &|| work_lease.check(),
        ).map(|file| json!({"file":file})),
    }).await;
    if lease.check_async().await.is_err() { return unauthorized(); }
    match result {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY, Json(json!({
            "detail":"SFTP transfer denied or failed; check host trust, path and file size"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Multi-request bounded transfer. Credentials are provided for each
/// authenticated SSH operation and never retained by UploadRegistry.
#[derive(Deserialize)]
struct ChunkUploadRequest {
    #[serde(default)]
    credential_id: Option<String>,
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    username: String,
    #[serde(default)]
    auth_type: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    private_key: Option<String>,
    #[serde(default)]
    passphrase: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    upload_id: Option<String>,
    #[serde(default)]
    offset: Option<u64>,
    #[serde(default)]
    total_bytes: Option<u64>,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    data_base64: Option<String>,
}

#[derive(Clone, Copy)]
enum ChunkAction {
    Start,
    Write,
    Status,
    List,
    Finish,
    Abort,
}

async fn start_chunk_upload(State(state): State<AppState>, Extension(work): Extension<Arc<WorkLimiter>>, headers: HeaderMap, Json(body): Json<ChunkUploadRequest>) -> Response {
    chunk_upload(state, work, headers, body, ChunkAction::Start).await
}
async fn write_chunk_upload(State(state): State<AppState>, Extension(work): Extension<Arc<WorkLimiter>>, headers: HeaderMap, Json(body): Json<ChunkUploadRequest>) -> Response {
    chunk_upload(state, work, headers, body, ChunkAction::Write).await
}
async fn status_chunk_upload(State(state): State<AppState>, Extension(work): Extension<Arc<WorkLimiter>>, headers: HeaderMap, Json(body): Json<ChunkUploadRequest>) -> Response {
    chunk_upload(state, work, headers, body, ChunkAction::Status).await
}
async fn list_chunk_uploads(State(state): State<AppState>, Extension(work): Extension<Arc<WorkLimiter>>, headers: HeaderMap, Json(body): Json<ChunkUploadRequest>) -> Response {
    chunk_upload(state, work, headers, body, ChunkAction::List).await
}
async fn finish_chunk_upload(State(state): State<AppState>, Extension(work): Extension<Arc<WorkLimiter>>, headers: HeaderMap, Json(body): Json<ChunkUploadRequest>) -> Response {
    chunk_upload(state, work, headers, body, ChunkAction::Finish).await
}
async fn abort_chunk_upload(State(state): State<AppState>, Extension(work): Extension<Arc<WorkLimiter>>, headers: HeaderMap, Json(body): Json<ChunkUploadRequest>) -> Response {
    chunk_upload(state, work, headers, body, ChunkAction::Abort).await
}

async fn chunk_upload(
    state: AppState, work: Arc<WorkLimiter>, headers: HeaderMap, body: ChunkUploadRequest, action: ChunkAction,
) -> Response {
    let (caller, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(authorized) => authorized,
        Err(response) => return response,
    };
    let target = SshTarget { host: body.host, port: body.port };
    let username = body.username;
    if target.validate().is_err() || username.trim().is_empty() || username.len() > 128
        || username.contains('\r') || username.contains('\n') || username.contains('\0')
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SSH target or username"}))).into_response();
    }
    let upload_id = body.upload_id;
    let path = body.path;
    let offset = body.offset;
    let total_bytes = body.total_bytes;
    let sha256 = body.sha256;
    let data_base64 = body.data_base64;
    let credential = match resolve_sftp_credential(
        &state, &caller, &target, &username, &lease,
        body.credential_id, body.auth_type, body.password,
        body.private_key, body.passphrase,
    ).await {
        Ok(secret) => Some(secret), Err(response) => return response,
    };

    // Reject size, chunk checksum and offsets *before* connecting to SSH.
    let valid = match action {
        ChunkAction::Start =>
            path.as_deref().is_some_and(|p| sftp::validate_relative_path(p).is_ok() && p != ".")
            && total_bytes.is_some_and(|n| (1..=sftp_chunk::MAX_UPLOAD_BYTES).contains(&n))
            && sha256.as_deref().is_some_and(|h| sftp_chunk::validate_hex_sha256(h).is_ok())
            && upload_id.is_none() && offset.is_none() && data_base64.is_none(),
        ChunkAction::Write =>
            upload_id.as_deref().is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            && offset.is_some()
            && data_base64.as_deref().zip(sha256.as_deref())
                .is_some_and(|(data, hash)| sftp_chunk::decode_chunk(data, hash).is_ok()),
        ChunkAction::Status | ChunkAction::Finish | ChunkAction::Abort =>
            upload_id.as_deref().is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            && data_base64.is_none() && sha256.is_none() && offset.is_none(),
        ChunkAction::List => upload_id.is_none() && path.is_none() && offset.is_none()
            && total_bytes.is_none() && sha256.is_none() && data_base64.is_none(),
    };
    if !valid {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid resumable SFTP request"}))).into_response();
    }

    let registry = state.upload_sessions.clone();
    let store = state.store.clone();
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let work_lease = lease.clone();
    let result = permit.spawn(move || {
        let check = || work_lease.check();
        check()?;
        // Authenticated caller is captured from the access-key authorization
        // check, never read from an untrusted JSON owner_id field.
        let actor = UploadActor { id: &caller.id, is_admin: caller.role == Role::Admin };
        let value = match action {
            ChunkAction::Start => registry.start_owned_checked(
                target, username, credential.ok_or_else(|| anyhow::anyhow!("SSH credential required"))?,
                path.ok_or_else(|| anyhow::anyhow!("Upload path required"))?,
                total_bytes.ok_or_else(|| anyhow::anyhow!("Upload total size required"))?,
                sha256.ok_or_else(|| anyhow::anyhow!("Upload SHA256 required"))?,
                &store, &caller.id, &check,
            ).map(|upload| json!({"upload":upload})),
            ChunkAction::Write => registry.write_as_checked(
                upload_id.as_deref().ok_or_else(|| anyhow::anyhow!("Upload ID required"))?,
                target, username, credential.ok_or_else(|| anyhow::anyhow!("SSH credential required"))?,
                offset.ok_or_else(|| anyhow::anyhow!("Upload offset required"))?,
                data_base64.as_deref().ok_or_else(|| anyhow::anyhow!("Chunk data required"))?,
                sha256.as_deref().ok_or_else(|| anyhow::anyhow!("Chunk digest required"))?,
                &store, actor, &check,
            ).map(|upload| json!({"upload":upload})),
            ChunkAction::Status => {
                // A shared WinkTerm access key and guessed UUID are not
                // proof of ownership. Require a fresh, pinned SSH login
                // before revealing a remote account's upload metadata.
                let credential = credential.ok_or_else(|| anyhow::anyhow!("SSH credential required"))?;
                let ssh = ssh::VerifiedSshSession::connect(target.clone(), &store)?;
                ssh.authenticate(&username, &credential)?;
                check()?;
                drop(credential);
                registry.status_as(
                    upload_id.as_deref().ok_or_else(|| anyhow::anyhow!("Upload ID required"))?,
                    &target, &username, actor,
                ).map(|upload| json!({"upload":upload}))
            },
            ChunkAction::List => {
                let credential = credential.ok_or_else(|| anyhow::anyhow!("SSH credential required"))?;
                let ssh = ssh::VerifiedSshSession::connect(target.clone(), &store)?;
                ssh.authenticate(&username, &credential)?;
                check()?;
                drop(credential);
                registry.list_for_actor(&target, &username, actor)
                    .map(|uploads| json!({"uploads":uploads}))
            },
            ChunkAction::Finish => registry.finish_as_checked(
                upload_id.as_deref().ok_or_else(|| anyhow::anyhow!("Upload ID required"))?,
                target, username, credential.ok_or_else(|| anyhow::anyhow!("SSH credential required"))?,
                &store, actor, &check,
            ).map(|upload| json!({"upload":upload, "completed":true})),
            ChunkAction::Abort => registry.abort_as_checked(
                upload_id.as_deref().ok_or_else(|| anyhow::anyhow!("Upload ID required"))?,
                target, username, credential.ok_or_else(|| anyhow::anyhow!("SSH credential required"))?,
                &store, actor, &check,
            ).map(|aborted| json!({"aborted":aborted})),
        };
        check()?;
        value
    }).await;
    if lease.check_async().await.is_err() { return unauthorized(); }
    match result {
        Ok(Ok(data)) => Json(data).into_response(),
        Ok(Err(_)) => (StatusCode::CONFLICT, Json(json!({
            "detail":"Upload failed; check SSH trust, credentials, offset, destination and remaining size"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Shared redacted and deterministic inventory for REST and the live feed.
fn visible_sessions(state: &AppState, caller: &Principal) -> anyhow::Result<Vec<Value>> {
    let ids = if caller.role == Role::Admin { state.sessions.list_ids()? } else { Vec::new() };
    let mut sessions = ids.into_iter().map(|id|
        json!({"session_id":id,"id":id,"type":"local","user_visible":true})
    ).collect::<Vec<_>>();
    // Operators see only their own SSH sessions; administrators see all.
    // Never expose SSH attachment capabilities.
    sessions.extend(state.ssh_sessions.list_visible(&caller.id, caller.role == Role::Admin)
        .into_iter().map(|(id, _)| json!({"session_id":id,"id":id,"type":"ssh","user_visible":true})));
    sessions.sort_by(|a,b| a["type"].as_str().cmp(&b["type"].as_str())
        .then(a["id"].as_str().cmp(&b["id"].as_str())));
    Ok(sessions)
}

async fn list_sessions(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(p) => p,
        Err(response) => return response,
    };
    match visible_sessions(&state, &caller) {
        Ok(sessions) => {
            let mut response = Json(json!({"sessions":sessions})).into_response();
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

// Separate admission pool from SSH/SFTP and interactive WebSockets. Each
// connected feed holds a permit until the stream future/body is dropped.
#[derive(Clone, Default)]
struct SessionFeedLimiter(Arc<WorkLimiter>);

struct SessionFeed {
    state: AppState,
    caller: Principal,
    lease: ApiLease,
    _permit: crate::work_limit::WorkPermit,
    last: Option<Vec<Value>>,
    tick: tokio::time::Interval,
    sent: std::time::Instant,
}

async fn session_events(
    State(state): State<AppState>,
    Extension(limiter): Extension<SessionFeedLimiter>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if !origin_allowed(&headers, &state.config) {
        return forbidden("Unexpected session stream origin");
    }
    let (caller, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    // Header-only auth; do not recreate the legacy query-string secret.
    if uri.query().is_some() { return StatusCode::BAD_REQUEST.into_response(); }
    let permit = match limiter.0.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(500));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let feed = SessionFeed { state, caller, lease, _permit: permit, last: None,
        tick, sent: std::time::Instant::now() };
    // No background task/queue; backpressure bounds memory to one roster.
    // Every emitted event checks the original credential and captured role.
    let stream = futures_util::stream::unfold(feed, |mut feed| async move {
        loop {
            feed.tick.tick().await;
            if feed.lease.check_role_async(feed.caller.role).await.is_err() { return None; }
            let rows = visible_sessions(&feed.state, &feed.caller).ok()?;
            if feed.lease.check_role_async(feed.caller.role).await.is_err() { return None; }
            let event = if feed.last.as_ref() != Some(&rows) {
                let data = serde_json::to_string(&json!({"sessions":rows})).ok()?;
                feed.last = Some(rows);
                Some(Event::default().event("snapshot").data(data))
            } else if feed.sent.elapsed() >= std::time::Duration::from_secs(4) {
                Some(Event::default().event("heartbeat").data("{}"))
            } else { None };
            if let Some(event) = event {
                feed.sent = std::time::Instant::now();
                return Some((Ok::<_, std::convert::Infallible>(event), feed));
            }
        }
    });
    let mut response = Sse::new(stream).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no"));
    response
}


async fn close_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(p) => p,
        Err(response) => return response,
    };
    // Serialize route selection and close with both creation paths.
    // A capability-bearing request is SSH-only even after the old SSH
    // reservation disappears and its public ID is reused by a local PTY.
    let _namespace = match state.sessions.lock_namespace() {
        Ok(guard) => guard,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let admin = caller.role == Role::Admin;
    if let Some(value) = headers.get("x-ssh-connection-id") {
        let connection_id = match value.to_str() {
            Ok(value) if !value.is_empty() => value,
            _ => return StatusCode::FORBIDDEN.into_response(),
        };
        if !state.ssh_sessions.owns(&id, &caller.id, admin) {
            return StatusCode::NOT_FOUND.into_response();
        }
        return if state.ssh_sessions.close_owned(&id, connection_id, &caller.id, admin) {
            Json(json!({"ok":true,"session_id":id})).into_response()
        } else {
            StatusCode::FORBIDDEN.into_response()
        };
    }
    if !admin {
        return if state.ssh_sessions.owns(&id, &caller.id, false) {
            StatusCode::FORBIDDEN.into_response()
        } else {
            StatusCode::NOT_FOUND.into_response()
        };
    }
    if state.ssh_sessions.has_id(&id) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match state.sessions.close(&id) {
        Ok(true) => Json(json!({"ok":true,"session_id":id})).into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}


/// Observe a host key without authenticating or executing any commands.
/// The fingerprint MUST be verified via an independent trusted channel.
async fn probe_ssh_host(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(target): Json<SshTarget>,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(caller) => caller,
        Err(response) => return response,
    };
    if let Err(err) = target.validate() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response();
    }
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Operator);
    let work_lease = lease.clone();
    let store = state.store.clone();
    let result = permit.spawn(move || {
        work_lease.check().map_err(|_| StaleStorageAuthorization)?;
        let observed = ssh::probe_host(target)?;
        work_lease.check().map_err(|_| StaleStorageAuthorization)?;
        let status = store.check_ssh_host_key(&observed)?;
        work_lease.check().map_err(|_| StaleStorageAuthorization)?;
        Ok::<_, anyhow::Error>((observed, status))
    }).await;
    if lease.check_async().await.is_err() { return unauthorized(); }
    match result {
        Ok(Ok((observed, status))) => Json(json!({
            "host":observed.host, "port":observed.port,
            "algorithm":observed.algorithm,
            "fingerprint_sha256":observed.fingerprint_sha256,
            "trust":status,
            "warning":"Verify this fingerprint independently before trusting it."
        })).into_response(),
        Ok(Err(err)) if err.is::<StaleStorageAuthorization>() => unauthorized(),
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY, Json(json!({
            "detail":"SSH handshake/host key inspection failed"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
struct TrustHostRequest {
    host: String,
    #[serde(default = "default_ssh_port_for_api")]
    port: u16,
    expected_fingerprint_sha256: String,
}
fn default_ssh_port_for_api() -> u16 { 22 }

/// Pin only a freshly observed key whose SHA-256 fingerprint matches the user's
/// out-of-band expectation. Existing pins can never be silently replaced.
async fn trust_ssh_host(
    State(state): State<AppState>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    headers: HeaderMap,
    Json(body): Json<TrustHostRequest>,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Admin).await {
        Ok(caller) => caller,
        Err(response) => return response,
    };
    let target = SshTarget { host: body.host, port: body.port };
    if let Err(err) = target.validate() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response();
    }
    if !body.expected_fingerprint_sha256.starts_with("SHA256:")
        || body.expected_fingerprint_sha256.len() != 50
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SHA-256 SSH fingerprint"}))).into_response();
    }
    let permit = match work.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Admin);
    let store = state.store.clone();
    match permit.spawn(move || {
        lease.check().map_err(|_| StaleStorageAuthorization)?;
        let observed = ssh::probe_host(target)?;
        lease.check().map_err(|_| StaleStorageAuthorization)?;
        if !bool::from(
            observed.fingerprint_sha256.as_bytes().ct_eq(body.expected_fingerprint_sha256.as_bytes())
        ) {
            return Ok::<_, anyhow::Error>((None, observed.fingerprint_sha256));
        }
        let result = store.pin_ssh_host_key_checked(&observed, &lease)?;
        Ok((Some(result), observed.fingerprint_sha256))
    }).await {
        Ok(Ok((None, _))) => (StatusCode::CONFLICT, Json(json!({
            "detail":"Observed SSH key does not match confirmed fingerprint"
        }))).into_response(),
        Ok(Ok((Some(PinResult::Changed), _))) => (StatusCode::CONFLICT, Json(json!({
            "detail":"SSH host key was changed; existing trusted pin preserved"
        }))).into_response(),
        Ok(Ok((Some(outcome), fingerprint))) => Json(json!({
            "trust":HostTrust::Trusted,
            "result":outcome,
            "fingerprint_sha256":fingerprint
        })).into_response(),
        Ok(Err(err)) if err.is::<StaleStorageAuthorization>() => unauthorized(),
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY, Json(json!({
            "detail":"SSH handshake/verification failed"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

// The chat API exposes only the authenticated caller's conversations,
// including for administrators. No cache of private history at proxies.
fn chat_response(mut response: Response) -> Response {
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn chat_storage_error(err: anyhow::Error) -> Response {
    if err.is::<StaleStorageAuthorization>() { unauthorized() }
    else { StatusCode::INTERNAL_SERVER_ERROR.into_response() }
}

async fn list_chat_conversations(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let (_, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value, Err(response) => return chat_response(response),
    };
    chat_response(storage_job(state.store.clone(), move || {
        match state.store.list_chat(&lease) {
            Ok(conversations) => Json(json!({"conversations":conversations})).into_response(),
            Err(err) => chat_storage_error(err),
        }
    }).await.unwrap_or_else(|response| response))
}

async fn read_chat_conversation(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (_, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value, Err(response) => return chat_response(response),
    };
    if !crate::ai_chat::valid_conversation_id(&id) { return chat_response(StatusCode::BAD_REQUEST.into_response()); }
    chat_response(storage_job(state.store.clone(), move || {
        match state.store.read_chat(&lease, &id) {
            Ok(Some(conversation)) => Json(json!({"conversation":conversation})).into_response(),
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(err) => chat_storage_error(err),
        }
    }).await.unwrap_or_else(|response| response))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatTitle { title: String, expected_title: String }

async fn rename_chat_conversation(State(state): State<AppState>, headers: HeaderMap,
    Path(id): Path<String>, Json(body): Json<ChatTitle>) -> Response
{
    let (_, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value, Err(response) => return chat_response(response),
    };
    if !crate::ai_chat::valid_conversation_id(&id) || body.title.len() > 256
        || body.title.chars().any(char::is_control) || body.expected_title.len() > 256
        || body.expected_title.chars().any(char::is_control) {
        return chat_response(StatusCode::BAD_REQUEST.into_response());
    }
    chat_response(storage_job(state.store.clone(), move || {
        match state.store.rename_chat(&lease, &id, &body.expected_title, body.title.trim()) {
            Ok(Some(true)) => Json(json!({"success":true})).into_response(),
            Ok(Some(false)) => StatusCode::CONFLICT.into_response(),
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(err) => chat_storage_error(err),
        }
    }).await.unwrap_or_else(|response| response))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatTitleConsent { consent: bool }

async fn suggest_chat_title(State(state): State<AppState>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>, headers: HeaderMap,
    Path(id): Path<String>, body: Result<Json<ChatTitleConsent>, axum::extract::rejection::JsonRejection>
) -> Response {
    let (_, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value, Err(response) => return chat_response(response),
    };
    if !crate::ai_chat::valid_conversation_id(&id) || !matches!(body, Ok(Json(ChatTitleConsent { consent: true }))) {
        return chat_response(StatusCode::BAD_REQUEST.into_response());
    }
    let db = state.store.clone();
    let auth = lease.clone();
    let lookup = id.clone();
    let snapshot = match storage_job(state.store.clone(), move || db.read_chat(&auth, &lookup)).await {
        Ok(Ok(Some(value))) => value,
        Ok(Ok(None)) => return chat_response(StatusCode::NOT_FOUND.into_response()),
        Ok(Err(err)) => return chat_response(chat_storage_error(err)),
        Err(response) => return chat_response(response),
    };
    if snapshot.messages.is_empty() { return chat_response(StatusCode::CONFLICT.into_response()); }
    let Some(runtime) = chat else { return chat_response(StatusCode::SERVICE_UNAVAILABLE.into_response()); };
    let result = runtime.suggest_title(state.store.clone(), lease.clone(), snapshot).await;
    if lease.check_async().await.is_err() { return chat_response(unauthorized()); }
    chat_response(match result {
        Ok(title) => Json(json!({"title":title})).into_response(),
        Err(_) => (StatusCode::BAD_GATEWAY, Json(json!({"detail":"Title suggestion unavailable"}))).into_response(),
    })
}

async fn delete_chat_conversation(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (_, lease) = match require_transfer_lease(&headers, &state).await {
        Ok(value) => value, Err(response) => return chat_response(response),
    };
    if !crate::ai_chat::valid_conversation_id(&id) { return chat_response(StatusCode::BAD_REQUEST.into_response()); }
    chat_response(storage_job(state.store.clone(), move || {
        match state.store.delete_chat(&lease, &id) {
            Ok(()) => Json(json!({"success":true})).into_response(),
            Err(err) => chat_storage_error(err),
        }
    }).await.unwrap_or_else(|response| response))
}

async fn ai_admin_lease(headers: &HeaderMap, state: &AppState) -> Result<ApiLease, Response> {
    let caller = require_role(headers,state,Role::Admin).await?;
    if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
        return Err(forbidden("AI key management requires RBAC and an enabled vault"));
    }
    let digest = token_digest_from_header(headers).ok_or_else(unauthorized)?;
    Ok(ApiLease::new(state.config.clone(),state.store.clone(),&caller,digest,Role::Admin))
}

fn ai_key_error(err: anyhow::Error) -> Response {
    if err.is::<StaleStorageAuthorization>() { unauthorized() }
    else { (StatusCode::CONFLICT,Json(json!({"detail":"AI credential operation failed"}))).into_response() }
}

async fn list_ai_keys(
    State(state): State<AppState>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>,
    headers: HeaderMap,
) -> Response {
    let lease = match ai_admin_lease(&headers,&state).await {
        Ok(lease) => lease, Err(response) => return chat_response(response),
    };
    chat_response(storage_job(state.store.clone(),move || {
        let configured = match chat.as_ref().map(|runtime| runtime.vault_infos(&state.store)).transpose() {
            Ok(infos) => infos.unwrap_or_default(), Err(err) => return ai_key_error(err),
        };
        let records = match state.store.list_ai_key_info_checked(&lease) {
            Ok(records) => records, Err(err) => return ai_key_error(err),
        };
        let mut keys: Vec<_> = configured.iter().map(|info| {
            let status = match records.iter().find(|record| record.id == info.id) {
                None => "missing",
                Some(record) if record == info => "stored",
                Some(_) => "conflict",
            };
            json!({"id":info.id,"provider":info.provider,"model":info.model,"status":status})
        }).collect();
        keys.extend(records.iter().filter(|record| !configured.iter().any(|info| info.id == record.id))
            .map(|info| json!({"id":info.id,"provider":info.provider,"model":info.model,"status":"orphaned"})));
        if lease.check().is_err() { return unauthorized(); }
        Json(json!({"keys":keys})).into_response()
    }).await.unwrap_or_else(|response| response))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AiKeyWrite { api_key: String }
impl Drop for AiKeyWrite {
    fn drop(&mut self) { use zeroize::Zeroize; self.api_key.zeroize(); }
}

async fn save_ai_key(
    State(state): State<AppState>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<AiKeyWrite>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let lease = match ai_admin_lease(&headers,&state).await {
        Ok(lease) => lease, Err(response) => return chat_response(response),
    };
    let Ok(Json(body)) = body else { return chat_response(StatusCode::BAD_REQUEST.into_response()); };
    if body.api_key.is_empty() || body.api_key.len() > 4096 ||
        !body.api_key.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        return chat_response(StatusCode::BAD_REQUEST.into_response());
    }
    chat_response(storage_job(state.store.clone(),move || {
        let infos = match chat.as_ref().map(|runtime| runtime.vault_infos(&state.store)).transpose() {
            Ok(infos) => infos.unwrap_or_default(), Err(err) => return ai_key_error(err),
        };
        let Some(info) = infos.into_iter().find(|info| info.id == id)
            else { return StatusCode::NOT_FOUND.into_response(); };
        match state.store.save_ai_key_checked(&info,&body.api_key,&lease) {
            Ok(()) => Json(json!({"success":true})).into_response(),
            Err(err) => ai_key_error(err),
        }
    }).await.unwrap_or_else(|response| response))
}

async fn delete_ai_key(State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let lease = match ai_admin_lease(&headers,&state).await {
        Ok(lease) => lease, Err(response) => return chat_response(response),
    };
    if uuid::Uuid::parse_str(&id).is_err() { return chat_response(StatusCode::BAD_REQUEST.into_response()); }
    chat_response(storage_job(state.store.clone(),move || {
        match state.store.delete_ai_key_checked(&id,&lease) {
            Ok(()) => Json(json!({"success":true})).into_response(),
            Err(err) => ai_key_error(err),
        }
    }).await.unwrap_or_else(|response| response))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManagedProfilesWrite {
    revision: i64,
    profiles: Vec<crate::ai_profiles::ManagedProfile>,
}

async fn get_managed_profiles(State(state): State<AppState>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>, headers: HeaderMap
) -> Response {
    let lease = match ai_admin_lease(&headers, &state).await {
        Ok(lease) => lease, Err(response) => return chat_response(response),
    };
    if !chat.as_ref().is_some_and(|runtime| runtime.is_managed()) {
        return chat_response(StatusCode::CONFLICT.into_response());
    }
    chat_response(storage_job(state.store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        match state.store.managed_profiles() {
            Ok((revision, profiles)) if lease.check().is_ok() =>
                Json(json!({"revision":revision,"profiles":profiles})).into_response(),
            Ok(_) => unauthorized(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }).await.unwrap_or_else(|response| response))
}

async fn put_managed_profiles(State(state): State<AppState>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>, headers: HeaderMap,
    body: Result<Json<ManagedProfilesWrite>, axum::extract::rejection::JsonRejection>
) -> Response {
    let lease = match ai_admin_lease(&headers, &state).await {
        Ok(lease) => lease, Err(response) => return chat_response(response),
    };
    if !chat.as_ref().is_some_and(|runtime| runtime.is_managed()) {
        return chat_response(StatusCode::CONFLICT.into_response());
    }
    let Ok(Json(body)) = body else { return chat_response(StatusCode::BAD_REQUEST.into_response()); };
    if body.revision < 0 { return chat_response(StatusCode::BAD_REQUEST.into_response()); }
    chat_response(storage_job(state.store.clone(), move || {
        if crate::ai_profiles::ModelProfiles::managed(&body.profiles).is_err() {
            return StatusCode::BAD_REQUEST.into_response();
        }
        match state.store.replace_managed_profiles(body.revision, &body.profiles, &lease) {
            Ok(revision) => Json(json!({"success":true,"revision":revision})).into_response(),
            Err(err) if err.is::<StaleStorageAuthorization>() => unauthorized(),
            Err(_) => (StatusCode::CONFLICT,Json(json!({"detail":"Registry changed or credential binding conflict"}))).into_response(),
        }
    }).await.unwrap_or_else(|response| response))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AiProbe { provider: String, model: String }

async fn probe_ai_model(State(state): State<AppState>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>, headers: HeaderMap,
    Json(body): Json<AiProbe>) -> Response {
    let caller = match require_role(&headers, &state, Role::Admin).await {
        Ok(caller) => caller, Err(response) => return chat_response(response),
    };
    let Some(digest) = token_digest_from_header(&headers) else { return chat_response(unauthorized()); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Admin);
    let Some(runtime) = chat else { return chat_response(StatusCode::SERVICE_UNAVAILABLE.into_response()); };
    let result = runtime.probe(state.store.clone(), lease.clone(), &body.provider, &body.model).await;
    if lease.check_async().await.is_err() { return chat_response(unauthorized()); }
    chat_response(match result {
        Ok(()) => Json(json!({"success":true})).into_response(),
        Err(_) => (StatusCode::BAD_GATEWAY, Json(json!({"detail":"Model probe failed"}))).into_response(),
    })
}

async fn review_text(State(state): State<AppState>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>, headers: HeaderMap,
    Json(body): Json<crate::ai_reviewer::ReviewRequest>) -> Response {
    let caller = match require_role(&headers, &state, Role::Operator).await {
        Ok(caller) => caller, Err(response) => return chat_response(response),
    };
    let Some(digest) = token_digest_from_header(&headers) else { return chat_response(unauthorized()); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Operator);
    if body.prompt().is_err() {
        return chat_response((StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid review input or consent"}))).into_response());
    }
    let Some(runtime) = chat else { return chat_response(StatusCode::SERVICE_UNAVAILABLE.into_response()); };
    let result = runtime.review(state.store.clone(), lease.clone(), body).await;
    if lease.check_async().await.is_err() { return chat_response(unauthorized()); }
    chat_response(match result {
        Ok(content) => Json(json!({"content":content})).into_response(),
        Err(_) => (StatusCode::BAD_GATEWAY, Json(json!({"detail":"Review unavailable; check route, policy and model"}))).into_response(),
    })
}

async fn model_inventory(
    State(state): State<AppState>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>,
    headers: HeaderMap,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Viewer).await {
        Ok(caller) => caller, Err(response) => return chat_response(response),
    };
    let Some(digest) = token_digest_from_header(&headers) else { return chat_response(unauthorized()); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Viewer);
    chat_response(storage_job(state.store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        let routes = match state.store.list_routes() {
            Ok(routes) => routes,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        let inventory = match chat {
            Some(runtime) => match runtime.inventory(&state.store, &routes) {
                Ok(inventory) => inventory,
                Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            },
            None => crate::ai_profiles::inventory(None, &routes),
        };
        if lease.check().is_err() { return unauthorized(); }
        Json(inventory).into_response()
    }).await.unwrap_or_else(|response| response))
}

async fn delete_route(
    State(state): State<AppState>,
    Path(mode): Path<String>,
    headers: HeaderMap,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Admin).await {
        Ok(caller) => caller, Err(response) => return chat_response(response),
    };
    if !crate::ai_profiles::TASK_MODES.contains(&mode.as_str()) {
        return chat_response(StatusCode::BAD_REQUEST.into_response());
    }
    let Some(digest) = token_digest_from_header(&headers) else { return chat_response(unauthorized()); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Admin);
    chat_response(storage_job(state.store.clone(), move || {
        match state.store.delete_route_checked(&mode, &lease) {
            Ok(()) => Json(json!({"success":true})).into_response(),
            Err(err) if err.is::<StaleStorageAuthorization>() => unauthorized(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }).await.unwrap_or_else(|response| response))
}

async fn list_routes(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let caller = match require_role(&headers, &state, Role::Viewer).await {
        Ok(caller) => caller, Err(response) => return response,
    };
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Viewer);
    storage_job(state.store.clone(), move || {
        if lease.check().is_err() { return unauthorized(); }
        match state.store.list_routes() {
            Ok(routes) if lease.check().is_ok() => Json(json!({"routes":routes})).into_response(),
            Ok(_) => unauthorized(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}

async fn save_route(
    State(state): State<AppState>,
    Path(mode): Path<String>,
    headers: HeaderMap,
    Json(route): Json<ModelRoute>,
) -> Response {
    let caller = match require_role(&headers, &state, Role::Admin).await {
        Ok(caller) => caller, Err(response) => return response,
    };
    if mode != route.mode {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Mode does not match path"}))).into_response();
    }
    let Some(digest) = token_digest_from_header(&headers) else { return unauthorized(); };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(), &caller, digest, Role::Admin);
    storage_job(state.store.clone(), move || {
        match state.store.save_route_checked(&route, &lease) {
            Ok(()) => Json(json!({"saved":true,"route":route})).into_response(),
            Err(err) if err.is::<StaleStorageAuthorization>() => unauthorized(),
            Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response(),
        }
    }).await.unwrap_or_else(|response| response)
}

enum AttachedTerminal {
    Local(Arc<Terminal>),
    Ssh(Arc<RemoteTerminal>),
}
impl AttachedTerminal {
    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Vec<u8>> {
        match self {
            Self::Local(terminal) => terminal.output.subscribe(),
            Self::Ssh(terminal) => terminal.subscribe(),
        }
    }
    fn replay(&self) -> Vec<u8> {
        match self {
            Self::Local(terminal) => terminal.replay(),
            Self::Ssh(terminal) => terminal.replay(),
        }
    }
    fn write(&self, data: &[u8], check: &InputCheck) -> anyhow::Result<()> {
        match self {
            Self::Local(terminal) => terminal.write_checked(data, Some(check.clone())),
            Self::Ssh(terminal) => terminal.write_checked(data, Some(check.clone())),
        }
    }
    fn resize(&self, cols: u16, rows: u16, check: &InputCheck) -> anyhow::Result<()> {
        match self {
            Self::Local(terminal) => terminal.resize_checked(cols, rows, Some(check.clone())),
            Self::Ssh(terminal) => terminal.resize_checked(cols, rows, Some(check.clone())),
        }
    }
    fn is_alive(&self) -> bool {
        match self {
            Self::Local(terminal) => terminal.is_alive(),
            Self::Ssh(terminal) => terminal.is_alive(),
        }
    }
}

async fn chat_ws(
    State(state): State<AppState>,
    Extension(sockets): Extension<Arc<SocketLimiter>>,
    Extension(chat): Extension<Option<Arc<crate::ai_ws::ChatRuntime>>>,
    Query(args): Query<WsArgs>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers, &state.config) {
        return forbidden("WebSocket Origin is not allowed");
    }
    let Some(ticket) = state.tickets.consume_for(
        args.ticket.as_deref().unwrap_or(""), "chat", "chat", None,
    ) else { return unauthorized(); };
    let caller = match principal_for_digest_async(&ticket.credential_digest, &state.config, &state.store).await {
        Ok(Some(caller)) => caller,
        Ok(None) => return unauthorized(),
        Err(_) => return auth_unavailable_response(),
    };
    if caller.id != ticket.owner_id || !caller.role.permits(Role::Operator) {
        return unauthorized();
    }
    let Some(chat) = chat else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let permit = match sockets.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let lease = ApiLease::new(state.config.clone(), state.store.clone(),
        &caller, ticket.credential_digest, Role::Operator);
    ws.max_message_size(64 * 1024).max_frame_size(64 * 1024)
        .max_write_buffer_size(2 * 1024 * 1024)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            crate::ai_ws::socket(socket, chat, lease, state.store.clone(),
                state.sessions.clone(), state.ssh_sessions.clone()).await;
        }).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VncWsArgs {
    ticket: String,
    credential_id: String,
    port: u16,
}

/// A snapshot of the same owner-scoped saved credential metadata is
/// revalidated before dialing and before forwarding each browser frame.
/// All blocking SQLite work remains in the bounded storage worker pool.
async fn vnc_snapshot(store: Arc<Store>, lease: ApiLease, id: String)
    -> Result<CredentialInfo, Response>
{
    storage_job(store.clone(), move || {
        if lease.check().is_err() { return Err(unauthorized()); }
        let result = store.list_ssh_credentials(lease.owner_id());
        if lease.check().is_err() { return Err(unauthorized()); }
        match result {
            Ok(records) => records.into_iter().find(|r|
                r.id == id && r.owner_id == lease.owner_id() && r.validate().is_ok())
                .ok_or_else(|| StatusCode::NOT_FOUND.into_response()),
            Err(_) => Err(StatusCode::SERVICE_UNAVAILABLE.into_response()),
        }
    }).await?
}

async fn vnc_current(store: &Arc<Store>, lease: &ApiLease, expected: &CredentialInfo) -> bool {
    vnc_snapshot(store.clone(), lease.clone(), expected.id.clone()).await
        .is_ok_and(|current| crate::vnc_tunnel::same_record(expected, &current))
}

async fn vnc_ws(
    State(state): State<AppState>,
    Extension(sockets): Extension<Arc<SocketLimiter>>,
    Extension(vnc): Extension<Arc<crate::vnc_limit::VncLimiter>>,
    Path(id): Path<String>,
    Query(args): Query<VncWsArgs>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers, &state.config) {
        return forbidden("WebSocket Origin is not allowed");
    }
    let Some(ticket) = state.tickets.consume_vnc_for(
        &args.ticket, &id, &args.credential_id, args.port
    ) else { return unauthorized(); };
    let caller = match principal_for_digest_async(&ticket.credential_digest, &state.config, &state.store).await {
        Ok(Some(caller)) => caller,
        Ok(None) => return unauthorized(),
        Err(_) => return auth_unavailable_response(),
    };
    if caller.id != ticket.owner_id || !caller.role.permits(Role::Operator) {
        return unauthorized();
    }
    if state.config.rbac_accounts.is_none() || !state.store.vault_enabled() {
        return forbidden("VNC requires an encrypted SSH vault and RBAC");
    }
    let lease = ApiLease::new(state.config.clone(), state.store.clone(),
        &caller, ticket.credential_digest, Role::Operator);
    let expected = match vnc_snapshot(state.store.clone(), lease.clone(), args.credential_id).await {
        Ok(info) => info,
        Err(response) => return response,
    };
    let socket_permit = match sockets.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let worker_permit = match vnc.acquire(&caller.id, &id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    ws.max_message_size(crate::vnc_actor::CHUNK)
        .max_frame_size(crate::vnc_actor::CHUNK)
        .max_write_buffer_size(512 * 1024)
        .on_upgrade(move |socket| async move {
            let _socket_permit = socket_permit;
            vnc_socket(socket, worker_permit, state.store.clone(), lease, expected, args.port).await;
        }).into_response()
}

async fn vnc_socket(socket: WebSocket, permit: crate::vnc_limit::VncPermit,
    store: Arc<Store>, lease: ApiLease, expected: CredentialInfo, port: u16)
{
    use crate::vnc_actor::VncActor;
    use std::time::{Duration, Instant};
    if !vnc_current(&store, &lease, &expected).await { return; }
    let mut actor = VncActor::start(permit, store.clone(), lease.clone(), expected.clone(), port);
    let (mut sender, mut receiver) = socket.split();
    // RFB clients wait for the server banner. Reject early application
    // frames, and cancel setup on disconnect instead of waiting blindly.
    let ready = {
        let setup = tokio::time::timeout(Duration::from_secs(30), actor.ready());
        tokio::pin!(setup);
        loop {
            tokio::select! {
                result = &mut setup => break result.unwrap_or(false),
                next = receiver.next() => match next {
                    Some(Ok(Message::Ping(payload))) => {
                        if !send_bounded(&mut sender, Message::Pong(payload)).await { break false; }
                    }
                    Some(Ok(Message::Pong(_))) => {}
                    _ => break false,
                }
            }
        }
    };
    if ready && vnc_current(&store, &lease, &expected).await {
        let mut heartbeat = Heartbeat::new(Instant::now());
        let mut recheck = tokio::time::interval(Duration::from_millis(500));
        recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = recheck.tick() => {
                    if !vnc_current(&store, &lease, &expected).await { break; }
                    match heartbeat.poll(Instant::now()) {
                        HeartbeatAction::Idle => {}
                        HeartbeatAction::Expired => break,
                        HeartbeatAction::Ping(nonce) => {
                            if !send_bounded(&mut sender, Message::Ping(nonce.to_vec().into())).await { break; }
                        }
                    }
                }
                next = receiver.next() => match next {
                    Some(Ok(Message::Binary(bytes))) => {
                        if !vnc_current(&store, &lease, &expected).await { break; }
                        if !bytes.is_empty() && actor.send(&bytes).is_err() { break; }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if !send_bounded(&mut sender, Message::Pong(payload)).await { break; }
                    }
                    Some(Ok(Message::Pong(payload))) => heartbeat.pong(Instant::now(), &payload),
                    // RFB is binary only. No text control or credential messages.
                    _ => break,
                },
                next = actor.recv() => match next {
                    Some(bytes) => {
                        if !vnc_current(&store, &lease, &expected).await
                            || !send_bounded(&mut sender, Message::Binary(bytes.into())).await { break; }
                    }
                    None => break,
                }
            }
        }
    }
    actor.stop();
    // Abandon any partially progressed sink after timeout. Dropping the
    // socket closes it; no further application frames are sent.
    drop(sender);
    drop(receiver);
    // Bounded wait for cleanup; dropping a blocking JoinHandle cannot
    // abort the worker. Its permit remains owned until actual exit.
    let _ = tokio::time::timeout(Duration::from_secs(2), actor.finish()).await;
}

async fn terminal_ws(
    State(state): State<AppState>,
    Extension(sockets): Extension<Arc<SocketLimiter>>,
    Extension(work): Extension<Arc<WorkLimiter>>,
    Path(id): Path<String>,
    Query(args): Query<WsArgs>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers, &state.config) {
        return forbidden("WebSocket Origin is not allowed");
    }
    // Always authenticate the exact terminal before spawning a local shell
    // or reading a remote SSH session from the registry.
    let Some(ticket) = state.tickets.consume_for(
        args.ticket.as_deref().unwrap_or(""),
        &id,
        args.r#type.as_deref().unwrap_or("local"),
        args.connection_id.as_deref(),
    ) else {
        return unauthorized();
    };
    // Tokens remain valid only while their original digest is active.
    // This prevents a revoked or rotated account using an outstanding
    // single-use ticket for up to its 30-second TTL.
    let caller = match principal_for_digest_async(
        &ticket.credential_digest, &state.config, &state.store
    ).await {
        Ok(Some(caller)) => caller,
        Ok(None) => return unauthorized(),
        Err(_) => return auth_unavailable_response(),
    };
    if caller.id != ticket.owner_id || !caller.role.permits(Role::Operator) {
        return unauthorized();
    }
    // Reserve before obtaining a terminal handle or spawning a local PTY.
    // Rejected upgrades consume their one-use ticket, never create a shell.
    let socket_permit = match sockets.acquire(&caller.id) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    let terminal = match args.r#type.as_deref().unwrap_or("local") {
        "local" => {
            if caller.role != Role::Admin {
                return forbidden("Local terminal requires administrator role");
            }
            if state.ssh_sessions.has_id(&id) {
                return (StatusCode::CONFLICT, Json(json!({"detail":"Session ID belongs to SSH"}))).into_response();
            }
            let permit = match work.acquire(&caller.id) {
                Ok(permit) => permit,
                Err(response) => return response,
            };
            // Cancellation of the HTTP waiter invalidates the creation
            // check without releasing the still-running blocking permit.
            let creation_guard = AttachmentInputGuard(Arc::new(std::sync::atomic::AtomicBool::new(true)));
            let active = creation_guard.0.clone();
            let sessions = state.sessions.clone();
            let remote = state.ssh_sessions.clone();
            let config = state.config.clone();
            let store = state.store.clone();
            let owner = caller.id.clone();
            let digest = ticket.credential_digest;
            let local_id = id.clone();
            let result = permit.spawn(move || {
                sessions.get_or_create_guarded(&local_id, &|| {
                    active.load(std::sync::atomic::Ordering::Acquire)
                        && principal_for_digest_live(&digest, &config, &store)
                            .is_some_and(|p| p.id == owner && p.role == Role::Admin)
                }, &|| !remote.has_id(&local_id))
            }).await;
            if !principal_for_digest_async(&ticket.credential_digest, &state.config, &state.store)
                .await.ok().flatten().is_some_and(|p| p.id == caller.id && p.role == Role::Admin) {
                return unauthorized();
            }
            match result {
                Ok(Ok(session)) => AttachedTerminal::Local(session),
                Ok(Err(err)) => return (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response(),
                Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        "ssh" => {
            let connection_id = args.connection_id.as_deref().unwrap_or("");
            match state.ssh_sessions.get_owned(
                &id, connection_id, &caller.id, caller.role == Role::Admin
            ) {
                Some(session) => AttachedTerminal::Ssh(session),
                None => return (StatusCode::NOT_FOUND, Json(json!({
                    "detail":"SSH session not ready, closed or connection ID mismatched"
                }))).into_response(),
            }
        }
        _ => return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Unsupported terminal type"}))).into_response(),
    };
    info!(session = %id, terminal_type = ?args.r#type, "terminal websocket attached");
    let config = state.config.clone();
    let store = state.store.clone();
    ws.max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .max_write_buffer_size(512 * 1024)
        .on_upgrade(move |socket| async move {
            let _permit = socket_permit;
            terminal_socket(socket, terminal, ticket, config, store).await;
        })
        .into_response()
}

/// Reassemble UTF-8 sequences split across PTY read boundaries.
/// Incomplete trailing code points are kept until the next read.
#[derive(Default)]
struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    fn feed(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut output = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(valid) => {
                    output.push_str(valid);
                    self.pending.clear();
                    break;
                }
                Err(error) => {
                    let good = error.valid_up_to();
                    if good > 0 {
                        output.push_str(std::str::from_utf8(&self.pending[..good]).unwrap_or(""));
                        self.pending.drain(..good);
                    }
                    match error.error_len() {
                        Some(len) => {
                            output.push('\u{fffd}');
                            self.pending.drain(..len);
                        }
                        None => break,
                    }
                }
            }
        }
        output
    }
}

#[cfg(test)]
mod decoder_tests {
    use super::Utf8Decoder;

    #[test]
    fn utf8_split_across_frames_is_preserved() {
        let mut decoder = Utf8Decoder::default();
        assert_eq!(decoder.feed(&[0xe4, 0xb8]), "");
        assert_eq!(decoder.feed(&[0xad, b'!']), "中!");
        assert_eq!(decoder.feed(b"hello"), "hello");
    }

    #[test]
    fn malformed_utf8_is_replaced_without_discarding_following_text() {
        let mut decoder = Utf8Decoder::default();
        assert_eq!(decoder.feed(&[0xff, b'a']), "\u{fffd}a");
    }
}

struct AttachmentInputGuard(Arc<std::sync::atomic::AtomicBool>);
impl Drop for AttachmentInputGuard {
    fn drop(&mut self) { self.0.store(false, std::sync::atomic::Ordering::Release); }
}

async fn terminal_socket(
    socket: WebSocket, session: AttachedTerminal,
    ticket: crate::tickets::TicketClaim,
    config: Arc<Config>, store: Arc<Store>,
) {
    let required = if matches!(&session, AttachedTerminal::Local(_)) {
        Role::Admin
    } else {
        Role::Operator
    };
    // Recheck before sending the buffered terminal replay. Never leak
    // old output to a credential revoked in the upgrade race window.
    let still_authorized = || async {
        principal_for_digest_async(&ticket.credential_digest, &config, &store)
            .await.ok().flatten()
            .is_some_and(|p| p.id == ticket.owner_id && p.role.permits(required))
    };
    if !still_authorized().await { return; }
    let input_guard = AttachmentInputGuard(Arc::new(std::sync::atomic::AtomicBool::new(true)));
    let input_check: InputCheck = {
        let active = input_guard.0.clone();
        let config = config.clone();
        let store = store.clone();
        let owner = ticket.owner_id.clone();
        let digest = ticket.credential_digest;
        Arc::new(move || {
            active.load(std::sync::atomic::Ordering::Acquire)
                && principal_for_digest_live(&digest, &config, &store)
                    .is_some_and(|p| p.id == owner && p.role.permits(required))
                && active.load(std::sync::atomic::Ordering::Acquire)
        })
    };
    let (mut sender, mut receiver) = socket.split();
    let mut heartbeat = Heartbeat::new(std::time::Instant::now());
    let mut recheck = tokio::time::interval(std::time::Duration::from_secs(1));
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut output = session.subscribe();
    let mut decoder = Utf8Decoder::default();
    let replay = session.replay();
    if !replay.is_empty()
        && !send_bounded(&mut sender, Message::Text(String::from_utf8_lossy(&replay).into_owned().into())).await
    {
        return;
    }
    loop {
        if !session.is_alive() { break; }
        tokio::select! {
            _ = recheck.tick() => {
                // Rotation or revocation disconnects existing sockets
                // within approximately one second. SSH PTY process may
                // remain running until explicitly closed.
                if !still_authorized().await { break; }
                match heartbeat.poll(std::time::Instant::now()) {
                    HeartbeatAction::Idle => {}
                    HeartbeatAction::Expired => break,
                    HeartbeatAction::Ping(nonce) => {
                        if !send_bounded(&mut sender, Message::Ping(nonce.to_vec().into())).await { break; }
                    }
                }
            },
            next = receiver.next() => match next {
                Some(Ok(Message::Pong(payload))) => {
                    heartbeat.pong(std::time::Instant::now(), &payload);
                }
                Some(Ok(Message::Text(data))) => {
                    match parse_input(data.as_str()) {
                        ClientInput::Resize { rows, cols } => {
                            if session.resize(cols, rows, &input_check).is_err() {
                                warn!("PTY resize failed");
                                break;
                            }
                        }
                        ClientInput::Ignore => {}
                        ClientInput::Data(input) => {
                            if let Err(err) = session.write(input.as_bytes(), &input_check) {
                                warn!(error = %err, "PTY write failed");
                                break;
                            }
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                _ => {}
            },
            next = output.recv() => match next {
                Ok(bytes) => {
                    // Initial alpha uses text frames to match the existing xterm.js client.
                    let text = decoder.feed(&bytes);
                    if !text.is_empty() && !send_bounded(&mut sender, Message::Text(text.into())).await {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // Never grow an unbounded per-client queue.
                    decoder = Utf8Decoder::default();
                    let snapshot = session.replay();
                    if !send_bounded(&mut sender, Message::Text(String::from_utf8_lossy(&snapshot).into_owned().into())).await {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }
}

#[cfg(test)]
mod work_admission_tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[test]
    fn cancelled_reservation_does_not_cancel_a_replacement() {
        let registry = Arc::new(RemoteSessions::default());
        registry.reserve_owned("ssh-a", "conn-a", "alice").unwrap();
        let guard = SshReservation { registry: registry.clone(), session_id: "ssh-a".into(), connection_id: "conn-a".into() };
        registry.cancel("ssh-a", "conn-a");
        registry.reserve_owned("ssh-a", "conn-b", "alice").unwrap();
        drop(guard);
        assert!(registry.has_id("ssh-a"));
        drop(SshReservation { registry: registry.clone(), session_id: "ssh-a".into(), connection_id: "conn-b".into() });
        assert!(!registry.has_id("ssh-a"));
    }

    #[tokio::test]
    async fn exhausted_worker_capacity_rejects_real_probe_before_network() {
        let config = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(),
            access_key: "fixture-admin-key-123456".into(),
            allowed_origins: vec![],
            database_path: std::path::PathBuf::new(),
            rbac_accounts: None,
        });
        let limiter = Arc::new(WorkLimiter::default());
        let _a = limiter.acquire("legacy-admin").ok().unwrap();
        let _b = limiter.acquire("legacy-admin").ok().unwrap();
        // Directly exercise the real handler with the same extension type
        // installed by router(); the target is never contacted.
        let app = Router::new().route("/api/ssh/host-key/probe", post(probe_ssh_host))
            .with_state(AppState {
                config, store: Arc::new(Store::in_memory().unwrap()),
                sessions: Arc::new(Sessions::default()), ssh_sessions: Arc::new(RemoteSessions::default()),
                upload_sessions: Arc::new(UploadRegistry::default()), tickets: Arc::new(Tickets::default()),
            }).layer(Extension(limiter));
        let response = app.oneshot(Request::post("/api/ssh/host-key/probe")
            .header("content-type", "application/json").header("x-access-key", "fixture-admin-key-123456")
            .body(Body::from(r#"{"host":"127.0.0.1","port":22}"#)).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "1");
    }
}

#[cfg(all(test, unix))]
mod namespace_close_tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn stale_ssh_capability_and_operator_cannot_close_reused_local_id() {
        let alice = "a".repeat(40);
        let bob = "b".repeat(40);
        let config = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(),
            access_key: String::new(),
            allowed_origins: vec![],
            database_path: std::path::PathBuf::new(),
            rbac_accounts: Some(crate::config::parse_rbac_accounts(&serde_json::json!([
                {"id":"alice","role":"admin","token":alice},
                {"id":"bob","role":"operator","token":bob}
            ]).to_string()).unwrap()),
        });
        let local = Arc::new(Sessions::default());
        let remote = Arc::new(RemoteSessions::default());
        local.reserve_remote(&remote, "reused", "old-conn", "bob").unwrap();
        assert!(remote.close_with_connection_id("reused", "old-conn"));
        let terminal = local.get_or_create_guarded("reused", &|| true, &|| !remote.has_id("reused")).unwrap();
        let app = router(AppState {
            config, store: Arc::new(Store::in_memory().unwrap()),
            sessions: local.clone(), ssh_sessions: remote,
            upload_sessions: Arc::new(UploadRegistry::default()), tickets: Arc::new(Tickets::default()),
        });
        let request = |token: &str, capability: Option<&str>| {
            let mut req = Request::delete("/api/sessions/reused").header("x-access-key", token);
            if let Some(capability) = capability { req = req.header("x-ssh-connection-id", capability); }
            req.body(Body::empty()).unwrap()
        };
        assert_eq!(app.clone().oneshot(request(&alice, Some("old-conn"))).await.unwrap().status(), StatusCode::NOT_FOUND);
        assert_eq!(app.clone().oneshot(request(&bob, None)).await.unwrap().status(), StatusCode::NOT_FOUND);
        assert_eq!(app.clone().oneshot(request(&bob, Some("old-conn"))).await.unwrap().status(), StatusCode::NOT_FOUND);
        assert!(terminal.is_alive());
        assert!(local.contains_id("reused"));
        assert_eq!(app.oneshot(request(&alice, None)).await.unwrap().status(), StatusCode::OK);
        assert!(!local.contains_id("reused"));
        assert!(!terminal.is_alive());
    }
}

#[cfg(test)]
mod storage_job_tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn cancelled_storage_waiter_retains_capacity_and_finishes_cleanup() {
        let store = Arc::new(Store::in_memory().unwrap());
        let other_slots = store.storage_slots.clone().try_acquire_many_owned(7).unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let (finished_tx, finished_rx) = tokio::sync::oneshot::channel();
        let worker_store = store.clone();
        let task = tokio::spawn(storage_job(store.clone(), move || {
            let _ = started_tx.send(());
            resume_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            // Model a committed token change followed by mandatory resource
            // cleanup in the same closure after its HTTP waiter disappears.
            let cfg = Config {
                bind: "127.0.0.1:0".parse().unwrap(),
                access_key: String::new(), allowed_origins: vec![],
                database_path: ":memory:".into(),
                rbac_accounts: Some(crate::config::parse_rbac_accounts(&json!([
                    {"id":"root","role":"admin","token":"A".repeat(40)},
                    {"id":"alice","role":"operator","token":"B".repeat(40)}
                ]).to_string()).unwrap()),
            };
            let original: [u8;32] = Sha256::digest("A".repeat(40).as_bytes()).into();
            let old: [u8;32] = Sha256::digest("B".repeat(40).as_bytes()).into();
            let tickets = Tickets::default();
            let ticket = tickets.issue_for("ssh-old", "ssh", Some("old-cap"), "alice", old).unwrap();
            let displaced = worker_store.revoke_api_token_checked(&cfg, "root", &original, "alice").unwrap();
            assert_eq!(displaced, Some(old));
            assert_eq!(tickets.purge_generation("alice", &old).unwrap(), 1);
            assert!(tickets.consume_for(&ticket, "ssh-old", "ssh", Some("old-cap")).is_none());
            let _ = finished_tx.send(());
        }));
        tokio::time::timeout(std::time::Duration::from_secs(1), started_rx).await.unwrap().unwrap();
        task.abort();
        let _ = task.await;
        let result = storage_job(store.clone(), || ()).await;
        assert!(matches!(result, Err(response) if response.status() == StatusCode::SERVICE_UNAVAILABLE));
        assert_eq!(store.storage_slots.available_permits(), 0);
        resume_tx.send(()).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), finished_rx).await.unwrap().unwrap();
        let permit = tokio::time::timeout(std::time::Duration::from_secs(1), store.storage_slots.acquire()).await.unwrap().unwrap();
        drop(permit);
        drop(other_slots);
        assert_eq!(store.storage_slots.available_permits(), 8);
        assert!(store.list_api_token_overrides().unwrap().iter().any(|r| r.user_id == "alice" && r.revoked));
    }
}

#[cfg(test)]
mod vnc_ticket_http_tests {
    use super::*;
    use axum::{body::{Body, to_bytes}, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn vnc_ticket_requires_owner_operator_and_exact_saved_scope() {
        let alice = "a".repeat(40);
        let bob = "b".repeat(40);
        let viewer = "v".repeat(40);
        let config = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(),
            access_key: String::new(), allowed_origins: vec![],
            database_path: std::path::PathBuf::new(),
            rbac_accounts: Some(crate::config::parse_rbac_accounts(&json!([
                {"id":"alice","role":"operator","token":alice},
                {"id":"bob","role":"admin","token":bob},
                {"id":"viewer","role":"viewer","token":viewer}
            ]).to_string()).unwrap()),
        });
        let store = Arc::new(Store::in_memory().unwrap());
        store.enable_vault(crate::vault::VaultKey::from_bytes([9; 32])).unwrap();
        let info = CredentialInfo {
            id: uuid::Uuid::new_v4().to_string(), owner_id: "alice".into(),
            label: "VNC fixture".into(), host: "example.org".into(), port: 22,
            username: "remote".into(), auth_type: "password".into(),
        };
        store.save_ssh_credential(&info, &SshCredential::Password(Zeroizing::new("fixture-secret".into()))).unwrap();
        let tickets = Arc::new(Tickets::default());
        let app = router(AppState {
            config, store: store.clone(), tickets: tickets.clone(),
            sessions: Arc::new(Sessions::default()), ssh_sessions: Arc::new(RemoteSessions::default()),
            upload_sessions: Arc::new(UploadRegistry::default()),
        });
        let body = json!({"session_id":"vnc-1","credential_id":info.id,"port":5901});
        let req = |key: &str, value: &Value| Request::post("/api/auth/vnc-ticket")
            .header("content-type","application/json").header("x-access-key",key)
            .body(Body::from(value.to_string())).unwrap();
        for (key, expected) in [("invalid", StatusCode::UNAUTHORIZED),
            (viewer.as_str(), StatusCode::FORBIDDEN), (bob.as_str(), StatusCode::NOT_FOUND)] {
            assert_eq!(app.clone().oneshot(req(key,&body)).await.unwrap().status(), expected);
        }
        let mut invalid = body.clone();
        invalid["port"] = json!(22);
        assert_eq!(app.clone().oneshot(req(&alice,&invalid)).await.unwrap().status(), StatusCode::BAD_REQUEST);
        invalid = body.clone();
        invalid["host"] = json!("other.example.org");
        assert_eq!(app.clone().oneshot(req(&alice,&invalid)).await.unwrap().status(), StatusCode::UNPROCESSABLE_ENTITY);
        let response = app.clone().oneshot(req(&alice,&body)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let result: Value = serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(result["expires_in_seconds"], 30);
        assert_eq!(result.as_object().unwrap().len(), 2);
        let token = result["ticket"].as_str().unwrap();
        let claim = tickets.consume_vnc_for(token, "vnc-1", &info.id, 5901).unwrap();
        assert_eq!(claim.owner_id, "alice");
        let digest: [u8;32] = Sha256::digest(alice.as_bytes()).into();
        assert_eq!(claim.credential_digest, digest);
        assert!(tickets.consume_vnc_for(token, "vnc-1", &info.id, 5901).is_none());
        assert!(store.delete_ssh_credential("alice", &info.id).unwrap());
        assert_eq!(app.oneshot(req(&alice,&body)).await.unwrap().status(), StatusCode::NOT_FOUND);
    }
}
