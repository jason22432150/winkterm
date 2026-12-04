//! Integration test for a deliberately isolated OpenSSH fixture on loopback.
//! Disabled unless the CI job opts in.
use std::{env, path::Path, sync::Arc, time::Duration};
use axum::{body::{to_bytes, Body}, http::{Request, StatusCode}};
use tower::ServiceExt;
use winkterm_rust::{
    ssh::{probe_host, require_trusted_host, HostTrust, PinResult, SshCredential, SshTarget, VerifiedSshSession},
    ssh_terminal::{RemoteTerminal, RemoteSessions},
    sftp_chunk::{UploadRegistry, UploadActor},
    server::{router, AppState},
    config::{Config, parse_rbac_accounts},
    terminal::Sessions,
    tickets::Tickets,
    storage::Store,
    vault::VaultKey,
};
use zeroize::Zeroizing;

#[tokio::test]
async fn verified_openssh_shell_and_sftp_work() {
    if env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") {
        return;
    }
    let password = env::var("WINKTERM_SSH_E2E_PASSWORD").expect("SSH E2E fixture password missing");
    let expected = env::var("WINKTERM_SSH_E2E_FINGERPRINT").expect("SSH E2E expected fingerprint missing");
    let target = SshTarget { host: "127.0.0.1".into(), port: 23222 };
    let store = Arc::new(Store::in_memory().unwrap());

    let observed = probe_host(target.clone()).unwrap();
    assert_eq!(observed.fingerprint_sha256, expected);
    assert_eq!(store.check_ssh_host_key(&observed).unwrap(), HostTrust::Unknown);
    assert!(VerifiedSshSession::connect(target.clone(), &store).is_err());
    assert!(require_trusted_host(&store, &observed).is_err());
    assert_eq!(store.pin_ssh_host_key(&observed).unwrap(), PinResult::Added);


    // Exercise the actual Rust HTTP boundary with disposable OpenSSH:
    // attachment credentials must be created by the backend, never
    // leaked through listing or accepted from a caller-chosen value.
    let api_session = format!("ssh-api-{}", uuid::Uuid::new_v4().simple());
    let api = router(AppState {
        store: store.clone(),
        sessions: Arc::new(Sessions::default()),
        ssh_sessions: Arc::new(RemoteSessions::default()),
        upload_sessions: Arc::new(UploadRegistry::default()),
        tickets: Arc::new(Tickets::default()),
        config: Arc::new(Config {
            bind: "127.0.0.1:8000".parse().unwrap(),
            access_key: "test-secret-over-16-bytes".into(),
            allowed_origins: vec!["http://localhost:3000".into()],
            database_path: ":memory:".into(),
            rbac_accounts: None,
        }),
    });
    let started = api.clone().oneshot(
        Request::builder().method("POST").uri("/api/ssh/sessions")
            .header("x-access-key", "test-secret-over-16-bytes")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::json!({
                "session_id":api_session, "connection_id":"predictable-id",
                "host":"127.0.0.1", "port":23222,
                "username":"winktermtest", "password":password.clone(),
            }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(started.status(), StatusCode::CREATED);
    let started_body = to_bytes(started.into_body(), 16 * 1024).await.unwrap();
    let started_json: serde_json::Value = serde_json::from_slice(&started_body).unwrap();
    let connection_id = started_json["connection_id"].as_str().unwrap().to_owned();
    assert!(connection_id.starts_with("conn-") && connection_id.len() == 37);
    assert_ne!(connection_id, "predictable-id");

    let listing = api.clone().oneshot(
        Request::builder().uri("/api/sessions")
            .header("x-access-key", "test-secret-over-16-bytes")
            .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(listing.status(), StatusCode::OK);
    let listing_body = to_bytes(listing.into_body(), 16 * 1024).await.unwrap();
    assert!(!String::from_utf8_lossy(&listing_body).contains(&connection_id));

    for guessed in ["predictable-id", "wrong-conn"] {
        let ticket = api.clone().oneshot(
            Request::builder().method("POST").uri("/api/auth/ws-ticket")
                .header("x-access-key", "test-secret-over-16-bytes")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::json!({
                    "session_id":api_session, "terminal_type":"ssh",
                    "connection_id":guessed,
                }).to_string())).unwrap()
        ).await.unwrap();
        assert_eq!(ticket.status(), StatusCode::NOT_FOUND);
    }
    let valid_ticket = api.clone().oneshot(
        Request::builder().method("POST").uri("/api/auth/ws-ticket")
            .header("x-access-key", "test-secret-over-16-bytes")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::json!({
                "session_id":api_session, "terminal_type":"ssh",
                "connection_id":connection_id,
            }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(valid_ticket.status(), StatusCode::OK);

    let rejected_close = api.clone().oneshot(
        Request::builder().method("DELETE")
            .uri(format!("/api/sessions/{api_session}"))
            .header("x-access-key", "test-secret-over-16-bytes")
            .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(rejected_close.status(), StatusCode::FORBIDDEN);
    let closed = api.clone().oneshot(
        Request::builder().method("DELETE")
            .uri(format!("/api/sessions/{api_session}"))
            .header("x-access-key", "test-secret-over-16-bytes")
            .header("x-ssh-connection-id", connection_id)
            .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(closed.status(), StatusCode::OK);


    // Verify SSH Session ownership in the real HTTP + OpenSSH flow. Both
    // WinkTerm accounts deliberately share the *same* remote SSH account:
    // guessing the other person's session ID and attachment capability
    // must not allow disclosure or takeover.
    let rbac_state = AppState {
        store: store.clone(),
        sessions: Arc::new(Sessions::default()),
        ssh_sessions: Arc::new(RemoteSessions::default()),
        upload_sessions: Arc::new(UploadRegistry::default()),
        tickets: Arc::new(Tickets::default()),
        config: Arc::new(Config {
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
        }),
    };
    store.enable_vault(VaultKey::from_bytes([0x53; 32])).unwrap();
    let rbac_api = router(rbac_state);

    // Saved credentials must be encrypted at rest and owned by the
    // WinkTerm account even if both web users share a remote SSH login.
    let saved_response = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/credentials")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "label":"CI OpenSSH", "host":"127.0.0.1", "port":23222,
            "username":"winktermtest", "auth_type":"password",
            "password":password.clone(),
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(saved_response.status(), StatusCode::CREATED);
    let saved_bytes = to_bytes(saved_response.into_body(), 8192).await.unwrap();
    assert!(!String::from_utf8_lossy(&saved_bytes).contains(&password));
    let saved: serde_json::Value = serde_json::from_slice(&saved_bytes).unwrap();
    let credential_id = saved["credential"]["id"].as_str().unwrap().to_owned();

    let bob_saved_list = rbac_api.clone().oneshot(Request::builder()
        .uri("/api/ssh/credentials")
        .header("x-access-key","C".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    let bob_data = to_bytes(bob_saved_list.into_body(), 8192).await.unwrap();
    assert!(!String::from_utf8_lossy(&bob_data).contains(&credential_id));

    let saved_session_id = format!("ssh-vault-{}", uuid::Uuid::new_v4().simple());
    let saved_connect_body = serde_json::json!({
        "session_id":saved_session_id, "host":"127.0.0.1", "port":23222,
        "username":"winktermtest", "credential_id":credential_id,
    }).to_string();
    let bob_saved_connect = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sessions")
        .header("x-access-key","C".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(saved_connect_body.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(bob_saved_connect.status(), StatusCode::NOT_FOUND);

    let saved_connect = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sessions")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(saved_connect_body)).unwrap()
    ).await.unwrap();
    assert_eq!(saved_connect.status(), StatusCode::CREATED);
    let connected: serde_json::Value = serde_json::from_slice(
        &to_bytes(saved_connect.into_body(), 8192).await.unwrap()
    ).unwrap();
    let saved_connection_id = connected["connection_id"].as_str().unwrap().to_owned();
    let close_saved = rbac_api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/sessions/{saved_session_id}"))
        .header("x-access-key","B".repeat(40))
        .header("x-ssh-connection-id",saved_connection_id)
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(close_saved.status(), StatusCode::OK);

    // All SFTP API modes use the exact same encrypted credential UUID.
    // No SFTP request below contains the SSH password or a PEM key.
    let saved_sftp_request = |endpoint: &str, extra: serde_json::Value| {
        let mut body = serde_json::json!({
            "host":"127.0.0.1", "port":23222,
            "username":"winktermtest", "credential_id":credential_id,
        });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        rbac_api.clone().oneshot(Request::builder()
            .method("POST").uri(endpoint)
            .header("content-type","application/json")
            .header("x-access-key","B".repeat(40))
            .body(Body::from(body.to_string())).unwrap())
    };
    let saved_list = saved_sftp_request(
        "/api/ssh/sftp/list",serde_json::json!({"path":"."})
    ).await.unwrap();
    assert_eq!(saved_list.status(),StatusCode::OK);

    let new_directory = format!("vault-dir-{}",uuid::Uuid::new_v4().simple());
    let nested = format!("{new_directory}/child");
    let mkdir = "/api/ssh/sftp/mkdir";
    for invalid in [".","../escape","/tmp/escape","a/../b",".winkterm-upload-test","a//b"] {
        let response = saved_sftp_request(mkdir,serde_json::json!({"path":invalid})).await.unwrap();
        assert_eq!(response.status(),StatusCode::BAD_REQUEST);
    }
    for (token,status) in [("C",StatusCode::NOT_FOUND),("D",StatusCode::FORBIDDEN)] {
        let response = rbac_api.clone().oneshot(Request::builder()
            .method("POST").uri(mkdir).header("content-type","application/json")
            .header("x-access-key",token.repeat(40))
            .body(Body::from(serde_json::json!({"host":"127.0.0.1","port":23222,
                "username":"winktermtest","credential_id":credential_id,"path":new_directory}).to_string())).unwrap()
        ).await.unwrap();
        assert_eq!(response.status(),status);
    }
    for invalid in ["escape-external/winkterm-mkdir-test","internal-dir-link/winkterm-mkdir-test",
        "internal-dir-link","ci-test-file.txt","internal-file-link",nested.as_str()] {
        let response = saved_sftp_request(mkdir,serde_json::json!({"path":invalid})).await.unwrap();
        assert_eq!(response.status(),StatusCode::BAD_GATEWAY);
    }
    let created = saved_sftp_request(mkdir,serde_json::json!({"path":new_directory})).await.unwrap();
    assert_eq!(created.status(),StatusCode::CREATED);
    let body:serde_json::Value = serde_json::from_slice(&to_bytes(created.into_body(),8192).await.unwrap()).unwrap();
    assert_eq!(body,serde_json::json!({"directory":{"relative_path":new_directory,"created":true}}));
    assert_eq!(saved_sftp_request(mkdir,serde_json::json!({"path":new_directory})).await.unwrap().status(),StatusCode::BAD_GATEWAY);
    assert_eq!(saved_sftp_request(mkdir,serde_json::json!({"path":nested})).await.unwrap().status(),StatusCode::CREATED);
    let children = saved_sftp_request("/api/ssh/sftp/list",serde_json::json!({"path":new_directory})).await.unwrap();
    assert_eq!(children.status(),StatusCode::OK);
    let body:serde_json::Value = serde_json::from_slice(&to_bytes(children.into_body(),16384).await.unwrap()).unwrap();
    assert!(body["directory"]["entries"].as_array().unwrap().iter().any(|entry|entry["name"]=="child" && entry["is_dir"]==true));
    let empty = saved_sftp_request("/api/ssh/sftp/list",serde_json::json!({"path":nested})).await.unwrap();
    assert_eq!(empty.status(),StatusCode::OK);
    let body:serde_json::Value = serde_json::from_slice(&to_bytes(empty.into_body(),8192).await.unwrap()).unwrap();
    assert_eq!(body["directory"]["entries"],serde_json::json!([]));
    println!("PASS: real OpenSSH SFTP mkdir, nested directory, conflict, traversal, symlinks and owner/role isolation");

    let bytes = b"saved-credential-sftp-upload";
    let filename = format!("vault-file-{}.txt",uuid::Uuid::new_v4());
    let digest = format!("{:x}", sha2::Sha256::digest(bytes));
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    let sent = saved_sftp_request("/api/ssh/sftp/upload",serde_json::json!({
        "path":filename,"data_base64":encoded,"sha256":digest
    })).await.unwrap();
    assert_eq!(sent.status(),StatusCode::OK);
    let downloaded = saved_sftp_request("/api/ssh/sftp/download",serde_json::json!({
        "path":filename
    })).await.unwrap();
    assert_eq!(downloaded.status(),StatusCode::OK);
    let file_body: serde_json::Value = serde_json::from_slice(
        &to_bytes(downloaded.into_body(),65536).await.unwrap()
    ).unwrap();
    assert_eq!(file_body["file"]["data_base64"],encoded);

    let ranged = saved_sftp_request("/api/ssh/sftp/download/range",serde_json::json!({
        "path":filename,"offset":0
    })).await.unwrap();
    assert_eq!(ranged.status(),StatusCode::OK);

    let rename = "/api/ssh/sftp/rename";
    for (path,name) in [(".","new"),(filename.as_str(),"../new"),(filename.as_str(),"dir/new"),
        (filename.as_str(),".winkterm-upload-x"),(filename.as_str(),filename.as_str())] {
        assert_eq!(saved_sftp_request(rename,serde_json::json!({"path":path,"new_name":name,"is_dir":false}))
            .await.unwrap().status(),StatusCode::BAD_REQUEST);
    }
    for (token,status) in [("C",StatusCode::NOT_FOUND),("D",StatusCode::FORBIDDEN)] {
        let response = rbac_api.clone().oneshot(Request::builder()
            .method("POST").uri(rename).header("content-type","application/json")
            .header("x-access-key",token.repeat(40))
            .body(Body::from(serde_json::json!({"host":"127.0.0.1","port":23222,
                "username":"winktermtest","credential_id":credential_id,"path":filename,
                "new_name":"denied-rename","is_dir":false}).to_string())).unwrap()).await.unwrap();
        assert_eq!(response.status(),status);
    }
    for (path,name,is_dir) in [(filename.as_str(),"ci-test-file.txt",false),
        (filename.as_str(),"internal-file-link",false),(filename.as_str(),"wrong-kind",true),
        ("internal-dir-link","renamed-link",true),("internal-file-link","renamed-link",false),
        ("escape-external/passwd","renamed-passwd",false)] {
        assert_eq!(saved_sftp_request(rename,serde_json::json!({"path":path,"new_name":name,"is_dir":is_dir}))
            .await.unwrap().status(),StatusCode::BAD_GATEWAY);
    }
    let renamed_file = format!("renamed-{}",filename);
    let response = saved_sftp_request(rename,serde_json::json!({"path":filename,"new_name":renamed_file,"is_dir":false})).await.unwrap();
    assert_eq!(response.status(),StatusCode::OK);
    let body:serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(),8192).await.unwrap()).unwrap();
    assert_eq!(body,serde_json::json!({"entry":{"old_path":filename,"relative_path":renamed_file,"is_dir":false}}));
    let response = saved_sftp_request("/api/ssh/sftp/download",serde_json::json!({"path":renamed_file})).await.unwrap();
    assert_eq!(response.status(),StatusCode::OK);
    let body:serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(),65536).await.unwrap()).unwrap();
    assert_eq!(body["file"]["data_base64"],encoded);
    assert_eq!(saved_sftp_request("/api/ssh/sftp/download",serde_json::json!({"path":filename})).await.unwrap().status(),StatusCode::BAD_GATEWAY);
    let renamed_directory = format!("renamed-{}",new_directory);
    let response = saved_sftp_request(rename,serde_json::json!({"path":new_directory,"new_name":renamed_directory,"is_dir":true})).await.unwrap();
    assert_eq!(response.status(),StatusCode::OK);
    let response = saved_sftp_request("/api/ssh/sftp/list",serde_json::json!({"path":format!("{renamed_directory}/child")})).await.unwrap();
    assert_eq!(response.status(),StatusCode::OK);
    assert_eq!(saved_sftp_request("/api/ssh/sftp/list",serde_json::json!({"path":new_directory})).await.unwrap().status(),StatusCode::BAD_GATEWAY);
    println!("PASS: real OpenSSH SFTP file/directory rename, content preservation, existing destination, traversal, symlinks and owner/role isolation");

    let delete = "/api/ssh/sftp/delete";
    for (path,confirmation) in [(".","."),("../escape","../escape"),
        (renamed_file.as_str(),"wrong"),(".winkterm-upload-test",".winkterm-upload-test")] {
        assert_eq!(saved_sftp_request(delete,serde_json::json!({"path":path,"confirmation":confirmation,"is_dir":false}))
            .await.unwrap().status(),StatusCode::BAD_REQUEST);
    }
    for (token,status) in [("C",StatusCode::NOT_FOUND),("D",StatusCode::FORBIDDEN)] {
        let response = rbac_api.clone().oneshot(Request::builder()
            .method("POST").uri(delete).header("content-type","application/json")
            .header("x-access-key",token.repeat(40))
            .body(Body::from(serde_json::json!({"host":"127.0.0.1","port":23222,
                "username":"winktermtest","credential_id":credential_id,"path":renamed_file,
                "confirmation":renamed_file,"is_dir":false}).to_string())).unwrap()).await.unwrap();
        assert_eq!(response.status(),status);
    }
    for (path,is_dir) in [(renamed_file.as_str(),true),(renamed_directory.as_str(),false),
        (renamed_directory.as_str(),true),("internal-dir-link",true),("internal-file-link",false),
        ("escape-external/passwd",false)] {
        assert_eq!(saved_sftp_request(delete,serde_json::json!({"path":path,"confirmation":path,"is_dir":is_dir}))
            .await.unwrap().status(),StatusCode::BAD_GATEWAY);
    }
    // The failed nonempty-directory operation leaves its child untouched.
    let child = format!("{renamed_directory}/child");
    assert_eq!(saved_sftp_request("/api/ssh/sftp/list",serde_json::json!({"path":child})).await.unwrap().status(),StatusCode::OK);
    let response = saved_sftp_request("/api/ssh/sftp/download",serde_json::json!({"path":renamed_file})).await.unwrap();
    assert_eq!(response.status(),StatusCode::OK);
    let body:serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(),65536).await.unwrap()).unwrap();
    assert_eq!(body["file"]["data_base64"],encoded);
    for (path,is_dir) in [(renamed_file.as_str(),false),(child.as_str(),true),(renamed_directory.as_str(),true)] {
        let response = saved_sftp_request(delete,serde_json::json!({"path":path,"confirmation":path,"is_dir":is_dir})).await.unwrap();
        assert_eq!(response.status(),StatusCode::OK);
        let body:serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(),8192).await.unwrap()).unwrap();
        assert_eq!(body,serde_json::json!({"entry":{"relative_path":path,"is_dir":is_dir,"deleted":true}}));
        assert_eq!(saved_sftp_request(delete,serde_json::json!({"path":path,"confirmation":path,"is_dir":is_dir})).await.unwrap().status(),StatusCode::BAD_GATEWAY);
    }
    assert_eq!(saved_sftp_request("/api/ssh/sftp/download",serde_json::json!({"path":renamed_file})).await.unwrap().status(),StatusCode::BAD_GATEWAY);
    assert_eq!(saved_sftp_request("/api/ssh/sftp/list",serde_json::json!({"path":renamed_directory})).await.unwrap().status(),StatusCode::BAD_GATEWAY);
    println!("PASS: real OpenSSH SFTP file and empty-directory deletion, nonempty preservation, exact confirmation and scope denial");

    let chunk_bytes = b"vault-resumable-chunk";
    let chunk_digest = format!("{:x}",sha2::Sha256::digest(chunk_bytes));
    let chunk_path = format!("vault-chunk-{}.txt",uuid::Uuid::new_v4());
    let started = saved_sftp_request("/api/ssh/sftp/chunk/start",serde_json::json!({
        "path":chunk_path,"total_bytes":chunk_bytes.len(),"sha256":chunk_digest
    })).await.unwrap();
    assert_eq!(started.status(),StatusCode::OK);
    let started_json: serde_json::Value = serde_json::from_slice(
        &to_bytes(started.into_body(),16384).await.unwrap()
    ).unwrap();
    let upload_id = started_json["upload"]["upload_id"].as_str().unwrap().to_owned();
    assert_eq!(started_json["upload"]["owner_id"],"alice");

    let pending = saved_sftp_request("/api/ssh/sftp/chunk/status",serde_json::json!({
        "upload_id":upload_id
    })).await.unwrap();
    assert_eq!(pending.status(),StatusCode::OK);
    let listing = saved_sftp_request("/api/ssh/sftp/chunk/list",serde_json::json!({}))
        .await.unwrap();
    assert_eq!(listing.status(),StatusCode::OK);
    let listed: serde_json::Value = serde_json::from_slice(
        &to_bytes(listing.into_body(),16384).await.unwrap()
    ).unwrap();
    assert!(listed["uploads"].as_array().unwrap().iter()
        .any(|item| item["upload_id"] == upload_id));

    let written = saved_sftp_request("/api/ssh/sftp/chunk/write",serde_json::json!({
        "upload_id":upload_id,"offset":0,
        "data_base64":base64::engine::general_purpose::STANDARD.encode(chunk_bytes),
        "sha256":chunk_digest
    })).await.unwrap();
    assert_eq!(written.status(),StatusCode::OK);
    let finished = saved_sftp_request("/api/ssh/sftp/chunk/finish",serde_json::json!({
        "upload_id":upload_id
    })).await.unwrap();
    assert_eq!(finished.status(),StatusCode::OK);

    // Explicitly abort an uncommitted stage using only the vault reference.
    let interrupted = saved_sftp_request("/api/ssh/sftp/chunk/start",serde_json::json!({
        "path":format!("vault-abort-{}.txt",uuid::Uuid::new_v4()),
        "total_bytes":1,"sha256":format!("{:x}",sha2::Sha256::digest(b"q"))
    })).await.unwrap();
    assert_eq!(interrupted.status(),StatusCode::OK);
    let partial: serde_json::Value = serde_json::from_slice(
        &to_bytes(interrupted.into_body(),16384).await.unwrap()
    ).unwrap();
    let abort_id = partial["upload"]["upload_id"].as_str().unwrap().to_owned();
    let aborted = saved_sftp_request("/api/ssh/sftp/chunk/abort",serde_json::json!({
        "upload_id":abort_id
    })).await.unwrap();
    assert_eq!(aborted.status(),StatusCode::OK);

    let saved_delete_bob = rbac_api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/ssh/credentials/{credential_id}"))
        .header("x-access-key","C".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(saved_delete_bob.status(), StatusCode::NOT_FOUND);
    let saved_delete_alice = rbac_api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/ssh/credentials/{credential_id}"))
        .header("x-access-key","B".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(saved_delete_alice.status(), StatusCode::OK);

    let rbac_session = format!("ssh-owner-{}", uuid::Uuid::new_v4().simple());
    let created = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sessions")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "session_id":rbac_session, "host":"127.0.0.1", "port":23222,
            "username":"winktermtest", "password":password.clone(),
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let json: serde_json::Value = serde_json::from_slice(
        &to_bytes(created.into_body(), 16 * 1024).await.unwrap()
    ).unwrap();
    let rbac_cid = json["connection_id"].as_str().unwrap().to_owned();

    let bob_list = rbac_api.clone().oneshot(Request::builder()
        .uri("/api/sessions").header("x-access-key","C".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    let bob_data = to_bytes(bob_list.into_body(), 16 * 1024).await.unwrap();
    assert!(!String::from_utf8_lossy(&bob_data).contains(&rbac_session));
    let alice_list = rbac_api.clone().oneshot(Request::builder()
        .uri("/api/sessions").header("x-access-key","B".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    let alice_data = to_bytes(alice_list.into_body(), 16 * 1024).await.unwrap();
    assert!(String::from_utf8_lossy(&alice_data).contains(&rbac_session));
    assert!(!String::from_utf8_lossy(&alice_data).contains(&rbac_cid));

    let bogus_ticket = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/auth/ws-ticket")
        .header("x-access-key","C".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "session_id":rbac_session, "terminal_type":"ssh",
            "connection_id":rbac_cid,
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(bogus_ticket.status(), StatusCode::NOT_FOUND);
    let foreign_close = rbac_api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/sessions/{rbac_session}"))
        .header("x-access-key","C".repeat(40))
        .header("x-ssh-connection-id",rbac_cid.clone())
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(foreign_close.status(), StatusCode::NOT_FOUND);

    let owner_ticket = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/auth/ws-ticket")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "session_id":rbac_session, "terminal_type":"ssh",
            "connection_id":rbac_cid,
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(owner_ticket.status(), StatusCode::OK);
    let owner_close = rbac_api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/sessions/{rbac_session}"))
        .header("x-access-key","B".repeat(40))
        .header("x-ssh-connection-id",rbac_cid)
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(owner_close.status(), StatusCode::OK);

    // Same remote SSH username and password for TWO WinkTerm accounts:
    // the transfer owner is the authenticated WEB principal, not SSH user.
    let transfer_bytes = b"rbac-scoped-resumable-upload";
    use sha2::Digest as _;
    use base64::Engine as _;
    let upload_hash = format!("{:x}", sha2::Sha256::digest(transfer_bytes));
    let transfer_path = format!("rbac-test-{}.txt", uuid::Uuid::new_v4());
    let created_upload = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/start")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "host":"127.0.0.1", "port":23222, "username":"winktermtest",
            "password":password.clone(), "path":transfer_path,
            "total_bytes":transfer_bytes.len(), "sha256":upload_hash,
            "owner_id":"bob"
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(created_upload.status(), StatusCode::OK);
    let data: serde_json::Value = serde_json::from_slice(
        &to_bytes(created_upload.into_body(), 65536).await.unwrap()
    ).unwrap();
    let upload_id = data["upload"]["upload_id"].as_str().unwrap().to_owned();
    assert_eq!(data["upload"]["owner_id"], "alice",
        "request owner_id is untrusted and must be ignored");

    let remote_status = serde_json::json!({
        "host":"127.0.0.1", "port":23222, "username":"winktermtest",
        "password":password.clone(), "upload_id":upload_id
    }).to_string();
    let foreign_status = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/status")
        .header("x-access-key","C".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(remote_status.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(foreign_status.status(), StatusCode::CONFLICT);
    let foreign_abort = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/abort")
        .header("x-access-key","C".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(remote_status.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(foreign_abort.status(), StatusCode::CONFLICT);
    let foreign_list = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/list")
        .header("x-access-key","C".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "host":"127.0.0.1", "port":23222, "username":"winktermtest",
            "password":password.clone(),
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(foreign_list.status(), StatusCode::OK);
    let bob_data: serde_json::Value = serde_json::from_slice(
        &to_bytes(foreign_list.into_body(), 65536).await.unwrap()
    ).unwrap();
    assert_eq!(bob_data["uploads"].as_array().unwrap().len(), 0);

    let chunk_body = serde_json::json!({
        "host":"127.0.0.1", "port":23222, "username":"winktermtest",
        "password":password.clone(), "upload_id":upload_id, "offset":0,
        "data_base64":base64::engine::general_purpose::STANDARD.encode(transfer_bytes),
        "sha256":upload_hash,
    }).to_string();
    let foreign_write = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/write")
        .header("x-access-key","C".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(chunk_body.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(foreign_write.status(), StatusCode::CONFLICT);
    let owner_write = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/write")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(chunk_body)).unwrap()
    ).await.unwrap();
    assert_eq!(owner_write.status(), StatusCode::OK);
    let foreign_finish = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/finish")
        .header("x-access-key","C".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(remote_status.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(foreign_finish.status(), StatusCode::CONFLICT);
    let owner_finish = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/finish")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(remote_status)).unwrap()
    ).await.unwrap();
    assert_eq!(owner_finish.status(), StatusCode::OK);

    // Real shell resources must be reclaimed when the issuing API token
    // rotates. Two web identities deliberately use the same SSH account.
    // Alice's PTY should stop; Bob's must remain available.
    let owned_session = format!("ssh-revoke-{}", uuid::Uuid::new_v4().simple());
    let other_session = format!("ssh-survive-{}", uuid::Uuid::new_v4().simple());
    let mut connection_ids = Vec::new();
    for (owner_key, sid) in [("B".repeat(40), owned_session.clone()),
                              ("C".repeat(40), other_session.clone())] {
        let created = rbac_api.clone().oneshot(Request::builder()
            .method("POST").uri("/api/ssh/sessions")
            .header("x-access-key",owner_key)
            .header("content-type","application/json")
            .body(Body::from(serde_json::json!({
                "session_id":sid, "host":"127.0.0.1", "port":23222,
                "username":"winktermtest", "password":password.clone()
            }).to_string())).unwrap()
        ).await.unwrap();
        assert_eq!(created.status(), StatusCode::CREATED);
        let result: serde_json::Value = serde_json::from_slice(
            &to_bytes(created.into_body(), 8192).await.unwrap()
        ).unwrap();
        connection_ids.push(result["connection_id"].as_str().unwrap().to_owned());
    }

    // Leave a legitimate owner-bound staged upload unfinished. Token
    // rotation must deny the old key while preserving the checkpoint so
    // the owner can resume using the new authorized key.
    let suspended_bytes = b"safe upload after winkterm API token rotation";
    let suspended_hash = format!("{:x}", sha2::Sha256::digest(suspended_bytes));
    let suspended_path = format!("revoked-sftp-{}.bin", uuid::Uuid::new_v4());
    let suspended_started = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/start")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "host":"127.0.0.1", "port":23222,
            "username":"winktermtest", "password":password.clone(),
            "path":suspended_path, "total_bytes":suspended_bytes.len(),
            "sha256":suspended_hash,
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(suspended_started.status(), StatusCode::OK);
    let suspended_json: serde_json::Value = serde_json::from_slice(
        &to_bytes(suspended_started.into_body(), 8192).await.unwrap()
    ).unwrap();
    let suspended_id = suspended_json["upload"]["upload_id"].as_str().unwrap().to_owned();
    let suspended_write = serde_json::json!({
        "host":"127.0.0.1", "port":23222,
        "username":"winktermtest", "password":password.clone(),
        "upload_id":suspended_id, "offset":0,
        "data_base64":base64::engine::general_purpose::STANDARD.encode(suspended_bytes),
        "sha256":suspended_hash,
    }).to_string();

    // Token rotation must affect the real SFTP HTTP entrypoint immediately,
    // without requiring an API restart or changing the SSH account.
    let rotate = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/rotate")
        .header("x-access-key","A".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(rotate.status(), StatusCode::OK);
    let rotated: serde_json::Value = serde_json::from_slice(
        &to_bytes(rotate.into_body(), 8192).await.unwrap()
    ).unwrap();
    let new_token = rotated["token"].as_str().unwrap().to_owned();
    assert_eq!(rotated["ssh_sessions_closed"], 1);
    assert_eq!(rotated["cleanup_complete"], true);
    let revoked_ticket = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/auth/ws-ticket")
        .header("x-access-key",new_token.clone())
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "session_id":owned_session, "terminal_type":"ssh",
            "connection_id":connection_ids[0]
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(revoked_ticket.status(), StatusCode::NOT_FOUND);
    let other_ticket = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/auth/ws-ticket")
        .header("x-access-key","C".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "session_id":other_session, "terminal_type":"ssh",
            "connection_id":connection_ids[1]
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(other_ticket.status(), StatusCode::OK);
    let other_close = rbac_api.clone().oneshot(Request::builder()
        .method("DELETE").uri(format!("/api/sessions/{other_session}"))
        .header("x-access-key","C".repeat(40))
        .header("x-ssh-connection-id",connection_ids[1].clone())
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(other_close.status(), StatusCode::OK);
    let list_body = serde_json::json!({
        "host":"127.0.0.1", "port":23222,
        "username":"winktermtest", "password":password.clone(),
        "path":".",
    }).to_string();
    let old_login = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/list")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(list_body.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(old_login.status(), StatusCode::UNAUTHORIZED);
    let old_write = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/write")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(suspended_write.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(old_write.status(), StatusCode::UNAUTHORIZED);
    let resumed_write = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/write")
        .header("x-access-key",new_token.clone())
        .header("content-type","application/json")
        .body(Body::from(suspended_write)).unwrap()
    ).await.unwrap();
    assert_eq!(resumed_write.status(), StatusCode::OK);
    let resumed_finish = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/finish")
        .header("x-access-key",new_token.clone())
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "host":"127.0.0.1", "port":23222,
            "username":"winktermtest", "password":password.clone(),
            "upload_id":suspended_id
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(resumed_finish.status(), StatusCode::OK);
    let refreshed = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/list")
        .header("x-access-key",new_token.clone())
        .header("content-type","application/json")
        .body(Body::from(list_body.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(refreshed.status(), StatusCode::OK);
    // A revoked account must not be able to remove its own remote stage;
    // a current admin with valid SSH credentials must be able to clean it.
    let cleanup_start = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/start")
        .header("x-access-key",new_token.clone())
        .header("content-type","application/json")
        .body(Body::from(serde_json::json!({
            "host":"127.0.0.1", "port":23222,
            "username":"winktermtest", "password":password.clone(),
            "path":format!("cleanup-{}.txt",uuid::Uuid::new_v4()),
            "total_bytes":1, "sha256":format!("{:x}", sha2::Sha256::digest(b"z")),
        }).to_string())).unwrap()
    ).await.unwrap();
    assert_eq!(cleanup_start.status(), StatusCode::OK);
    let pending: serde_json::Value = serde_json::from_slice(
        &to_bytes(cleanup_start.into_body(), 8192).await.unwrap()
    ).unwrap();
    let pending_id = pending["upload"]["upload_id"].as_str().unwrap().to_owned();
    let revocation = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/admin/accounts/alice/revoke")
        .header("x-access-key","A".repeat(40))
        .body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(revocation.status(), StatusCode::OK);
    let disabled = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/list")
        .header("x-access-key",new_token)
        .header("content-type","application/json")
        .body(Body::from(list_body)).unwrap()
    ).await.unwrap();
    assert_eq!(disabled.status(), StatusCode::UNAUTHORIZED);
    let abort_body = serde_json::json!({
        "host":"127.0.0.1", "port":23222,
        "username":"winktermtest", "password":password.clone(),
        "upload_id":pending_id,
    }).to_string();
    let revoked_abort = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/abort")
        .header("x-access-key","B".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(abort_body.clone())).unwrap()
    ).await.unwrap();
    assert_eq!(revoked_abort.status(), StatusCode::UNAUTHORIZED);
    let admin_abort = rbac_api.clone().oneshot(Request::builder()
        .method("POST").uri("/api/ssh/sftp/chunk/abort")
        .header("x-access-key","A".repeat(40))
        .header("content-type","application/json")
        .body(Body::from(abort_body)).unwrap()
    ).await.unwrap();
    assert_eq!(admin_abort.status(), StatusCode::OK);

    // Deterministically simulate revocation after one 16 KiB part of a
    // 32 KiB chunk has been sent over real OpenSSH. A canceled request
    // must not advance SQLite acknowledgement or finalize the target;
    // authorized cleanup removes the possibly partial staging file.
    let cancel_store = store.clone();
    let cancel_password = password.clone();
    let cancel_target = target.clone();
    tokio::task::spawn_blocking(move || {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let registry = UploadRegistry::default();
        let bytes = vec![0x71; 32 * 1024];
        let digest = format!("{:x}", sha2::Sha256::digest(&bytes));
        let path = format!("interrupted-{}.txt", uuid::Uuid::new_v4());
        let status = registry.start_owned_checked(
            cancel_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new(cancel_password.clone())),
            path, bytes.len() as u64, digest.clone(), &cancel_store,
            "alice", &|| Ok(()),
        ).unwrap();
        let counter = AtomicUsize::new(0);
        let gate = || -> anyhow::Result<()> {
            // first check = before connect; second = after SSH auth;
            // third = before first 16 KiB; fourth = before second 16 KiB.
            let count = counter.fetch_add(1, Ordering::SeqCst);
            if count >= 3 { anyhow::bail!("simulated account revocation") }
            Ok(())
        };
        let canceled = registry.write_as_checked(
            &status.upload_id, cancel_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new(cancel_password.clone())),
            0, &base64::engine::general_purpose::STANDARD.encode(&bytes),
            &digest, &cancel_store, UploadActor { id: "alice", is_admin: false },
            &gate,
        );
        assert!(canceled.is_err());
        assert!(counter.load(Ordering::SeqCst) >= 4);
        let checkpoint = registry.status_as(
            &status.upload_id, &cancel_target, "winktermtest",
            UploadActor { id: "alice", is_admin: false },
        ).unwrap();
        assert_eq!(checkpoint.offset, 0, "A partially written chunk must never be acknowledged");
        assert!(registry.abort_as_checked(
            &status.upload_id, cancel_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new(cancel_password)),
            &cancel_store, UploadActor { id: "root", is_admin: true },
            &|| Ok(()),
        ).unwrap());
        assert!(registry.status_as(
            &status.upload_id, &cancel_target, "winktermtest",
            UploadActor { id: "root", is_admin: true },
        ).is_err());
    }).await.unwrap();

    let verify_store = store.clone();
    let verify_target = target.clone();
    let sftp_password = Zeroizing::new(password.clone());
    tokio::task::spawn_blocking(move || {
        let ssh = VerifiedSshSession::connect(verify_target, &verify_store).unwrap();
        ssh.authenticate_password("winktermtest", &sftp_password).unwrap();
        ssh.open_sftp().unwrap().stat(Path::new("/home/winktermtest")).unwrap();
    }).await.unwrap();

    // Authenticate using a disposable PEM kept only in process memory.
    let private_path = env::var("WINKTERM_SSH_E2E_CLIENT_KEY").expect("CI client key fixture missing");
    let private_pem = std::fs::read_to_string(private_path).unwrap();
    let key_target = target.clone();
    let key_store = store.clone();
    tokio::task::spawn_blocking(move || {
        let ssh = VerifiedSshSession::connect(key_target, &key_store).unwrap();
        let key = SshCredential::PrivateKey {
            pem: Zeroizing::new(private_pem), passphrase: None,
        };
        ssh.authenticate("winktermtest", &key).unwrap();
        ssh.open_sftp().unwrap().stat(Path::new("/home/winktermtest")).unwrap();
    }).await.unwrap();

    // Bounded listing must stay in the authenticated account's home and
    // reject a symlink that points outside that home.
    let list_store = store.clone();
    let list_target = target.clone();
    let list_pass = Zeroizing::new(password.clone());
    tokio::task::spawn_blocking(move || {
        let listing = winkterm_rust::sftp::list_directory(
            list_target.clone(), "winktermtest".into(),
            SshCredential::Password(list_pass), ".".into(), &list_store,
        ).unwrap();
        assert!(listing.entries.iter().any(|entry| entry.name == "ci-test-file.txt"));
        assert!(winkterm_rust::sftp::list_directory(
            list_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            "real-folder".into(), &list_store,
        ).is_ok());
        assert!(winkterm_rust::sftp::list_directory(
            list_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            "internal-dir-link".into(), &list_store,
        ).is_err());
        let escaped = winkterm_rust::sftp::list_directory(
            list_target, "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            "escape-external".into(), &list_store,
        );
        assert!(escaped.is_err(), "SFTP symlink escaped the account's home");
    }).await.unwrap();


    // End-to-end bounded download and upload, with duplicate-file refusal.
    let transfer_target = target.clone();
    let transfer_store = store.clone();
    tokio::task::spawn_blocking(move || {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use sha2::{Digest, Sha256};
        let received = winkterm_rust::sftp::download_file(
            transfer_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            "ci-test-file.txt".into(), &transfer_store,
        ).unwrap();
        assert_eq!(STANDARD.decode(&received.data_base64).unwrap(), b"hello from CI\n");
        let password = || SshCredential::Password(Zeroizing::new("winkterm-ci-password".into()));
        assert!(winkterm_rust::sftp::download_file(
            transfer_target.clone(), "winktermtest".into(), password(),
            "internal-file-link".into(), &transfer_store,
        ).is_err());
        assert!(winkterm_rust::sftp::download_range(
            transfer_target.clone(), "winktermtest".into(), password(),
            "internal-file-link".into(), 0, None, None, &transfer_store,
        ).is_err());
        let bytes = b"Rust SFTP upload test\n";
        let checksum = format!("{:x}", Sha256::digest(bytes));
        assert!(winkterm_rust::sftp::upload_file(
            transfer_target.clone(), "winktermtest".into(), password(),
            "internal-dir-link/blocked.txt".into(), STANDARD.encode(bytes), checksum.clone(), &transfer_store,
        ).is_err());
        assert!(UploadRegistry::default().start(
            transfer_target.clone(), "winktermtest".into(), password(),
            "internal-dir-link/blocked-chunk.txt".into(), bytes.len() as u64, checksum.clone(), &transfer_store,
        ).is_err());
        let remote_name = format!("ci-upload-{}.txt", uuid::Uuid::new_v4());
        let send = || winkterm_rust::sftp::upload_file(
            transfer_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            remote_name.clone(), STANDARD.encode(bytes), checksum.clone(), &transfer_store,
        );
        assert!(send().is_ok(), "First exclusive upload failed");
        assert!(send().is_err(), "Existing file was overwritten");
        let downloaded = winkterm_rust::sftp::download_file(
            transfer_target.clone(), "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            remote_name, &transfer_store,
        ).unwrap();
        assert_eq!(STANDARD.decode(&downloaded.data_base64).unwrap(), bytes);
        assert_eq!(downloaded.sha256, checksum);
        assert!(winkterm_rust::sftp::download_file(
            transfer_target, "winktermtest".into(),
            SshCredential::Password(Zeroizing::new("winkterm-ci-password".into())),
            "escape-external/passwd".into(), &transfer_store,
        ).is_err());
    }).await.unwrap();

    // Resume a multi-MiB transfer over several independently authenticated
    // SSH requests. The registry retains offsets, not passwords/private keys.
    let chunk_target = target.clone();
    let chunk_store = store.clone();
    tokio::task::spawn_blocking(move || {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use sha2::{Digest, Sha256};
        use std::io::Read;
        use winkterm_rust::sftp_chunk::{UploadRegistry, MAX_CHUNK_BYTES};

        let registry = UploadRegistry::default();
        let bytes: Vec<u8> = (0..(1024 * 1024 + 12345)).map(|index| (index % 251) as u8).collect();
        let checksum = format!("{:x}", Sha256::digest(&bytes));
        let filename = format!("large-upload-{}.bin", uuid::Uuid::new_v4());
        let password = || SshCredential::Password(Zeroizing::new("winkterm-ci-password".to_owned()));
        let started = registry.start(
            chunk_target.clone(), "winktermtest".to_owned(), password(),
            filename.clone(), bytes.len() as u64, checksum.clone(), &chunk_store,
        ).unwrap();
        assert_eq!(started.offset, 0);
        let stage_name = format!(".winkterm-upload-{}.part", started.upload_id);
        let listing = winkterm_rust::sftp::list_directory(
            chunk_target.clone(), "winktermtest".into(), password(), ".".into(), &chunk_store,
        ).unwrap();
        assert!(!listing.entries.iter().any(|entry| entry.name == stage_name));
        assert!(winkterm_rust::sftp::download_file(
            chunk_target.clone(), "winktermtest".into(), password(), stage_name.clone(), &chunk_store,
        ).is_err());
        assert!(winkterm_rust::sftp::download_range(
            chunk_target.clone(), "winktermtest".into(), password(), stage_name.clone(),
            0, None, None, &chunk_store,
        ).is_err());
        let reserved = format!(".WINKTERM-UPLOAD-{}.part", uuid::Uuid::new_v4());
        assert!(winkterm_rust::sftp::upload_file(
            chunk_target.clone(), "winktermtest".into(), password(), reserved.clone(),
            STANDARD.encode(&bytes[..16]), format!("{:x}", Sha256::digest(&bytes[..16])), &chunk_store,
        ).is_err());
        assert!(registry.start(
            chunk_target.clone(), "winktermtest".into(), password(), reserved,
            bytes.len() as u64, checksum.clone(), &chunk_store,
        ).is_err());
        assert!(registry.status(
            &started.upload_id, &chunk_target, "unknown-user",
        ).is_err());

        let mut offset = 0usize;
        let mut index = 0;
        while offset < bytes.len() {
            let end = (offset + MAX_CHUNK_BYTES).min(bytes.len());
            let chunk = &bytes[offset..end];
            let part_digest = format!("{:x}", Sha256::digest(chunk));
            let encoded = STANDARD.encode(chunk);
            let status = registry.write(
                &started.upload_id, chunk_target.clone(), "winktermtest".into(), password(),
                offset as u64, &encoded, &part_digest, &chunk_store,
            ).unwrap();
            assert_eq!(status.offset as usize, end);
            if index == 1 {
                // Simulate the HTTP response being lost: replaying accepted
                // bytes must not corrupt or duplicate the remote stage.
                let retry = registry.write(
                    &started.upload_id, chunk_target.clone(), "winktermtest".into(), password(),
                    offset as u64, &encoded, &part_digest, &chunk_store,
                ).unwrap();
                assert_eq!(retry.offset as usize, end);
                assert_eq!(registry.status(
                    &started.upload_id, &chunk_target, "winktermtest",
                ).unwrap().offset as usize, end);
            }
            offset = end;
            index += 1;
        }
        let done = registry.finish(
            &started.upload_id, chunk_target.clone(), "winktermtest".into(), password(),
            &chunk_store,
        ).unwrap();
        assert_eq!(done.offset as usize, bytes.len());
        assert!(registry.status(
            &started.upload_id, &chunk_target, "winktermtest",
        ).is_err());

        // Read more than the legacy 1 MiB API permits, via a direct SFTP
        // handle in this integration fixture. Verify the full SHA-256.
        let ssh = VerifiedSshSession::connect(chunk_target.clone(), &chunk_store).unwrap();
        ssh.authenticate_password("winktermtest", "winkterm-ci-password").unwrap();
        let sftp = ssh.open_sftp().unwrap();
        let mut file = sftp.open(Path::new(&format!("/home/winktermtest/{filename}"))).unwrap();
        let mut downloaded = Vec::new();
        file.read_to_end(&mut downloaded).unwrap();
        assert_eq!(downloaded, bytes);
        assert_eq!(format!("{:x}", Sha256::digest(&downloaded)), checksum);
        let mut assembled = Vec::new();
        let mut position = 0u64;
        let mut known_modified: Option<u64> = None;
        while position < downloaded.len() as u64 {
            let range = winkterm_rust::sftp::download_range(
                chunk_target.clone(), "winktermtest".into(),
                password(), filename.clone(), position,
                Some(downloaded.len() as u64), known_modified, &chunk_store,
            ).unwrap();
            known_modified = range.modified;
            let part = STANDARD.decode(range.data_base64).unwrap();
            assert_eq!(part.len(), range.length);
            assert_eq!(format!("{:x}", Sha256::digest(&part)), range.sha256);
            assembled.extend(part);
            position += range.length as u64;
        }
        assert_eq!(assembled, downloaded);

        assert!(registry.start(
            chunk_target.clone(), "winktermtest".into(), password(),
            filename, bytes.len() as u64, checksum, &chunk_store,
        ).is_err(), "Existing target file must not be replaced");

        // Security regression: the destination appears AFTER staging.
        // No-OVERWRITE rename must refuse to destroy a newly created file.
        let race_name = format!("no-overwrite-{}.bin", uuid::Uuid::new_v4());
        let race_bytes = b"new staged content";
        let race_hash = format!("{:x}", Sha256::digest(race_bytes));
        let race = registry.start(
            chunk_target.clone(), "winktermtest".into(), password(),
            race_name.clone(), race_bytes.len() as u64, race_hash.clone(), &chunk_store,
        ).unwrap();
        let accepted = registry.write(
            &race.upload_id, chunk_target.clone(), "winktermtest".into(), password(),
            0, &STANDARD.encode(race_bytes), &race_hash, &chunk_store,
        ).unwrap();
        assert_eq!(accepted.offset as usize, race_bytes.len());
        let race_path = format!("/home/winktermtest/{race_name}");
        let mut original = sftp.open_mode(
            Path::new(&race_path),
            ssh2::OpenFlags::WRITE | ssh2::OpenFlags::EXCLUSIVE,
            0o600,
            ssh2::OpenType::File,
        ).unwrap();
        use std::io::Write;
        original.write_all(b"do not replace this").unwrap();
        original.flush().unwrap();
        drop(original);

        assert!(registry.finish(
            &race.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), &chunk_store
        ).is_err(), "SFTP commit replaced a file created during upload");
        let mut check = sftp.open(Path::new(&race_path)).unwrap();
        let mut preserved = Vec::new();
        check.read_to_end(&mut preserved).unwrap();
        assert_eq!(preserved, b"do not replace this");
        assert!(registry.abort(
            &race.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), &chunk_store,
        ).unwrap());

        // Restart the Rust registry against the exact same SQLite database.
        // Checkpoints contain only transfer metadata; SSH credentials are
        // provided again for every post-restart network operation.
        let dbfile = std::env::temp_dir().join(
            format!("winkterm-sftp-restart-{}.sqlite3", uuid::Uuid::new_v4())
        );
        let db_before = std::sync::Arc::new(Store::open(&dbfile).unwrap());
        let durable = UploadRegistry::persistent(db_before.clone()).unwrap();
        let durable_name = format!("durable-upload-{}.bin", uuid::Uuid::new_v4());
        let durable_payload: Vec<u8> = (0..(MAX_CHUNK_BYTES + 1234))
            .map(|i| (i % 193) as u8).collect();
        let full_digest = format!("{:x}", Sha256::digest(&durable_payload));
        let started = durable.start(
            chunk_target.clone(), "winktermtest".into(), password(),
            durable_name.clone(), durable_payload.len() as u64,
            full_digest.clone(), &chunk_store,
        ).unwrap();
        let first_chunk = &durable_payload[..MAX_CHUNK_BYTES];
        let first_digest = format!("{:x}", Sha256::digest(first_chunk));
        durable.write(
            &started.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), 0, &STANDARD.encode(first_chunk), &first_digest,
            &chunk_store,
        ).unwrap();
        assert_eq!(db_before.list_upload_checkpoints().unwrap().len(), 1);
        assert_eq!(db_before.list_upload_checkpoints().unwrap()[0].offset, MAX_CHUNK_BYTES as u64);
        drop(durable);
        drop(db_before);

        let db_after = std::sync::Arc::new(Store::open(&dbfile).unwrap());
        let resumed = UploadRegistry::persistent(db_after.clone()).unwrap();
        assert_eq!(resumed.status(
            &started.upload_id, &chunk_target, "winktermtest",
        ).unwrap().offset, MAX_CHUNK_BYTES as u64);
        let available = resumed.list_for(&chunk_target, "winktermtest").unwrap();
        assert_eq!(available.len(), 1);
        assert_eq!(available[0].expected_sha256, full_digest);
        assert!(resumed.list_for(&chunk_target, "some-other-user").unwrap().is_empty());
        let tail = &durable_payload[MAX_CHUNK_BYTES..];
        let tail_digest = format!("{:x}", Sha256::digest(tail));
        resumed.write(
            &started.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), MAX_CHUNK_BYTES as u64, &STANDARD.encode(tail),
            &tail_digest, &chunk_store,
        ).unwrap();
        resumed.finish(
            &started.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), &chunk_store,
        ).unwrap();
        assert!(db_after.list_upload_checkpoints().unwrap().is_empty());
        let ssh = VerifiedSshSession::connect(chunk_target.clone(), &chunk_store).unwrap();
        ssh.authenticate_password("winktermtest", "winkterm-ci-password").unwrap();
        let remote = ssh.open_sftp().unwrap();
        let mut verified = Vec::new();
        remote.open(Path::new(&format!("/home/winktermtest/{durable_name}")))
            .unwrap().read_to_end(&mut verified).unwrap();
        assert_eq!(verified, durable_payload);

        // Crash window: the remote stage contains a complete block, but
        // SQLite still has offset=0. After restarting the registry, replay
        // must compare the exact remote bytes, then persist the offset.
        let crash_bytes = b"this whole chunk landed before SQLite acknowledged it";
        let crash_sha = format!("{:x}", Sha256::digest(crash_bytes));
        let crash_name = format!("crash-offset-{}.txt", uuid::Uuid::new_v4());
        let crash = resumed.start(
            chunk_target.clone(), "winktermtest".into(), password(),
            crash_name.clone(), crash_bytes.len() as u64, crash_sha.clone(), &chunk_store,
        ).unwrap();
        let stage_path = format!("/home/winktermtest/.winkterm-upload-{}.part", crash.upload_id);
        {
            use std::io::Write;
            let mut remote_writer = remote.open_mode(
                Path::new(&stage_path), ssh2::OpenFlags::WRITE, 0o600, ssh2::OpenType::File,
            ).unwrap();
            remote_writer.write_all(crash_bytes).unwrap();
            remote_writer.flush().unwrap();
        }
        assert_eq!(db_after.list_upload_checkpoints().unwrap()[0].offset, 0);
        drop(resumed);
        drop(db_after);

        let db_restarted = std::sync::Arc::new(Store::open(&dbfile).unwrap());
        let registry_after_crash = UploadRegistry::persistent(db_restarted.clone()).unwrap();
        assert_eq!(registry_after_crash.status(
            &crash.upload_id, &chunk_target, "winktermtest",
        ).unwrap().offset, 0);
        let retried = registry_after_crash.write(
            &crash.upload_id, chunk_target.clone(), "winktermtest".into(), password(),
            0, &STANDARD.encode(crash_bytes), &crash_sha, &chunk_store,
        ).unwrap();
        assert_eq!(retried.offset, crash_bytes.len() as u64);
        assert_eq!(db_restarted.list_upload_checkpoints().unwrap()[0].offset,
            crash_bytes.len() as u64);
        registry_after_crash.finish(
            &crash.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), &chunk_store,
        ).unwrap();
        assert!(db_restarted.list_upload_checkpoints().unwrap().is_empty());

        // A *partial* remote write is not equivalent to an acknowledged
        // chunk. The next retry must fail closed and explicit abort must
        // remove its stage (not the final destination).
        let partial_name = format!("partial-offset-{}.txt", uuid::Uuid::new_v4());
        let partial = registry_after_crash.start(
            chunk_target.clone(), "winktermtest".into(), password(),
            partial_name.clone(), crash_bytes.len() as u64, crash_sha.clone(), &chunk_store,
        ).unwrap();
        let partial_stage = format!("/home/winktermtest/.winkterm-upload-{}.part", partial.upload_id);
        {
            use std::io::Write;
            let mut remote_writer = remote.open_mode(
                Path::new(&partial_stage), ssh2::OpenFlags::WRITE, 0o600, ssh2::OpenType::File,
            ).unwrap();
            remote_writer.write_all(&crash_bytes[..5]).unwrap();
            remote_writer.flush().unwrap();
        }
        assert!(registry_after_crash.write(
            &partial.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), 0, &STANDARD.encode(crash_bytes), &crash_sha, &chunk_store
        ).is_err(), "Partially-written data must never be silently adopted");
        assert!(registry_after_crash.abort(
            &partial.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), &chunk_store
        ).unwrap());
        assert!(db_restarted.list_upload_checkpoints().unwrap().is_empty());
        drop(registry_after_crash);
        drop(db_restarted);
        let _ = std::fs::remove_file(&dbfile);
        let _ = std::fs::remove_file(dbfile.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(dbfile.with_extension("sqlite3-shm"));

        // An unfinished session can be explicitly aborted; temporary file
        // must disappear without ever exposing a final filename.
        let cancel_name = format!("cancel-upload-{}.bin", uuid::Uuid::new_v4());
        let cancel = registry.start(
            chunk_target.clone(), "winktermtest".into(), password(),
            cancel_name.clone(), 10, "0".repeat(64), &chunk_store,
        ).unwrap();
        assert!(registry.abort(
            &cancel.upload_id, chunk_target.clone(), "winktermtest".into(), password(), &chunk_store
        ).unwrap());
        assert!(sftp.lstat(Path::new(&format!("/home/winktermtest/{cancel_name}"))).is_err());

        // Recover from remote staging deletion without leaking a permanent
        // SQLite checkpoint or permitting deletion of arbitrary remote files.
        let vanished_name = format!("already-removed-{}.bin", uuid::Uuid::new_v4());
        let vanished = registry.start(
            chunk_target.clone(), "winktermtest".into(), password(),
            vanished_name, 12, "0".repeat(64), &chunk_store,
        ).unwrap();
        let stage_path = format!("/home/winktermtest/.winkterm-upload-{}.part", vanished.upload_id);
        sftp.unlink(Path::new(&stage_path)).unwrap();
        assert!(registry.abort(
            &vanished.upload_id, chunk_target.clone(), "winktermtest".into(),
            password(), &chunk_store
        ).unwrap());
        assert!(registry.status(
            &vanished.upload_id, &chunk_target, "winktermtest"
        ).is_err());
    }).await.unwrap();

    let worker = tokio::task::spawn_blocking(move || {
        RemoteTerminal::connect(
            target,
            "winktermtest".to_owned(),
            Zeroizing::new(password),
            "ci-connection".to_owned(),
            80, 24, store,
        )
    }).await.unwrap().unwrap();

    assert!(worker.is_alive());
    let mut events = worker.subscribe();
    worker.resize(100, 32).unwrap();
    worker.write(b"printf '%s\\n' $((6*7))\r").unwrap();

    let output = tokio::time::timeout(Duration::from_secs(15), async {
        let mut text = String::new();
        loop {
            let bytes = events.recv().await.expect("SSH actor output closed");
            text.push_str(&String::from_utf8_lossy(&bytes));
            if text.contains("42") {
                break text;
            }
            assert!(text.len() < 20000, "SSH output unbounded in test");
        }
    }).await.expect("Remote shell did not return expected output");
    assert!(output.contains("42"));

    worker.stop();
    tokio::time::timeout(Duration::from_secs(4), async {
        while worker.is_alive() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("SSH actor failed to stop");
}


#[test]
fn verified_independent_ssh_exec_is_bounded() {
    if env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") {
        return;
    }
    use winkterm_rust::ai_approval::CommandProposal;
    use std::time::Instant;

    let target = SshTarget { host: "127.0.0.1".into(), port: 23222 };
    let password = Zeroizing::new(env::var("WINKTERM_SSH_E2E_PASSWORD").unwrap());
    let store = Store::in_memory().unwrap();
    let observed = probe_host(target.clone()).unwrap();
    assert_eq!(observed.fingerprint_sha256, env::var("WINKTERM_SSH_E2E_FINGERPRINT").unwrap());
    assert!(VerifiedSshSession::connect(target.clone(), &store).is_err());
    assert_eq!(store.pin_ssh_host_key(&observed).unwrap(), PinResult::Added);
    let connect = || {
        let session = VerifiedSshSession::connect(target.clone(), &store).unwrap();
        session.authenticate_password("winktermtest", &password).unwrap();
        session
    };
    let proposal = |command: &str| CommandProposal::parse(
        &serde_json::json!({"tool":"terminal_exec","command":command}).to_string()).unwrap();

    let unauthenticated = VerifiedSshSession::connect(target.clone(), &store).unwrap();
    assert!(matches!(unauthenticated.execute_independent_checked(&proposal("exit 0"), || true),
        Err("SSH authentication required")));
    assert!(matches!(connect().execute_independent_checked(&proposal("exit 0"), || false),
        Err("SSH command authorization changed or cancelled")));

    // Separate streams, no PTY and EOF on stdin, preserve nonzero status.
    let output = connect().execute_independent_checked(
        &proposal("if read line; then exit 9; fi; printf stdout; printf stderr >&2; exit 7"), || true).unwrap();
    assert_eq!(output.exit_code, Some(7));
    assert_eq!(output.stdout, b"stdout");
    assert_eq!(output.stderr, b"stderr");

    let output = connect().execute_independent_checked(&proposal("head -c 32768 /dev/zero"), || true).unwrap();
    assert_eq!(output.stdout, vec![0u8; 32768]);
    assert_eq!(output.exit_code, Some(0));
    for command in ["head -c 32769 /dev/zero", "head -c 32769 /dev/zero >&2"] {
        assert!(matches!(connect().execute_independent_checked(&proposal(command), || true),
            Err("SSH command output limit exceeded")));
    }

    // Cancellation abandons the transport, not a claim of remote kill.
    let session = connect();
    let started = Instant::now();
    let result = session.execute_independent_checked(&proposal("sleep 3"), ||
        started.elapsed() < Duration::from_millis(300));
    assert!(matches!(result, Err("SSH command authorization changed or cancelled")));
    assert!(started.elapsed() < Duration::from_secs(3));
    println!("PASS: verified standalone SSH exec, stdin EOF, separate output, limits and cancellation");
}
