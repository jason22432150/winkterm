use crate::{
    auth::{authorized, origin_allowed},
    config::Config,
    storage::{ModelRoute, Store},
    ssh::{self, HostTrust, PinResult, SshTarget},
    terminal::{parse_input, ClientInput, Sessions, Terminal},
    tickets::Tickets,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use subtle::ConstantTimeEq;
use serde_json::{json, Value};
use std::sync::Arc;
use tracing::{info, warn};
use tower_http::cors::CorsLayer;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub sessions: Arc<Sessions>,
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
}

fn forbidden(message: &'static str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({"detail":message}))).into_response()
}

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({"detail":"AUTH_REQUIRED"}))).into_response()
}

pub fn router(state: AppState) -> Router {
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
        .allow_headers([header::CONTENT_TYPE, HeaderName::from_static("x-access-key")]);
    Router::new()
        .route("/", get(root))
        .route("/health", get(health))
        .route("/api/auth/status", get(auth_status))
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/ws-ticket", post(issue_ws_ticket))
        .route("/api/auth/setup", post(auth_setup_disabled))
        .route("/api/sessions", get(list_sessions))
        .route("/api/sessions/{id}", axum::routing::delete(close_session))
        .route("/api/ai/routes", get(list_routes))
        .route("/api/ssh/host-key/probe", post(probe_ssh_host))
        .route("/api/ssh/host-key/trust", post(trust_ssh_host))
        .route("/api/ai/routes/{mode}", put(save_route))
        .route("/ws/terminal/{id}", get(terminal_ws))
        .with_state(state)
        .layer(cors)
}

async fn root() -> Json<Value> {
    Json(json!({"name":"WinkTerm Rust migration", "status":"alpha",
        "note":"Legacy Python backend remains the default until API/SSH/AI parity passes."}))
}

async fn health() -> Json<Value> {
    Json(json!({"status":"ok","version":"0.5.0-alpha.1","engine":"rust"}))
}

async fn auth_status(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    let authenticated = authorized(&headers, None, &state.config);
    Json(json!({"local":false,"configured":true,"authenticated":authenticated}))
}

async fn auth_login(
    State(state): State<AppState>,
    Json(body): Json<KeyRequest>,
) -> Response {
    if crate::auth::key_matches(&state.config.access_key, &body.key) {
        Json(json!({"success":true})).into_response()
    } else {
        unauthorized()
    }
}

async fn issue_ws_ticket(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !authorized(&headers, None, &state.config) {
        return unauthorized();
    }
    match state.tickets.issue() {
        Ok(ticket) => Json(json!({"ticket":ticket,"expires_in_seconds":30})).into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

async fn auth_setup_disabled() -> Response {
    // Never expose unauthenticated first-visitor-wins setup on the network.
    forbidden("Bootstrap is restricted to WINKTERM_WEB_ACCESS_KEY on the host")
}

async fn list_sessions(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !authorized(&headers, None, &state.config) {
        return unauthorized();
    }
    match state.sessions.list_ids() {
        Ok(ids) => {
            let sessions = ids.into_iter().map(|id| {
                json!({"session_id":id,"id":id,"type":"local","user_visible":true})
            }).collect::<Vec<_>>();
            Json(json!({"sessions":sessions})).into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn close_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&headers, None, &state.config) {
        return unauthorized();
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
    headers: HeaderMap,
    Json(target): Json<SshTarget>,
) -> Response {
    if !authorized(&headers, None, &state.config) {
        return unauthorized();
    }
    if let Err(err) = target.validate() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response();
    }
    let store = state.store.clone();
    match tokio::task::spawn_blocking(move || {
        let observed = ssh::probe_host(target)?;
        let status = store.check_ssh_host_key(&observed)?;
        Ok::<_, anyhow::Error>((observed, status))
    }).await {
        Ok(Ok((observed, status))) => Json(json!({
            "host":observed.host, "port":observed.port,
            "algorithm":observed.algorithm,
            "fingerprint_sha256":observed.fingerprint_sha256,
            "trust":status,
            "warning":"Verify this fingerprint independently before trusting it."
        })).into_response(),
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
    headers: HeaderMap,
    Json(body): Json<TrustHostRequest>,
) -> Response {
    if !authorized(&headers, None, &state.config) {
        return unauthorized();
    }
    let target = SshTarget { host: body.host, port: body.port };
    if let Err(err) = target.validate() {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response();
    }
    if !body.expected_fingerprint_sha256.starts_with("SHA256:")
        || body.expected_fingerprint_sha256.len() != 50
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Invalid SHA-256 SSH fingerprint"}))).into_response();
    }
    let store = state.store.clone();
    match tokio::task::spawn_blocking(move || {
        let observed = ssh::probe_host(target)?;
        if !bool::from(
            observed.fingerprint_sha256.as_bytes().ct_eq(body.expected_fingerprint_sha256.as_bytes())
        ) {
            return Ok::<_, anyhow::Error>((None, observed.fingerprint_sha256));
        }
        let result = store.pin_ssh_host_key(&observed)?;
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
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY, Json(json!({
            "detail":"SSH handshake/verification failed"
        }))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn list_routes(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !authorized(&headers, None, &state.config) {
        return unauthorized();
    }
    match state.store.list_routes() {
        Ok(routes) => Json(json!({"routes":routes})).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn save_route(
    State(state): State<AppState>,
    Path(mode): Path<String>,
    headers: HeaderMap,
    Json(route): Json<ModelRoute>,
) -> Response {
    if !authorized(&headers, None, &state.config) {
        return unauthorized();
    }
    if mode != route.mode {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":"Mode does not match path"}))).into_response();
    }
    match state.store.save_route(&route) {
        Ok(()) => Json(json!({"saved":true,"route":route})).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response(),
    }
}

async fn terminal_ws(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(args): Query<WsArgs>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers, &state.config) {
        return forbidden("WebSocket Origin is not allowed");
    }
    if !state.tickets.consume(args.ticket.as_deref().unwrap_or("")) {
        return unauthorized();
    }
    if args.r#type.as_deref().unwrap_or("local") != "local" {
        return (StatusCode::NOT_IMPLEMENTED, Json(json!({"detail":"SSH PTY migration is pending"}))).into_response();
    }
    let session = match state.sessions.get_or_create(&id) {
        Ok(session) => session,
        Err(err) => return (StatusCode::BAD_REQUEST, Json(json!({"detail":err.to_string()}))).into_response(),
    };
    info!(session = %id, "terminal websocket attached");
    ws.max_message_size(64 * 1024)
        .on_upgrade(move |socket| terminal_socket(socket, session))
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

async fn terminal_socket(socket: WebSocket, session: Arc<Terminal>) {
    let (mut sender, mut receiver) = socket.split();
    let mut output = session.output.subscribe();
    let mut decoder = Utf8Decoder::default();
    let replay = session.replay();
    if !replay.is_empty()
        && sender.send(Message::Text(String::from_utf8_lossy(&replay).into_owned().into())).await.is_err()
    {
        return;
    }
    loop {
        tokio::select! {
            next = receiver.next() => match next {
                Some(Ok(Message::Text(data))) => {
                    match parse_input(data.as_str()) {
                        ClientInput::Resize { rows, cols } => {
                            let _ = session.resize(cols, rows);
                        }
                        ClientInput::Ignore => {}
                        ClientInput::Data(input) => {
                            if let Err(err) = session.write(input.as_bytes()) {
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
                    if !text.is_empty() && sender.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // Never grow an unbounded per-client queue.
                    decoder = Utf8Decoder::default();
                    let snapshot = session.replay();
                    if sender.send(Message::Text(String::from_utf8_lossy(&snapshot).into_owned().into())).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }
}
