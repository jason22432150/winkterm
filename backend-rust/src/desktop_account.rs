//! Per-executable, desktop-admin-only authentication. No tokens, auth files,
//! vendor output, account IDs, keychain data or URLs go to the webview.
use super::*;
use std::time::Instant;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    selection: Uuid,
    #[serde(default)]
    confirmed: bool,
}
pub(super) struct Attempt {
    id: Uuid,
    selection: Uuid,
    state: &'static str,
    updated: Instant,
    stop: Option<oneshot::Sender<()>>,
    active: bool,
}
impl Attempt {
    pub(super) fn active(&self) -> bool {
        self.active
    }
}
fn view(s: &str) -> Json<Value> {
    Json(json!({"state":s}))
}
fn same(engine: &DesktopAgents, b: &Binary) -> bool {
    b.identity.valid()
        && engine
            .lock()
            .binaries
            .get(&Provider::Codex)
            .is_some_and(|v| v.selection == b.selection)
}
fn selected(engine: &DesktopAgents, id: Uuid) -> Result<Binary, Response> {
    let r = engine.lock();
    let b = r
        .binaries
        .get(&Provider::Codex)
        .filter(|b| b.selection == id && b.identity.valid())
        .ok_or_else(conflict)?;
    if cli_chat::capability(Provider::Codex, Some(b)) != "text_only" {
        return Err(unsupported());
    }
    Ok(b.clone())
}
fn cached(a: Option<&Attempt>, id: Uuid) -> Option<&'static str> {
    let a = a.filter(|a| a.selection == id)?;
    let ttl = match a.state {
        "connected" => 30,
        "not_connected" => 2,
        _ => 3,
    };
    (a.active || a.updated.elapsed() < Duration::from_secs(ttl)).then_some(a.state)
}
async fn run(
    engine: &Arc<DesktopAgents>,
    b: &Binary,
    start: bool,
    stop: oneshot::Receiver<()>,
    state: &AppState,
    headers: &HeaderMap,
    id: Uuid,
) -> Result<&'static str, &'static str> {
    #[cfg(any(unix, windows))]
    {
        use crate::ai_local_exec::desktop_codex_rpc::account as rpc;
        if !same(engine, b) {
            return Err("changed");
        }
        let dir = engine.provider_dir(Provider::Codex).map_err(|_| "failed")?;
        let cwd = cli_chat::disposable_cwd(&dir).map_err(|_| "failed")?;
        let open = |url: String| async move {
            if !start
                || crate::desktop_ai::authorize(headers, state).await.is_err()
                || !same(engine, b)
            {
                return Err("changed");
            }
            let valid = engine
                .lock()
                .account
                .as_ref()
                .is_some_and(|a| a.id == id && a.active && a.stop.is_some());
            if !valid {
                return Err("cancelled");
            }
            crate::desktop_cloud::open_native_browser(url)
                .await
                .map(|_| ())
                .map_err(|_| "failed")
        };
        let answer = async {
            #[cfg(unix)]
            {
                let mut cmd = command(&b.identity.path, &dir, &cwd);
                cmd.args([
                    "app-server",
                    "--listen",
                    "stdio://",
                    "--disable",
                    "hooks",
                    "-c",
                    "analytics.enabled=false",
                    "-c",
                    "model_provider=\"openai\"",
                    "-c",
                    "cli_auth_credentials_store=\"file\"",
                ])
                .stderr(std::process::Stdio::null());
                let group = crate::ai_local_exec::spawn_group(cmd).map_err(|_| "failed")?;
                rpc::unix_process(group, start, b.chat_account.clone(), stop, open).await
            }
            #[cfg(windows)]
            {
                let group =
                    crate::ai_windows_exec::spawn_codex_app_server(&b.identity.path, &dir, &cwd)
                        .map_err(|_| "failed")?;
                rpc::windows_process(group, start, b.chat_account.clone(), stop, open).await
            }
        }
        .await;
        let _ = std::fs::remove_dir(cwd);
        if !same(engine, b) {
            return Err("changed");
        }
        answer
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (engine, b, start, stop, state, headers, id);
        Err("failed")
    }
}
pub(super) async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    ext: Ext,
    Json(req): Json<Request>,
) -> Result<Json<Value>, Response> {
    let engine = context(&state, &headers, ext).await?;
    let b = selected(&engine, req.selection)?;
    if let Some(s) = cached(engine.lock().account.as_ref(), req.selection) {
        return Ok(view(s));
    }
    // Serialize status probes across both panels. No browser can be opened by status.
    let _permit = engine.account_check.lock().await;
    if engine.lock().catalog_active { return Err(conflict()); }
    if let Some(s) = cached(engine.lock().account.as_ref(), req.selection) {
        return Ok(view(s));
    }
    let (keep, stop) = oneshot::channel();
    let id = Uuid::new_v4();
    let result = run(&engine, &b, false, stop, &state, &headers, id)
        .await
        .unwrap_or_else(|e| e);
    drop(keep);
    crate::desktop_ai::authorize(&headers, &state).await?;
    if !same(&engine, &b) {
        return Err(conflict());
    }
    let mut r = engine.lock();
    if let Some(a) = r.account.as_ref().filter(|a| a.active) {
        return Ok(view(a.state));
    }
    r.account = Some(Attempt {
        id,
        selection: b.selection,
        state: if result == "cleanup_failed" {
            "failed"
        } else {
            result
        },
        updated: Instant::now(),
        stop: None,
        active: result == "cleanup_failed",
    });
    Ok(view(if result == "cleanup_failed" {
        "failed"
    } else {
        result
    }))
}
pub(super) async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    ext: Ext,
    Json(req): Json<Request>,
) -> Result<Json<Value>, Response> {
    let engine = context(&state, &headers, ext).await?;
    if !req.confirmed {
        return Err(invalid());
    }
    let _permit = engine.account_check.lock().await;
    let b = selected(&engine, req.selection)?;
    let id = Uuid::new_v4();
    let (tx, rx) = oneshot::channel();
    {
        let mut r = engine.lock();
        if r.catalog_active { return Err(conflict()); }
        if let Some(a) = r.account.as_ref().filter(|a| a.active) {
            return if a.selection == req.selection {
                Ok(view(a.state))
            } else {
                Err(conflict())
            };
        }
        if r.chats.values().any(|c| c.busy()) {
            return Err(conflict());
        }
        r.account = Some(Attempt {
            id,
            selection: b.selection,
            state: "waiting",
            updated: Instant::now(),
            stop: Some(tx),
            active: true,
        });
    }
    let e = engine.clone();
    tokio::spawn(async move {
        let v = run(&e, &b, true, rx, &state, &headers, id)
            .await
            .unwrap_or_else(|s| s);
        let mut r = e.lock();
        if let Some(a) = r.account.as_mut().filter(|a| a.id == id) {
            a.state = if v == "cleanup_failed" {
                "failed"
            } else if a.stop.is_none() {
                "cancelled"
            } else {
                v
            };
            // A child that did not confirm containment cleanup blocks new auth/chat
            // until desktop restart. Do not silently launch a second callback listener.
            a.active = v == "cleanup_failed";
            a.updated = Instant::now();
            a.stop = None;
        }
    });
    Ok(view("waiting"))
}
pub(super) async fn cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
    ext: Ext,
    Json(req): Json<Request>,
) -> Result<Json<Value>, Response> {
    let e = context(&state, &headers, ext).await?;
    if !req.confirmed {
        return Err(invalid());
    }
    let _ = selected(&e, req.selection)?;
    let mut r = e.lock();
    let a = r
        .account
        .as_mut()
        .filter(|a| a.selection == req.selection)
        .ok_or_else(conflict)?;
    if let Some(tx) = a.stop.take() {
        let _ = tx.send(());
        a.state = "cancelled";
    }
    Ok(view(a.state))
}
