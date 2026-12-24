use axum::{body::Body, http::{Request, StatusCode}};
use std::{path::PathBuf, sync::Arc};
use tower::ServiceExt;
use winkterm_rust::{
    config::{Config, parse_rbac_accounts},
    server::{router, AppState},
    storage::{Store, UploadCheckpoint},
    ssh::SshTarget,
    terminal::Sessions,
    ssh_terminal::RemoteSessions,
    sftp_chunk::{UploadRegistry, UploadActor},
    tickets::Tickets,
    vault::VaultKey,
};

fn test_app() -> axum::Router {
    test_app_with_ssh(Arc::new(RemoteSessions::default()))
}

fn test_app_with_ssh(ssh_sessions: Arc<RemoteSessions>) -> axum::Router {
    let config = Config {
        bind: "127.0.0.1:8000".parse().unwrap(),
        access_key: "test-secret-over-16-bytes".to_owned(),
        allowed_origins: vec!["http://localhost:3000".to_owned()],
        database_path: PathBuf::from(":memory:"),
        rbac_accounts: None,
    };
    test_app_with_config(ssh_sessions, config)
}

fn test_app_with_config(ssh_sessions: Arc<RemoteSessions>, config: Config) -> axum::Router {
    test_app_with_config_and_tickets(ssh_sessions, Arc::new(Tickets::default()), config)
}

fn test_app_with_config_and_tickets(
    ssh_sessions: Arc<RemoteSessions>, tickets: Arc<Tickets>, config: Config
) -> axum::Router {
    router(AppState {
        config: Arc::new(config),
        sessions: Arc::new(Sessions::default()),
        ssh_sessions,
        upload_sessions: Arc::new(UploadRegistry::default()),
        tickets,
        store: Arc::new(Store::in_memory().unwrap()),
    })
}

#[tokio::test]
async fn unauthenticated_bootstrap_is_disabled() {
    let response = test_app()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/setup")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn sessions_are_not_available_without_an_access_key() {
    let response = test_app()
        .oneshot(
            Request::builder()
                .uri("/api/sessions")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn authorized_client_can_read_ai_routing_settings() {
    let response = test_app()
        .oneshot(
            Request::builder()
                .uri("/api/ai/routes")
                .header("x-access-key", "test-secret-over-16-bytes")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn disabled_model_inventory_is_authenticated_and_not_cached() {
    let app = test_app();
    let response = app.clone().oneshot(Request::builder()
        .uri("/api/ai/models").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = app.oneshot(Request::builder()
        .uri("/api/ai/models")
        .header("x-access-key", "test-secret-over-16-bytes")
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let bytes = axum::body::to_bytes(response.into_body(), 16384).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["enabled"], false);
    assert_eq!(body["models"], serde_json::json!([]));
    assert_eq!(body["routes"].as_array().unwrap().len(), 5);
    assert!(body["routes"].as_array().unwrap().iter().all(|route| route["status"] == "disabled"));
}

#[tokio::test]
async fn auto_execution_policy_is_not_available_in_alpha() {
    let response = test_app()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/ai/routes/craft")
                .header("x-access-key", "test-secret-over-16-bytes")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"mode":"craft","provider":"ollama","model":"qwen3","approval":"auto"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn ws_ticket_endpoint_requires_authentication() {
    let response = test_app()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/ws-ticket")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"session_id":"default","terminal_type":"local"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn authorized_client_can_issue_ws_ticket() {
    let response = test_app()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/ws-ticket")
                .header("x-access-key", "test-secret-over-16-bytes")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"session_id":"default","terminal_type":"local"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn cors_allows_configured_origin_and_rejects_others() {
    for (origin, allowed) in [
        ("http://localhost:3000", true),
        ("https://untrusted.invalid", false),
    ] {
        let response = test_app()
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/api/auth/ws-ticket")
                    .header("origin", origin)
                    .header("access-control-request-method", "POST")
                    .header("access-control-request-headers", "x-access-key")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.headers().get("access-control-allow-origin").is_some(),
            allowed,
        );
    }
}


#[tokio::test]
async fn unauthenticated_client_cannot_probe_ssh_hosts() {
    let req = Request::builder()
        .method("POST")
        .uri("/api/ssh/host-key/probe")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"host":"127.0.0.1","port":22}"#))
        .unwrap();
    let response = test_app().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unauthenticated_client_cannot_pin_ssh_hosts() {
    let req = Request::builder()
        .method("POST")
        .uri("/api/ssh/host-key/trust")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"host":"127.0.0.1","port":22,"expected_fingerprint_sha256":"SHA256:0000000000000000000000000000000000000000000"}"#))
        .unwrap();
    let response = test_app().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn invalid_ssh_host_is_rejected_before_any_network_request() {
    let req = Request::builder()
        .method("POST")
        .uri("/api/ssh/host-key/probe")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"host":"-oProxyCommand=cat /etc/passwd","port":22}"#))
        .unwrap();
    let response = test_app().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn malformed_ssh_fingerprint_is_rejected_without_network_request() {
    let req = Request::builder()
        .method("POST")
        .uri("/api/ssh/host-key/trust")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"host":"valid.example","expected_fingerprint_sha256":"MD5:weak"}"#))
        .unwrap();
    let response = test_app().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn invalid_ticket_scope_fails_before_any_websocket_session() {
    let request = Request::builder()
        .method("POST")
        .uri("/api/auth/ws-ticket")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"session_id":"../escape","terminal_type":"local"}"#))
        .unwrap();
    let response = test_app().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn ssh_session_start_requires_authentication() {
    let request = Request::builder()
        .method("POST")
        .uri("/api/ssh/sessions")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"session_id":"ssh1","connection_id":"conn1","host":"valid.example","username":"alice","password":"secret"}"#))
        .unwrap();
    let response = test_app().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn empty_ssh_password_fails_before_network_access() {
    let request = Request::builder()
        .method("POST")
        .uri("/api/ssh/sessions")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"session_id":"ssh1","connection_id":"conn1","host":"valid.example","username":"alice","password":""}"#))
        .unwrap();
    let response = test_app().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn key_auth_cannot_select_arbitrary_server_file_paths() {
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sessions")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type","application/json")
        .body(Body::from(r#"{"session_id":"ssh-test","connection_id":"conn-test","host":"valid.example","username":"user","auth_type":"key","private_key_path":"/etc/ssh/id_rsa"}"#))
        .unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mixed_password_and_private_key_are_rejected() {
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sessions")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type","application/json")
        .body(Body::from(r#"{"session_id":"ssh-test","connection_id":"conn-test","host":"valid.example","username":"user","auth_type":"key","password":"secret","private_key":"-----BEGIN RSA PRIVATE KEY-----"}"#))
        .unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn sftp_listing_requires_authentication() {
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sftp/list")
        .header("content-type","application/json")
        .body(Body::from(r#"{"host":"valid.example","username":"user","password":"secret","path":"."}"#))
        .unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn sftp_listing_rejects_path_traversal_before_connecting() {
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sftp/list")
        .header("x-access-key","test-secret-over-16-bytes")
        .header("content-type","application/json")
        .body(Body::from(r#"{"host":"valid.example","username":"user","password":"secret","path":"../../etc"}"#))
        .unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn sftp_transfers_require_authentication() {
    for uri in ["/api/ssh/sftp/download", "/api/ssh/sftp/upload"] {
        let req = Request::builder()
            .method("POST").uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(r#"{"host":"localhost","username":"user","password":"secret","path":"file.txt"}"#))
            .unwrap();
        assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn sftp_transfer_blocks_traversal_before_opening_ssh() {
    for uri in ["/api/ssh/sftp/download", "/api/ssh/sftp/upload"] {
        let req = Request::builder()
            .method("POST").uri(uri)
            .header("x-access-key","test-secret-over-16-bytes")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"host":"localhost","username":"user","password":"secret","path":"../../etc/passwd"}"#))
            .unwrap();
        assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn invalid_upload_checksum_is_rejected_before_network_access() {
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sftp/upload")
        .header("x-access-key","test-secret-over-16-bytes")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"host":"localhost","username":"user","password":"secret","path":"file.txt","data_base64":"aGVsbG8=","sha256":"bad"}"#))
        .unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn resumable_sftp_routes_deny_unauthenticated_clients() {
    for route in ["start", "write", "status", "list", "finish", "abort"] {
        let req = Request::builder()
            .method("POST").uri(format!("/api/ssh/sftp/chunk/{route}"))
            .header("content-type","application/json")
            .body(Body::from(r#"{"host":"localhost","username":"alice"}"#))
            .unwrap();
        assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn resumable_sftp_rejects_bad_sizes_and_checksums_without_ssh() {
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/start")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type","application/json")
        .body(Body::from(r#"{"host":"localhost","username":"alice","password":"secret","path":"test.txt","total_bytes":0,"sha256":"bad"}"#))
        .unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/write")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type","application/json")
        .body(Body::from(r#"{"host":"localhost","username":"alice","password":"secret","upload_id":"aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa","offset":0,"data_base64":"YWJj","sha256":"bad"}"#))
        .unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn ranged_download_blocks_traversal_and_oversized_offsets() {
    for (path, offset) in [("../secrets", 0), ("notes.txt", 33554432)] {
        let body = format!(
            r#"{{"host":"localhost","username":"alice","password":"test","path":"{path}","offset":{offset}}}"#
        );
        let req = Request::builder()
            .method("POST").uri("/api/ssh/sftp/download/range")
            .header("x-access-key","test-secret-over-16-bytes")
            .header("content-type","application/json")
            .body(Body::from(body)).unwrap();
        assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
    }
}


#[tokio::test]
async fn resumable_sftp_list_does_not_accept_untrusted_queries() {
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/list")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{"host":"localhost","username":"alice","password":"test","path":"../other"}"#
        )).unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn unknown_ssh_connection_cannot_issue_a_websocket_ticket() {
    let req = Request::builder()
        .method("POST").uri("/api/auth/ws-ticket")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type","application/json")
        .body(Body::from(r#"{"session_id":"ssh-unknown","terminal_type":"ssh","connection_id":"conn-guessed"}"#))
        .unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ssh_session_without_owning_connection_cannot_be_closed() {
    let req = Request::builder()
        .method("DELETE").uri("/api/sessions/ssh-unknown")
        .header("x-access-key", "test-secret-over-16-bytes")
        .body(Body::empty()).unwrap();
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::NOT_FOUND);
}


#[tokio::test]
async fn upload_status_requires_fresh_ssh_credentials_not_only_shared_access_key() {
    let req = Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/status")
        .header("x-access-key", "test-secret-over-16-bytes")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"host":"valid.example","username":"alice","upload_id":"aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa"}"#))
        .unwrap();
    // Must reject before any network access or upload ID lookup.
    assert_eq!(test_app().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn remote_close_endpoint_requires_the_connection_capability() {
    let ssh_sessions = Arc::new(RemoteSessions::default());
    ssh_sessions.reserve("ssh-locked", "private-conn-id").unwrap();
    let app = test_app_with_ssh(ssh_sessions.clone());
    for wrong in [None, Some("wrong-conn")] {
        let mut request = Request::builder()
            .method("DELETE").uri("/api/sessions/ssh-locked")
            .header("x-access-key", "test-secret-over-16-bytes");
        if let Some(value) = wrong {
            request = request.header("x-ssh-connection-id", value);
        }
        let response = app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(ssh_sessions.has_id("ssh-locked"));
    }
    let response = app.clone().oneshot(
        Request::builder().method("DELETE").uri("/api/sessions/ssh-locked")
            .header("x-access-key", "test-secret-over-16-bytes")
            .header("x-ssh-connection-id", "private-conn-id")
            .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!ssh_sessions.has_id("ssh-locked"));
}

#[tokio::test]
async fn session_list_never_returns_an_ssh_reservation_secret() {
    let ssh_sessions = Arc::new(RemoteSessions::default());
    ssh_sessions.reserve("ssh-visible", "secret-connection-identifier").unwrap();
    let app = test_app_with_ssh(ssh_sessions);
    let response = app.oneshot(Request::builder()
        .uri("/api/sessions").header("x-access-key", "test-secret-over-16-bytes")
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("secret-connection-identifier"));
}


#[tokio::test]
async fn approved_origin_allows_scoped_ssh_close_header_preflight() {
    let response = test_app().oneshot(Request::builder()
        .method("OPTIONS").uri("/api/sessions/ssh-locked")
        .header("origin", "http://localhost:3000")
        .header("access-control-request-method", "DELETE")
        .header("access-control-request-headers", "x-access-key,x-ssh-connection-id")
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let allowed = response.headers().get("access-control-allow-headers")
        .expect("CORS allowed headers missing").to_str().unwrap().to_ascii_lowercase();
    assert!(allowed.contains("x-ssh-connection-id"));
}

#[tokio::test]
async fn untrusted_origin_cannot_preflight_ssh_close_capability() {
    let response = test_app().oneshot(Request::builder()
        .method("OPTIONS").uri("/api/sessions/ssh-locked")
        .header("origin", "https://attacker.invalid")
        .header("access-control-request-method", "DELETE")
        .header("access-control-request-headers", "x-access-key,x-ssh-connection-id")
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert!(response.headers().get("access-control-allow-origin").is_none());
}


fn rbac_test_config() -> Config {
    Config {
        bind: "127.0.0.1:8000".parse().unwrap(),
        access_key: "test-secret-over-16-bytes".into(),
        allowed_origins: vec!["http://localhost:3000".into()],
        database_path: ":memory:".into(),
        rbac_accounts: Some(parse_rbac_accounts(&serde_json::json!([
            {"id":"root","role":"admin","token":"A".repeat(40)},
            {"id":"alice","role":"operator","token":"B".repeat(40)},
            {"id":"bob","role":"operator","token":"C".repeat(40)},
            {"id":"guest","role":"viewer","token":"D".repeat(40)}
        ]).to_string()).unwrap()),
    }
}

fn rbac_test_app(ssh: Arc<RemoteSessions>) -> axum::Router {
    test_app_with_config(ssh, rbac_test_config())
}

#[tokio::test]
async fn rbac_disables_legacy_key_and_reports_individual_identity() {
    let app = rbac_test_app(Arc::new(RemoteSessions::default()));
    let old = app.clone().oneshot(
        Request::builder().uri("/api/ai/routes")
            .header("x-access-key","test-secret-over-16-bytes")
            .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
    let response = app.clone().oneshot(
        Request::builder().uri("/api/auth/status")
            .header("x-access-key","B".repeat(40))
            .body(Body::empty()).unwrap()
    ).await.unwrap();
    let body = axum::body::to_bytes(response.into_body(), 8192).await.unwrap();
    let status: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(status["authenticated"], true);
    assert_eq!(status["user_id"], "alice");
    assert_eq!(status["role"], "operator");
    let response = app.oneshot(Request::builder()
        .uri("/api/ai/routes")
        .header("x-access-key", "D".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn rbac_roles_deny_privileged_operations_before_network_access() {
    let app = rbac_test_app(Arc::new(RemoteSessions::default()));
    // The JSON must be structurally valid; otherwise Axum returns 422
    // at the extraction layer before the authorization guard is reached.
    // Operators are allowed SFTP access only after the *remote* SSH
    // server authenticates them. Admin-only operations must fail first.
    for (verb, endpoint, body) in [
        ("POST", "/api/ssh/host-key/trust",
         r#"{"host":"example.org","port":22,"expected_fingerprint_sha256":"SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#),
        ("PUT", "/api/ai/routes/chat",
         r#"{"mode":"chat","provider":"ollama","model":"test","approval":"deny"}"#),
    ] {
        let response = app.clone().oneshot(Request::builder()
            .method(verb).uri(endpoint)
            .header("x-access-key", "B".repeat(40))
            .header("content-type", "application/json")
            .body(Body::from(body)).unwrap()
        ).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{endpoint}");
    }
    // Viewers may not browse or mutate remote files, even when they
    // happen to hold a valid credential to the same SSH account.
    for endpoint in ["/api/ssh/sftp/list", "/api/ssh/sftp/chunk/start"] {
        let body = if endpoint.ends_with("start") {
            r#"{"host":"example.org","username":"alice","password":"not-used","path":"notes.txt","total_bytes":1,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#
        } else {
            r#"{"host":"example.org","username":"alice","password":"not-used","path":"."}"#
        };
        let response = app.clone().oneshot(Request::builder()
            .method("POST").uri(endpoint)
            .header("x-access-key", "D".repeat(40))
            .header("content-type", "application/json")
            .body(Body::from(body)).unwrap()
        ).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{endpoint}");
    }
    let viewer = app.clone().oneshot(Request::builder()
        .uri("/api/sessions")
        .header("x-access-key","D".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(viewer.status(), StatusCode::FORBIDDEN);
    let local_ticket = app.oneshot(Request::builder()
        .method("POST").uri("/api/auth/ws-ticket")
        .header("x-access-key", "B".repeat(40))
        .header("content-type", "application/json")
        .body(Body::from(r#"{"session_id":"local1","terminal_type":"local"}"#))
        .unwrap()
    ).await.unwrap();
    assert_eq!(local_ticket.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn rbac_owner_cannot_close_or_list_other_ssh_users_sessions() {
    let ssh = Arc::new(RemoteSessions::default());
    ssh.reserve_owned("ssh-alice", "cap-alice", "alice").unwrap();
    ssh.reserve_owned("ssh-bob", "cap-bob", "bob").unwrap();
    let app = rbac_test_app(ssh.clone());
    let list = app.clone().oneshot(Request::builder()
        .uri("/api/sessions").header("x-access-key","B".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(list.status(), StatusCode::OK);
    let body = axum::body::to_bytes(list.into_body(), 8192).await.unwrap();
    assert!(!String::from_utf8_lossy(&body).contains("ssh-bob"));
    let close_foreign = app.clone().oneshot(Request::builder()
        .method("DELETE").uri("/api/sessions/ssh-bob")
        .header("x-access-key","B".repeat(40))
        .header("x-ssh-connection-id","cap-bob")
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(close_foreign.status(), StatusCode::NOT_FOUND);
    assert!(ssh.has_id("ssh-bob"));
    let close_own = app.oneshot(Request::builder()
        .method("DELETE").uri("/api/sessions/ssh-alice")
        .header("x-access-key","B".repeat(40))
        .header("x-ssh-connection-id","cap-alice")
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(close_own.status(), StatusCode::OK);
    assert!(!ssh.has_id("ssh-alice"));
}


#[tokio::test]
async fn sftp_operator_cannot_use_owner_id_field_to_impersonate_someone() {
    let app = rbac_test_app(Arc::new(RemoteSessions::default()));
    let body = serde_json::json!({
        "host":"example.org", "username":"alice", "path":"notes.txt",
        "owner_id":"bob", "total_bytes":1, "sha256":"a".repeat(64)
    }).to_string();
    let response = app.oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/start")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(body)).unwrap()
    ).await.unwrap();
    // Request lacks SSH authentication. It must be rejected before any
    // remote SFTP creation or a client-supplied owner could take effect.
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}


#[test]
fn persisted_upload_owner_must_survive_restarting_the_rust_registry() {
    let store = Arc::new(Store::in_memory().unwrap());
    let id = uuid::Uuid::new_v4().to_string();
    let created_at_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    store.save_upload_checkpoint(&UploadCheckpoint {
        id: id.clone(),
        owner_id: "alice".into(),
        host: "example.org".into(),
        port: 22,
        username: "same-remote-user".into(),
        relative_path: "notes.txt".into(),
        remote_stage_name: format!(".winkterm-upload-{id}.part"),
        total_bytes: 100,
        expected_sha256: "a".repeat(64),
        offset: 0,
        created_at_secs,
    }).unwrap();

    // Construct and discard one registry, then restore the records into
    // another. The owner is loaded from SQLite, never the caller's JSON.
    let previous = UploadRegistry::persistent(store.clone()).unwrap();
    drop(previous);
    let resumed = UploadRegistry::persistent(store.clone()).unwrap();
    let ssh = SshTarget { host: "example.org".into(), port: 22 };
    let alice = UploadActor { id: "alice", is_admin: false };
    let bob = UploadActor { id: "bob", is_admin: false };
    let admin = UploadActor { id: "root", is_admin: true };
    assert_eq!(resumed.status_as(&id, &ssh, "same-remote-user", alice).unwrap().owner_id, "alice");
    assert!(resumed.status_as(&id, &ssh, "same-remote-user", bob).is_err());
    assert!(resumed.list_for_actor(&ssh, "same-remote-user", bob).unwrap().is_empty());
    assert_eq!(resumed.list_for_actor(&ssh, "same-remote-user", admin).unwrap().len(), 1);
}


#[tokio::test]
async fn rbac_admin_can_rotate_and_revoke_single_account_without_restart() {
    let app = rbac_test_app(Arc::new(RemoteSessions::default()));
    let root = "A".repeat(40);
    let alice = "B".repeat(40);
    // The list must never reveal any credential or digest.
    let res = app.clone().oneshot(Request::builder()
        .uri("/api/admin/accounts")
        .header("x-access-key", root.as_str())
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), 8192).await.unwrap();
    let list: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(list["accounts"].as_array().unwrap().len(), 4);
    let encoded = String::from_utf8_lossy(&body);
    assert!(!encoded.contains(&alice));
    assert!(!encoded.contains("token_sha256"));

    let response = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/rotate")
        .header("x-access-key", root.as_str())
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let result = axum::body::to_bytes(response.into_body(), 8192).await.unwrap();
    let rotated: serde_json::Value = serde_json::from_slice(&result).unwrap();
    let new_token = rotated["token"].as_str().unwrap().to_owned();
    assert_eq!(new_token.len(), 64);
    assert_ne!(new_token, alice);
    let old = app.clone().oneshot(Request::builder()
        .uri("/api/sessions").header("x-access-key", alice.as_str())
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
    let new = app.clone().oneshot(Request::builder()
        .uri("/api/sessions").header("x-access-key", &new_token)
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(new.status(), StatusCode::OK);

    let revoked = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/revoke")
        .header("x-access-key", root.as_str())
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(revoked.status(), StatusCode::OK);
    let blocked = app.clone().oneshot(Request::builder()
        .uri("/api/sessions").header("x-access-key", &new_token)
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(blocked.status(), StatusCode::UNAUTHORIZED);

    // A re-rotation re-enables a revoked account while invalidating the
    // prior rotated value, rather than exposing the original env token.
    let response = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/rotate")
        .header("x-access-key", root.as_str())
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let result = axum::body::to_bytes(response.into_body(), 8192).await.unwrap();
    let again: serde_json::Value = serde_json::from_slice(&result).unwrap();
    let enabled = app.oneshot(Request::builder()
        .uri("/api/sessions")
        .header("x-access-key", again["token"].as_str().unwrap())
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(enabled.status(), StatusCode::OK);
}

#[tokio::test]
async fn only_admin_may_manage_tokens_and_last_admin_is_immutable() {
    let app = rbac_test_app(Arc::new(RemoteSessions::default()));
    for uri in ["/api/admin/accounts/root/revoke", "/api/admin/accounts/root/rotate"] {
        let op = app.clone().oneshot(Request::builder()
            .method("POST").uri(uri).header("x-access-key", "B".repeat(40))
            .body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(op.status(), StatusCode::FORBIDDEN);
        let viewer = app.clone().oneshot(Request::builder()
            .method("POST").uri(uri).header("x-access-key", "D".repeat(40))
            .body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(viewer.status(), StatusCode::FORBIDDEN);
    }
    let root = "A".repeat(40);
    let self_revoke = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/root/revoke")
        .header("x-access-key", root.as_str()).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(self_revoke.status(), StatusCode::CONFLICT);
    let unknown = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/not-a-user/rotate")
        .header("x-access-key", root.as_str()).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(unknown.status(), StatusCode::CONFLICT);
    let alive = app.oneshot(Request::builder()
        .uri("/api/admin/accounts").header("x-access-key", root.as_str())
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(alive.status(), StatusCode::OK);
}

#[test]
fn outstanding_ticket_fingerprint_becomes_invalid_on_rotation_or_revoke() {
    use sha2::{Digest, Sha256};
    use winkterm_rust::auth::principal_for_digest_live;
    let cfg = rbac_test_config();
    let store = Store::in_memory().unwrap();
    let tickets = Tickets::default();
    let alice = "B".repeat(40);
    let digest: [u8; 32] = Sha256::digest(alice.as_bytes()).into();
    let token = tickets.issue_for(
        "ssh-alice", "ssh", Some("conn-secret"), "alice", digest,
    ).unwrap();
    store.rotate_api_token(&cfg, "alice", [0x4a; 32]).unwrap();
    let claim = tickets.consume_for(
        &token, "ssh-alice", "ssh", Some("conn-secret"),
    ).unwrap();
    assert_eq!(claim.owner_id, "alice");
    assert!(principal_for_digest_live(&claim.credential_digest, &cfg, &store).is_none());
    let token = tickets.issue_for(
        "ssh-alice", "ssh", Some("conn-secret"), "alice", [0x4a; 32],
    ).unwrap();
    store.revoke_api_token(&cfg, "alice").unwrap();
    let claim = tickets.consume_for(
        &token, "ssh-alice", "ssh", Some("conn-secret"),
    ).unwrap();
    assert!(principal_for_digest_live(&claim.credential_digest, &cfg, &store).is_none());
}


#[tokio::test]
async fn revoke_reclaims_own_ssh_resources_and_pending_tickets_without_harming_others() {
    use sha2::{Digest, Sha256};
    let ssh = Arc::new(RemoteSessions::default());
    let tickets = Arc::new(Tickets::default());
    let app = test_app_with_config_and_tickets(
        ssh.clone(), tickets.clone(), rbac_test_config()
    );

    let alice_hash: [u8;32] = Sha256::digest("B".repeat(40).as_bytes()).into();
    let bob_hash: [u8;32] = Sha256::digest("C".repeat(40).as_bytes()).into();
    // Match the production reservation's authenticated generation.
    ssh.reserve_for_credential("alice-slow", "alice-connection", "alice", alice_hash).unwrap();
    ssh.reserve_for_credential("bob-slow", "bob-connection", "bob", bob_hash).unwrap();
    let alice_ticket = tickets.issue_for(
        "alice-slow", "ssh", Some("alice-connection"), "alice", alice_hash
    ).unwrap();
    let bob_ticket = tickets.issue_for(
        "bob-slow", "ssh", Some("bob-connection"), "bob", bob_hash
    ).unwrap();

    let resp = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/revoke")
        .header("x-access-key", "A".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 8192).await.unwrap();
    let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(result["ssh_sessions_closed"], 1);
    assert_eq!(result["pending_tickets_purged"], 1);
    assert_eq!(result["cleanup_complete"], true);
    assert!(!ssh.has_id("alice-slow"));
    assert!(ssh.has_id("bob-slow"));
    assert!(tickets.consume_for(
        &alice_ticket, "alice-slow", "ssh", Some("alice-connection")
    ).is_none());
    assert!(tickets.consume_for(
        &bob_ticket, "bob-slow", "ssh", Some("bob-connection")
    ).is_some());

    // Repeated cleanup is safe. Rotating Alice's key re-enables her account
    // but must not reanimate previously stopped SSH sessions.
    let rotated = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/rotate")
        .header("x-access-key", "A".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(rotated.status(), StatusCode::OK);
    assert!(!ssh.has_id("alice-slow"));
    assert!(ssh.has_id("bob-slow"));
}

#[tokio::test]
async fn rotating_a_token_terminates_previous_connection_reservation() {
    use sha2::{Digest, Sha256};
    let ssh = Arc::new(RemoteSessions::default());
    let tickets = Arc::new(Tickets::default());
    let app = test_app_with_config_and_tickets(ssh.clone(), tickets.clone(), rbac_test_config());
    let alice_hash: [u8;32] = Sha256::digest("B".repeat(40).as_bytes()).into();
    let bob_hash: [u8;32] = Sha256::digest("C".repeat(40).as_bytes()).into();
    ssh.reserve_for_credential("alice-reserved", "old-key-cap", "alice", alice_hash).unwrap();
    ssh.reserve_for_credential("bob-reserved", "bob-key-cap", "bob", bob_hash).unwrap();
    let old_ticket = tickets.issue_for("alice-reserved", "ssh", Some("old-key-cap"), "alice", alice_hash).unwrap();
    let response = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/rotate")
        .header("x-access-key", "A".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!ssh.has_id("alice-reserved"));
    assert!(ssh.has_id("bob-reserved"));
    let result = axum::body::to_bytes(response.into_body(), 8192).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&result).unwrap();
    assert_eq!(json["ssh_sessions_closed"], 1);
    assert_eq!(json["pending_tickets_purged"], 1);
    assert_eq!(json["cleanup_complete"], true);
    assert!(tickets.consume_for(&old_ticket, "alice-reserved", "ssh", Some("old-key-cap")).is_none());

    // Reuse the public ID with the newly issued digest. The next mutation
    // must target this actual generation, not the original configured key.
    let fresh = json["token"].as_str().unwrap();
    let fresh_hash: [u8;32] = Sha256::digest(fresh.as_bytes()).into();
    assert_ne!(fresh_hash, alice_hash);
    ssh.reserve_for_credential("alice-reserved", "fresh-key-cap", "alice", fresh_hash).unwrap();
    let fresh_ticket = tickets.issue_for("alice-reserved", "ssh", Some("fresh-key-cap"), "alice", fresh_hash).unwrap();
    let revoked = app.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/revoke")
        .header("x-access-key", "A".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(revoked.status(), StatusCode::OK);
    let body = axum::body::to_bytes(revoked.into_body(), 8192).await.unwrap();
    let revoked: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(revoked["ssh_sessions_closed"], 1);
    assert_eq!(revoked["pending_tickets_purged"], 1);
    assert_eq!(revoked["cleanup_complete"], true);
    assert!(!ssh.has_id("alice-reserved"));
    assert!(ssh.has_id("bob-reserved"));
    assert!(tickets.consume_for(&fresh_ticket, "alice-reserved", "ssh", Some("fresh-key-cap")).is_none());
}


fn encrypted_vault_api() -> axum::Router {
    let store = Arc::new(Store::in_memory().unwrap());
    store.enable_vault(VaultKey::from_bytes([0x73; 32])).unwrap();
    router(AppState {
        config: Arc::new(rbac_test_config()),
        sessions: Arc::new(Sessions::default()),
        ssh_sessions: Arc::new(RemoteSessions::default()),
        upload_sessions: Arc::new(UploadRegistry::default()),
        tickets: Arc::new(Tickets::default()),
        store,
    })
}

#[tokio::test]
async fn ssh_vault_encrypts_owner_credentials_and_never_lists_secrets() {
    let api = encrypted_vault_api();
    let secret = "test-ssh-passphrase-do-not-display";
    let request = serde_json::json!({
        "label":"Private server", "host":"example.org", "port":22,
        "username":"remote", "auth_type":"password", "password":secret,
    }).to_string();
    let saved = api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/credentials")
        .header("content-type","application/json")
        .header("x-access-key","B".repeat(40))
        .body(Body::from(request)).unwrap()).await.unwrap();
    assert_eq!(saved.status(), StatusCode::CREATED);
    assert_eq!(saved.headers()["cache-control"], "no-store");
    let saved_bytes = axum::body::to_bytes(saved.into_body(), 16384).await.unwrap();
    assert!(!String::from_utf8_lossy(&saved_bytes).contains(secret));
    let saved_json: serde_json::Value = serde_json::from_slice(&saved_bytes).unwrap();
    let id = saved_json["credential"]["id"].as_str().unwrap().to_owned();
    assert_eq!(saved_json["credential"]["owner_id"], "alice");

    let alice_list = api.clone().oneshot(Request::builder()
        .uri("/api/ssh/credentials").header("x-access-key","B".repeat(40))
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(alice_list.status(), StatusCode::OK);
    let alice_bytes = axum::body::to_bytes(alice_list.into_body(), 16384).await.unwrap();
    assert!(!String::from_utf8_lossy(&alice_bytes).contains(secret));
    assert!(String::from_utf8_lossy(&alice_bytes).contains(&id));

    let bob_list = api.clone().oneshot(Request::builder()
        .uri("/api/ssh/credentials").header("x-access-key","C".repeat(40))
        .body(Body::empty()).unwrap()).await.unwrap();
    let bob_bytes = axum::body::to_bytes(bob_list.into_body(), 16384).await.unwrap();
    assert!(!String::from_utf8_lossy(&bob_bytes).contains(&id));
    let viewer_list = api.clone().oneshot(Request::builder()
        .uri("/api/ssh/credentials").header("x-access-key","D".repeat(40))
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(viewer_list.status(), StatusCode::FORBIDDEN);
    let bob_delete = api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/ssh/credentials/{id}"))
        .header("x-access-key","C".repeat(40))
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(bob_delete.status(), StatusCode::NOT_FOUND);
    let deleted = api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/ssh/credentials/{id}"))
        .header("x-access-key","B".repeat(40))
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(deleted.status(), StatusCode::OK);
    let deleted_again = api.oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/ssh/credentials/{id}"))
        .header("x-access-key","B".repeat(40))
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(deleted_again.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn vault_fails_closed_when_disabled_and_rejects_owner_injection() {
    let api = rbac_test_app(Arc::new(RemoteSessions::default()));
    let disabled = api.clone().oneshot(Request::builder()
        .uri("/api/ssh/credentials").header("x-access-key","B".repeat(40))
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(disabled.status(), StatusCode::FORBIDDEN);
    let alice = encrypted_vault_api();
    let injected = alice.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/credentials")
        .header("content-type","application/json")
        .header("x-access-key","B".repeat(40))
        .body(Body::from(serde_json::json!({
            "label":"Wrong owner", "host":"example.org", "port":22,
            "username":"remote", "auth_type":"password", "password":"foo",
            "owner_id":"bob"
        }).to_string())).unwrap()).await.unwrap();
    assert_eq!(injected.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let conflicting = alice.oneshot(Request::builder()
        .method("POST").uri("/api/ssh/credentials")
        .header("content-type","application/json")
        .header("x-access-key","B".repeat(40))
        .body(Body::from(serde_json::json!({
            "label":"Bad auth", "host":"example.org", "port":22,
            "username":"remote", "auth_type":"password", "password":"foo",
            "private_key":"private-data"
        }).to_string())).unwrap()).await.unwrap();
    assert_eq!(conflicting.status(), StatusCode::BAD_REQUEST);
}


#[tokio::test]
async fn saved_ssh_credentials_are_owner_scoped_on_every_sftp_entry_point() {
    let api = encrypted_vault_api();
    let saved = api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/credentials")
        .header("content-type","application/json")
        .header("x-access-key","B".repeat(40))
        .body(Body::from(serde_json::json!({
            "label":"Remote SFTP", "host":"127.0.0.1","port":2222,
            "username":"remote", "auth_type":"password",
            "password":"Example SSH password never returned"
        }).to_string())).unwrap()).await.unwrap();
    assert_eq!(saved.status(),StatusCode::CREATED);
    let body = axum::body::to_bytes(saved.into_body(), 16384).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let id = payload["credential"]["id"].as_str().unwrap();

    // Every SFTP route must reject Bob, even though he holds a valid
    // WinkTerm Operator API key and knows Alice's credential UUID.
    for (uri, extra) in [
        ("/api/ssh/sftp/list", serde_json::json!({"path":"."})),
        ("/api/ssh/sftp/download", serde_json::json!({"path":"notes.txt"})),
        ("/api/ssh/sftp/download/range", serde_json::json!({"path":"notes.txt","offset":0})),
        ("/api/ssh/sftp/upload", serde_json::json!({
            "path":"notes.txt","data_base64":"YQ==",
            "sha256":"ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb"
        })),
        ("/api/ssh/sftp/chunk/start", serde_json::json!({
            "path":"notes.txt","total_bytes":1,"sha256":"a".repeat(64)
        })),
        ("/api/ssh/sftp/chunk/write", serde_json::json!({
            "upload_id":uuid::Uuid::new_v4().to_string(),"offset":0,
            "data_base64":"YQ==",
            "sha256":"ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb"
        })),
        ("/api/ssh/sftp/chunk/status", serde_json::json!({
            "upload_id":uuid::Uuid::new_v4().to_string()
        })),
        ("/api/ssh/sftp/chunk/list", serde_json::json!({})),
        ("/api/ssh/sftp/chunk/finish", serde_json::json!({
            "upload_id":uuid::Uuid::new_v4().to_string()
        })),
        ("/api/ssh/sftp/chunk/abort", serde_json::json!({
            "upload_id":uuid::Uuid::new_v4().to_string()
        })),
    ] {
        let mut request = serde_json::json!({
            "host":"127.0.0.1", "port":2222, "username":"remote",
            "credential_id":id
        });
        for (key, value) in extra.as_object().unwrap() {
            request[key] = value.clone();
        }
        for (key, expected) in [("C".repeat(40),StatusCode::NOT_FOUND),
                                ("D".repeat(40),StatusCode::FORBIDDEN)] {
            let denied = api.clone().oneshot(Request::builder()
                .method("POST").uri(uri)
                .header("content-type","application/json")
                .header("x-access-key",key)
                .body(Body::from(request.to_string())).unwrap()).await.unwrap();
            assert_eq!(denied.status(),expected,"{uri}");
        }
    }

    for (uri, extra) in [
        ("/api/ssh/sftp/list",serde_json::json!({"path":"."})),
        ("/api/ssh/sftp/chunk/list",serde_json::json!({})),
    ] {
        for mixed in [
            serde_json::json!({"password":"wrong"}),
            serde_json::json!({"auth_type":"password"}),
            serde_json::json!({"private_key":"-----BEGIN PRIVATE KEY-----"}),
            serde_json::json!({"passphrase":"not-allowed"}),
        ] {
            let mut request = serde_json::json!({
                "host":"127.0.0.1", "port":2222, "username":"remote",
                "credential_id":id
            });
            for obj in [extra.as_object().unwrap(),mixed.as_object().unwrap()] {
                for (key, value) in obj {
                    request[key] = value.clone();
                }
            }
            let denied = api.clone().oneshot(Request::builder()
                .method("POST").uri(uri)
                .header("content-type","application/json")
                .header("x-access-key","B".repeat(40))
                .body(Body::from(request.to_string())).unwrap()).await.unwrap();
            assert_eq!(denied.status(),StatusCode::BAD_REQUEST,"{uri}");
        }
    }

    for (host,port,username) in [
        ("another.host",2222,"remote"),
        ("127.0.0.1",2022,"remote"),
        ("127.0.0.1",2222,"someone-else"),
    ] {
        let denied = api.clone().oneshot(Request::builder()
            .method("POST").uri("/api/ssh/sftp/list")
            .header("content-type","application/json")
            .header("x-access-key","B".repeat(40))
            .body(Body::from(serde_json::json!({
                "host":host,"port":port,"username":username,
                "credential_id":id,"path":"."
            }).to_string())).unwrap()).await.unwrap();
        assert_eq!(denied.status(),StatusCode::NOT_FOUND);
    }

    // Deleting the saved entry must invalidate the UUID for future
    // SFTP requests, regardless of the original API session.
    let deleted = api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/ssh/credentials/{id}"))
        .header("x-access-key","B".repeat(40))
        .body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(deleted.status(),StatusCode::OK);
    let gone = api.oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/list")
        .header("content-type","application/json")
        .header("x-access-key","B".repeat(40))
        .body(Body::from(serde_json::json!({
            "host":"127.0.0.1","port":2222,"username":"remote",
            "credential_id":id,"path":"."
        }).to_string())).unwrap()).await.unwrap();
    assert_eq!(gone.status(),StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn saved_sftp_reference_requires_enabled_vault() {
    let api = rbac_test_app(Arc::new(RemoteSessions::default()));
    let denied = api.oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/list")
        .header("content-type","application/json")
        .header("x-access-key","B".repeat(40))
        .body(Body::from(serde_json::json!({
            "host":"127.0.0.1","port":2222,"username":"remote",
            "credential_id":uuid::Uuid::new_v4().to_string(),"path":"."
        }).to_string())).unwrap()).await.unwrap();
    assert_eq!(denied.status(),StatusCode::FORBIDDEN);
}
