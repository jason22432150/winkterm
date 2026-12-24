use anyhow::{bail, Result};
use winkterm_rust::vault_key_source::VaultKeySource;
use std::sync::Arc;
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
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| "winkterm_rust=info".into()))
        .init();

    // Offline maintenance never creates a listener or requires API tokens.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "codex-check") {
        return winkterm_rust::ai_codex::run_check(&args[1..]).await;
    }
    if !args.is_empty() {
        return winkterm_rust::vault_maintenance::run_cli(&args);
    }
    let config = Config::from_env()?;
    let chat = winkterm_rust::ai_ws::ChatRuntime::from_env()?;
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
    let web = std::env::var_os("WINKTERM_STATIC_DIR")
        .map(|root| winkterm_rust::static_web::StaticWeb::load(std::path::Path::new(&root)))
        .transpose()?;
    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    info!(bind = %config.bind, "Rust migration service listening");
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
    if let Some(web) = web {
        router = router.layer(axum::Extension(Arc::new(web)));
        info!("Static Rust web export loaded");
    }
    let result = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await;
    reaper.abort();
    let _ = reaper.await;
    result?;
    Ok(())
}
