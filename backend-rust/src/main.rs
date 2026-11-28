use anyhow::Result;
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
