use anyhow::{bail, Result};
use std::path::Path;
use winkterm_rust::vault::VaultKey;
use std::sync::Arc;
use tracing::info;
use winkterm_rust::{
    config::Config,
    server::{router, AppState},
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

    let config = Config::from_env()?;
    let store = Arc::new(Store::open(&config.database_path)?);
    if let Ok(path) = std::env::var("WINKTERM_VAULT_KEY_FILE") {
        if path.is_empty() {
            bail!("WINKTERM_VAULT_KEY_FILE cannot be empty");
        }
        if config.rbac_accounts.is_none() {
            bail!("SSH credential vault requires multi-user RBAC mode");
        }
        // Untrusted or unreadable key files fail startup, never fall
        // back to silently storing SSH credentials without encryption.
        store.enable_vault(VaultKey::from_file(Path::new(&path))?)?;
        info!("Encrypted SSH credential vault enabled (master key not logged)");
    }
    let upload_sessions = Arc::new(UploadRegistry::persistent(store.clone())?);
    let state = AppState {
        store,
        sessions: Arc::new(Sessions::default()),
        ssh_sessions: Arc::new(RemoteSessions::default()),
        upload_sessions,
        tickets: Arc::new(Tickets::default()),
        config: Arc::new(config.clone()),
    };
    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    info!(bind = %config.bind, "Rust migration service listening");
    axum::serve(listener, router(state)).await?;
    Ok(())
}
