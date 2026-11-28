use anyhow::{bail, Context, Result};
use std::{env, net::SocketAddr, path::PathBuf};

/// No implicit trust for localhost: every remotely reachable operation needs a key.
#[derive(Clone, Debug)]
pub struct Config {
    pub bind: SocketAddr,
    pub access_key: String,
    pub allowed_origins: Vec<String>,
    pub database_path: PathBuf,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let bind: SocketAddr = env::var("WINKTERM_BIND")
            .unwrap_or_else(|_| "127.0.0.1:8000".into())
            .parse()
            .context("WINKTERM_BIND must be an IP:port socket address")?;
        let access_key = env::var("WINKTERM_WEB_ACCESS_KEY")
            .context("Set WINKTERM_WEB_ACCESS_KEY (minimum 16 characters) before starting the Rust backend")?;
        if access_key.len() < 16 {
            bail!("WINKTERM_WEB_ACCESS_KEY must contain at least 16 characters");
        }
        let default_origins =
            "http://localhost:3000,http://127.0.0.1:3000,http://localhost:8000,http://127.0.0.1:8000";
        let allowed_origins = env::var("WINKTERM_ALLOWED_ORIGINS")
            .unwrap_or_else(|_| default_origins.into())
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if allowed_origins.iter().any(|o| o == "*") {
            bail!("Wildcard WebSocket Origin is not allowed");
        }
        let database_path = PathBuf::from(
            env::var("WINKTERM_DB_PATH").unwrap_or_else(|_| "winkterm-rust.sqlite3".into()),
        );
        Ok(Self {
            bind,
            access_key,
            allowed_origins,
            database_path,
        })
    }
}
