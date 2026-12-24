use super::*;
#[test]
fn approved_request_bound_to_one_branch_no_pr() {
    let data: Launch=serde_json::from_value(json!({"repo":"https://github.com/example/demo","branch":"release/x","prompt":"Add tests","model":"composer-2"})).unwrap();
    assert!(data.valid());
    let payload = data.payload("bc-test");
    assert_eq!(payload["workOnCurrentBranch"], false);
    assert_eq!(payload["autoCreatePR"], false);
    assert_eq!(payload["repos"][0]["startingRef"], "release/x");
    assert_eq!(payload["model"]["id"], "composer-2");
    for repo in [
        "https://github.com.evil.test/a/b",
        "https://name@github.com/a/b",
        "https://github.com/a/%2e%2e",
        "http://github.com/a/b",
        "https://github.com/a/b?token=x",
    ] {
        assert!(!repo_ok(repo), "{repo}");
    }
    for branch in [
        "../a", "-x", "foo.lock", "foo..bar", "main@{1}", "a//b", "a/../b", "main\n",
    ] {
        assert!(!branch_ok(branch), "{branch}");
    }
}
#[test]
fn approval_consumed_once_bound_to_key_and_deadline() {
    let body = Launch {
        repo: "https://github.com/a/b".into(),
        branch: "main".into(),
        prompt: "test".into(),
        model: None,
    };
    let mut q = Pending::default();
    let now = Instant::now();
    let id = q.put(body.clone(), [1; 32], now).unwrap();
    assert!(q.take(&id, [2; 32], now).is_err());
    let id = q.put(body.clone(), [1; 32], now).unwrap();
    assert!(q.take(&id, [1; 32], now).is_ok());
    assert!(q.take(&id, [1; 32], now).is_err());
    let id = q.put(body, [1; 32], now).unwrap();
    assert!(q
        .take(&id, [1; 32], now + Duration::from_secs(121))
        .is_err());
}
#[test]
fn status_never_forwards_private_provider_payload() {
    let a = "bc-00000000-0000-0000-0000-000000000001";
    let r = "run-00000000-0000-0000-0000-000000000002";
    let raw = json!({"id":r,"agentId":a,"status":"RUNNING","durationMs":9,"result":"PRIVATE","envVars":{"TOKEN":"SECRET"},"thinking":"PRIVATE"});
    assert_eq!(
        run_view(&raw).unwrap(),
        json!({"id":r,"status":"RUNNING","durationMs":9})
    );
    assert!(!safe_id("bc-../anything", "bc-"));
}

#[tokio::test]
async fn provider_mock_launch_and_cancel_only_with_explicit_confirmation() {
    use axum::{
        extract::State,
        http::HeaderMap,
        routing::{get, post},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    let count = Arc::new(AtomicUsize::new(0));
    let jobs=Router::new().route("/v1/agents",post(|State(n):State<Arc<AtomicUsize>>,h:HeaderMap,Json(v):Json<Value>|async move{
        assert_eq!(h["authorization"],"Bearer synthetic-test-only");
        n.fetch_add(1,Ordering::SeqCst);
        assert_eq!(v["workOnCurrentBranch"],false);assert_eq!(v["autoCreatePR"],false);
        Json(json!({"agent":{"id":v["agentId"],"status":"ACTIVE"},"run":{"id":"run-00000000-0000-0000-0000-000000000002","status":"CREATING"}}))
    })).route("/v1/agents/{a}/runs/{r}/cancel",post(|Path((_a,r)):Path<(String,String)>,State(n):State<Arc<AtomicUsize>>|async move{n.fetch_add(1,Ordering::SeqCst);Json(json!({"id":r}))}))
      .route("/v1/models",get(||async{axum::response::Redirect::temporary("http://example.invalid/do-not-follow")}))
      .route("/v1/repositories",get(||async{(StatusCode::FORBIDDEN,"synthetic-test-only")}))
      .with_state(count.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(l, jobs).await.unwrap() });
    let mut c = DesktopCloud::new(Arc::new(DesktopSecrets::new(std::path::Path::new(
        "not-used-in-mock",
    ))));
    c.mock_root = Some(format!("http://{addr}/v1"));
    c.mock_key = Some("synthetic-test-only".into());
    let p=c.dispatch("preview",br#"{"repo":"https://github.com/me/demo","branch":"main","model":null,"prompt":"Document CI"}"#).await.unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 0);
    let data = json!({"ticket":p["ticket"],"acceptCostAndBranch":true}).to_string();
    assert!(c
        .dispatch(
            "launch",
            json!({"ticket":p["ticket"],"acceptCostAndBranch":false})
                .to_string()
                .as_bytes()
        )
        .await
        .is_err());
    let out = c.dispatch("launch", data.as_bytes()).await.unwrap();
    assert!(c.dispatch("launch", data.as_bytes()).await.is_err());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let mut cancel = json!({"agent":out["agent"]["id"],"run":out["run"]["id"],"confirm":false});
    assert!(c
        .dispatch("cancel", cancel.to_string().as_bytes())
        .await
        .is_err());
    cancel["confirm"] = json!(true);
    assert!(c
        .dispatch("cancel", cancel.to_string().as_bytes())
        .await
        .is_ok());
    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert_eq!(c.dispatch("models", b"{}").await.unwrap_err(), UP);
    assert_eq!(
        c.dispatch("repositories", b"{}").await.unwrap_err().1,
        "provider_denied"
    );
    server.abort();
}

#[test]
fn task_opener_has_only_one_canonical_destination() {
    let id = "bc-00000000-0000-0000-0000-000000000001";
    assert_eq!(
        task_url(id).unwrap(),
        format!("https://cursor.com/agents/{id}")
    );
    for bad in [
        "https://example.invalid",
        "bc-../../abc",
        "bc-ABCD?x",
        "file:///etc/hosts",
        "--help",
    ] {
        assert!(task_url(bad).is_err());
    }
}

#[tokio::test]
async fn cloud_routes_reject_wrong_origin_before_secret_store() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let state = AppState {
        config: Arc::new(crate::config::Config {
            bind: "127.0.0.1:6780".parse().unwrap(),
            access_key: "synthetic-32-bytes-or-more-local-test-token".into(),
            allowed_origins: vec!["http://127.0.0.1:6780".into()],
            database_path: ":memory:".into(),
            rbac_accounts: None,
        }),
        store: Arc::new(crate::storage::Store::in_memory().unwrap()),
        sessions: Default::default(),
        ssh_sessions: Default::default(),
        upload_sessions: Default::default(),
        tickets: Default::default(),
    };
    let cloud = DesktopCloud::new(Arc::new(DesktopSecrets::new(std::path::Path::new(
        "unused",
    ))));
    let res = routes()
        .layer(Extension(Arc::new(cloud)))
        .with_state(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/desktop-ai/cloud/key-status")
                .header("host", "example.invalid")
                .header("origin", "https://example.invalid")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(matches!(
        res.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ));
}
