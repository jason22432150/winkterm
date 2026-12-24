use anyhow::{bail, Result};
use winkterm_rust::vault_key_source::VaultKeySource;
use std::{sync::Arc, future::IntoFuture, io::Write};
use tracing::info;
use winkterm_rust::{
    config::Config,
    server::{router_with_chat_and_vnc, AppState},
    storage::Store,
    terminal::Sessions,
    ssh_terminal::RemoteSessions,
    sftp_chunk::UploadRegistry,
    tickets::Tickets,
};

#[tokio::main]
async fn main() -> Result<()> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "winkterm_rust=info".into());
    if std::env::var("WINKTERM_DESKTOP_READY").as_deref() == Ok("1") {
        // Only desktop reserves stdout for the one readiness frame.
        tracing_subscriber::fmt().with_writer(std::io::stderr).with_env_filter(filter).init();
    } else {
        // Preserve the legacy stdout startup notification for existing tools.
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    // Offline maintenance never creates a listener or requires API tokens.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "codex-check") {
        return winkterm_rust::ai_codex::run_check(&args[1..]).await;
    }
    if !args.is_empty() {
        return winkterm_rust::vault_maintenance::run_cli(&args);
    }
    let mut config = Config::from_env()?;
    let desktop = match std::env::var("WINKTERM_DESKTOP_READY") {
        Ok(value) if value == "1" => true,
        Ok(_) => bail!("WINKTERM_DESKTOP_READY must be 1 or unset"),
        Err(std::env::VarError::NotPresent) => false,
        Err(_) => bail!("Invalid desktop mode"),
    };
    let static_dir = std::env::var_os("WINKTERM_STATIC_DIR");
    if desktop {
        // Fail invalid desktop configuration before writing a database.
        if config.bind != "127.0.0.1:0".parse::<std::net::SocketAddr>()?
            || config.rbac_accounts.is_some() || config.access_key.len() < 32
            || !config.database_path.is_absolute()
            || !static_dir.as_ref().is_some_and(|p| std::path::Path::new(p).is_absolute()) {
            bail!("Desktop mode requires ephemeral IPv4 loopback, a private access key, and absolute isolated data/static paths");
        }
    }
    let web = static_dir
        .map(|root| winkterm_rust::static_web::StaticWeb::load(std::path::Path::new(&root)))
        .transpose()?;
    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    let actual = listener.local_addr()?;
    let desktop_origin = desktop.then(|| format!("http://{actual}"));
    if let Some(origin) = &desktop_origin {
        // Never trust inherited CORS settings or permit a permanent
        // alternate origin in the embedded desktop process.
        config.bind = actual;
        config.allowed_origins = vec![origin.clone()];
    }
    let desktop_models=if desktop{
        Some(Arc::new(winkterm_rust::desktop_ai::DesktopModels::new(config.database_path.parent().ok_or_else(||anyhow::anyhow!("Desktop data directory unavailable"))?)?))
    }else{None};
    let chat=match desktop_models.as_ref(){Some(models)=>Some(winkterm_rust::ai_ws::ChatRuntime::desktop(models.clone())),None=>winkterm_rust::ai_ws::ChatRuntime::from_env()?};
    // Hold the process lock until the listener and all state are dropped.
    let _database_lock = winkterm_rust::vault_maintenance::DatabaseLock::acquire(&config.database_path)?;
    let store = Arc::new(Store::open(&config.database_path)?);
    winkterm_rust::vault_maintenance::DatabaseLock::verify_storage(&config.database_path)?;
    store.ensure_recovery_ready()?;
    if let Some(source) = VaultKeySource::from_env()? {
        if config.rbac_accounts.is_none() {
            bail!("SSH credential vault requires multi-user RBAC mode");
        }
        // Untrusted or unavailable key sources fail startup, never fall
        // back to silently storing SSH credentials without encryption.
        store.enable_vault(source.load()?)?;
        info!("Encrypted SSH credential vault enabled (master key not logged)");
    }
    if chat.as_ref().is_some_and(|runtime| runtime.requires_vault()) && !store.vault_enabled() {
        bail!("AI vault profiles require RBAC and a configured master key source");
    }
    if let Some(runtime) = &chat { runtime.validate_startup(&store)?; }
    store.ensure_recovery_authorization(&config)?;
    let upload_sessions = Arc::new(UploadRegistry::persistent(store.clone())?);
    let state = AppState {
        store,
        sessions: Arc::new(Sessions::default()),
        ssh_sessions: Arc::new(RemoteSessions::default()),
        upload_sessions,
        tickets: Arc::new(Tickets::default()),
        config: Arc::new(config.clone()),
    };
    info!(bind = %actual, "Rust migration service listening");
    let local_registry = state.sessions.clone();
    let remote_registry = state.ssh_sessions.clone();
    let sessions = Arc::downgrade(&state.sessions);
    let ssh_sessions = Arc::downgrade(&state.ssh_sessions);
    let uploads = Arc::downgrade(&state.upload_sessions);
    // One non-overlapping maintenance task; local child termination is
    // blocking and must not stall the Tokio request executor.
    let reaper = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let (Some(local), Some(remote), Some(uploads)) =
                (sessions.upgrade(), ssh_sessions.upgrade(), uploads.upgrade()) else { break; };
            let result = tokio::task::spawn_blocking(move || (local.reap(), remote.reap(), uploads.reap_expired())).await;
            match result {
                Ok((Ok(local), Ok(remote), Ok(uploads))) if local + remote + uploads > 0 =>
                    info!(local, remote, uploads, "Reclaimed terminal sessions and retired uploads"),
                Ok((Ok(_), Ok(_), Ok(_))) => {},
                _ => tracing::warn!("Session resource reclamation failed"),
            }
        }
    });
    let vnc = std::env::var("WINKTERM_VNC_EXPERIMENTAL").ok().as_deref() == Some("1");
    if vnc { info!("Experimental VNC WebSocket enabled"); }
    let mut router = router_with_chat_and_vnc(state, chat, vnc);
    if let Some(models)=desktop_models{
        let root=config.database_path.parent().ok_or_else(||anyhow::anyhow!("Desktop data directory unavailable"))?;
        let agents=Arc::new(winkterm_rust::desktop_agents::DesktopAgents::new(root)?);
        let cloud=Arc::new(winkterm_rust::desktop_cloud::DesktopCloud::new(models.secrets.clone()));
        router=router.layer(axum::Extension(models)).layer(axum::Extension(agents)).layer(axum::Extension(cloud));
    }
    if let Some(web) = web {
        router = router.layer(axum::Extension(Arc::new(web)));
        info!("Static Rust web export loaded");
    }
    if let Some(origin) = desktop_origin {
        use axum::http::{HeaderName, HeaderValue};
        // Next's trusted production export includes inline hydration/CSS.
        // Constrain remote fetches, frames, form submission and navigation
        // primitives; never grant arbitrary webview IPC.
        let policy = HeaderValue::from_str(&format!(
            "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; connect-src 'self' ws://{actual}; img-src 'self' data: blob:; font-src 'self' data:; object-src 'none'; frame-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'"
        ))?;
        router = router.layer(axum::middleware::map_response(move |mut response: axum::response::Response| {
            let policy = policy.clone();
            async move {
                response.headers_mut().insert(HeaderName::from_static("content-security-policy"), policy);
                response
            }
        }));
        let (closed, eof) = tokio::sync::oneshot::channel();
        // The parent owns a private stdin pipe; only EOF is interpreted.
        // Do not use spawn_blocking: a broken server must not hang runtime
        // shutdown waiting for a permanently blocked stdin reader.
        std::thread::Builder::new().name("winkterm-desktop-parent".into()).spawn(move || {
            let result = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            let _ = closed.send(result);
        })?;
        println!("{}", serde_json::json!({"event":"ready","origin":origin}));
        std::io::stdout().flush()?;
        let result = {
            let server = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).into_future();
            tokio::pin!(server);
            tokio::select! {
                result = &mut server => result,
                status = eof => {
                    // EOF (or a broken parent pipe) ends the listener.
                    if !matches!(status, Ok(Ok(_))) {
                        tracing::warn!("Desktop parent pipe closed unexpectedly");
                    }
                    Ok(())
                }
            }
        };
        reaper.abort();
        let _ = reaper.await;
        local_registry.shutdown()?;
        remote_registry.shutdown()?;
        // The local supervisor owns and waits on its direct child. Refuse
        // to claim graceful exit if worker references/processes do not drain.
        tokio::time::timeout(std::time::Duration::from_secs(6), async {
            while local_registry.active_workers() != 0 {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }).await.map_err(|_| anyhow::anyhow!("Desktop local PTY cleanup timed out"))?;
        result?;
        Ok(())
    } else {
        let result = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await;
        reaper.abort();
        let _ = reaper.await;
        result?;
        Ok(())
    }
}
