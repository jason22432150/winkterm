use super::*;
fn home() -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("winkterm-model-fixture-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    path
}
fn draft(revision: i64, name: &str) -> ProfileWrite {
    ProfileWrite {
        revision,
        provider: "openai".into(),
        model: name.into(),
        base_url: "http://127.0.0.1:8080/v1".into(),
        default: true,
        secret_action: "remove".into(),
        api_key: None,
    }
}
#[test]
fn persistence_revision_and_credential_rebinding() {
    let root = home();
    let mut models = DesktopModels::new(&root).unwrap();
    models.secrets = Arc::new(DesktopSecrets::fixture());
    let mut spec = draft(0, "fixture");
    spec.secret_action = "replace".into();
    spec.api_key = Some("synthetic-fixture-secret".into());
    models.secrets.fail(true);
    assert!(models.write(None, &spec).is_err());
    assert_eq!(models.revision(), Some(0));
    assert!(!models.path.exists());
    models.secrets.fail(false);
    models.write(None, &spec).unwrap();
    let id = models.inventory().unwrap()["profiles"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(models.write(None, &spec).is_err());
    assert!(models.write(None, &draft(1, "fixture")).is_err());
    assert!(!fs::read_to_string(&models.path)
        .unwrap()
        .contains("synthetic-fixture-secret"));
    let (p, key) = models.selected(&id).unwrap();
    assert_eq!(key.unwrap().as_str(), "synthetic-fixture-secret");
    let old = p.credential_id.unwrap();
    let mut changed = draft(1, "changed");
    changed.secret_action = "retain".into();
    assert!(models.write(Some(id.clone()), &changed).is_err());
    models.secrets.fail(true);
    assert!(models.selected(&id).is_err());
    models.secrets.fail(false);
    changed.secret_action = "remove".into();
    models.write(Some(id.clone()), &changed).unwrap();
    assert!(models.secrets.get(&old).unwrap().is_none());
    let models = DesktopModels::new(&root).unwrap();
    assert_eq!(
        models
            .snapshot()
            .unwrap()
            .0
            .unwrap()
            .select("chat", None)
            .unwrap()
            .model,
        "changed"
    );
    models.delete(&id, 2).unwrap();
    assert!(models.snapshot().unwrap().0.is_none());
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn gate_checks_host_origin_fetch_site_and_mode() {
    let mut h = HeaderMap::new();
    let c = crate::config::Config {
        bind: "127.0.0.1:43567".parse().unwrap(),
        access_key: "f".repeat(40),
        allowed_origins: vec!["http://127.0.0.1:43567".into()],
        database_path: PathBuf::from("/fake"),
        rbac_accounts: None,
    };
    assert!(!desktop_scope(&h, &c, true));
    h.insert(header::HOST, "127.0.0.1:43567".parse().unwrap());
    assert!(desktop_scope(&h, &c, true));
    assert!(!desktop_scope(&h, &c, false));
    h.insert(header::ORIGIN, "https://invalid.invalid".parse().unwrap());
    assert!(!desktop_scope(&h, &c, true));
    h.insert(header::ORIGIN, "http://127.0.0.1:43567".parse().unwrap());
    assert!(desktop_scope(&h, &c, true));
    h.insert("sec-fetch-site", "cross-site".parse().unwrap());
    assert!(!desktop_scope(&h, &c, true));
}
#[tokio::test]
async fn actual_http_discovery_for_each_kind_and_no_redirect() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for (kind, path, body) in [
        ("openai", "/v1/models", r#"{"data":[{"id":"fixture"}]}"#),
        ("ollama", "/api/tags", r#"{"models":[{"name":"fixture"}]}"#),
        ("anthropic", "/v1/models", r#"{"data":[{"id":"fixture"}]}"#),
    ] {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut data = Vec::new();
            while !data.ends_with(b"\r\n\r\n") {
                let mut b = [0];
                s.read_exact(&mut b).await.unwrap();
                data.push(b[0]);
                assert!(data.len() < 8192)
            }
            let req = String::from_utf8(data).unwrap().to_lowercase();
            assert!(req.starts_with(&format!("get {path} ")));
            if kind == "anthropic" {
                assert!(req.contains("x-api-key: fixture-key"));
                assert!(!req.contains("authorization:"))
            }
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        });
        let p = DesktopProfile {
            id: uuid::Uuid::new_v4().to_string(),
            provider: kind.into(),
            model: "fixture".into(),
            base_url: format!(
                "http://127.0.0.1:{port}{}",
                if kind == "ollama" { "" } else { "/v1" }
            ),
            default: true,
            credential_id: None,
        };
        assert_eq!(
            discover_models(&p, (kind == "anthropic").then_some("fixture-key"))
                .await
                .unwrap(),
            vec!["fixture"]
        );
        srv.await.unwrap();
    }
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        let mut b = [0; 2048];
        let _ = s.read(&mut b).await.unwrap();
        s.write_all(b"HTTP/1.1 302 Found\r\nLocation: https://invalid.invalid/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap()
    });
    let p = DesktopProfile {
        id: uuid::Uuid::new_v4().to_string(),
        provider: "openai".into(),
        model: "fixture".into(),
        base_url: format!("http://127.0.0.1:{port}/v1"),
        default: true,
        credential_id: None,
    };
    assert!(discover_models(&p, None).await.is_err());
    srv.await.unwrap();
}
