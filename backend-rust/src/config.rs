use anyhow::{bail, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::{env, net::SocketAddr, path::PathBuf};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role { Admin, Operator, Viewer }

impl Role {
    pub fn permits(self, required: Self) -> bool {
        matches!(self, Self::Admin)
            || (self == Self::Operator && required != Self::Admin)
            || (self == Self::Viewer && required == Self::Viewer)
    }
    pub fn as_str(self) -> &'static str {
        match self { Self::Admin => "admin", Self::Operator => "operator", Self::Viewer => "viewer" }
    }
}

#[derive(Clone)]
pub struct RbacAccount {
    pub id: String,
    pub role: Role,
    pub(crate) token_hash: [u8; 32],
}
impl std::fmt::Debug for RbacAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RbacAccount").field("id", &self.id)
            .field("role", &self.role).field("token_hash", &"<redacted>").finish()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAccount { id: String, role: Role, token: String }

/// Parses server-controlled credentials without retaining plaintext tokens.
pub fn parse_rbac_accounts(json: &str) -> Result<Vec<RbacAccount>> {
    let raw: Vec<RawAccount> = serde_json::from_str(json)
        .context("WINKTERM_RBAC_USERS_JSON must be a JSON account array")?;
    if raw.is_empty() || raw.len() > 32 { bail!("RBAC requires 1..=32 accounts"); }
    let mut ids = HashSet::new();
    let mut hashes = HashSet::new();
    let mut accounts = Vec::new();
    for raw in raw {
        if !(3..=64).contains(&raw.id.len())
            || !raw.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || raw.id == "legacy-admin" || !ids.insert(raw.id.clone())
        { bail!("Invalid or duplicated RBAC identity"); }
        if !(32..=256).contains(&raw.token.len()) || !raw.token.is_ascii()
            || raw.token.bytes().any(|b| b.is_ascii_whitespace())
        { bail!("RBAC token must be 32..=256 non-whitespace ASCII bytes"); }
        let hash: [u8; 32] = Sha256::digest(raw.token.as_bytes()).into();
        if !hashes.insert(hash) { bail!("Duplicated RBAC secret"); }
        accounts.push(RbacAccount { id: raw.id, role: raw.role, token_hash: hash });
    }
    if !accounts.iter().any(|a| a.role == Role::Admin) {
        bail!("RBAC requires at least one admin");
    }
    Ok(accounts)
}

/// No implicit trust for localhost: every remotely reachable operation needs a key.
#[derive(Clone, Debug)]
pub struct Config {
    pub bind: SocketAddr,
    pub access_key: String,
    pub allowed_origins: Vec<String>,
    pub database_path: PathBuf,
    pub rbac_accounts: Option<Vec<RbacAccount>>,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let bind: SocketAddr = env::var("WINKTERM_BIND")
            .unwrap_or_else(|_| "127.0.0.1:8000".into())
            .parse()
            .context("WINKTERM_BIND must be an IP:port socket address")?;
        let rbac_accounts = env::var("WINKTERM_RBAC_USERS_JSON")
            .ok().map(|v| parse_rbac_accounts(&v)).transpose()?;
        let access_key = match env::var("WINKTERM_WEB_ACCESS_KEY") {
            Ok(key) if key.len() >= 16 => key,
            Ok(key) if key.is_empty() && rbac_accounts.is_some() => String::new(),
            Ok(_) => bail!("WINKTERM_WEB_ACCESS_KEY must contain at least 16 characters"),
            Err(_) if rbac_accounts.is_some() => String::new(),
            Err(_) => bail!("Set WINKTERM_WEB_ACCESS_KEY (minimum 16 characters)"),
        };
        if let Some(accounts) = &rbac_accounts {
            let legacy_hash: [u8; 32] = Sha256::digest(access_key.as_bytes()).into();
            if accounts.iter().any(|a| a.token_hash == legacy_hash) {
                bail!("The legacy global key must not match any RBAC account key");
            }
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
            rbac_accounts,
        })
    }
}


#[cfg(test)]
mod rbac_tests {
    use super::*;
    #[test]
    fn rejects_duplicate_user_ids_tokens_and_missing_admin() {
        let duplicated_id = serde_json::json!([
            {"id":"alice","role":"admin","token":"A".repeat(32)},
            {"id":"alice","role":"operator","token":"B".repeat(32)}
        ]);
        assert!(parse_rbac_accounts(&duplicated_id.to_string()).is_err());
        let duplicated_token = serde_json::json!([
            {"id":"alice","role":"admin","token":"A".repeat(32)},
            {"id":"bob","role":"viewer","token":"A".repeat(32)}
        ]);
        assert!(parse_rbac_accounts(&duplicated_token.to_string()).is_err());
        let no_admin = serde_json::json!([
            {"id":"bob","role":"operator","token":"B".repeat(32)}
        ]);
        assert!(parse_rbac_accounts(&no_admin.to_string()).is_err());
        let weak = serde_json::json!([{"id":"alice","role":"admin","token":"short"}]);
        assert!(parse_rbac_accounts(&weak.to_string()).is_err());
    }
    #[test]
    fn roles_have_explicit_deny_by_default_semantics() {
        assert!(Role::Admin.permits(Role::Admin));
        assert!(Role::Operator.permits(Role::Operator));
        assert!(!Role::Operator.permits(Role::Admin));
        assert!(Role::Viewer.permits(Role::Viewer));
        assert!(!Role::Viewer.permits(Role::Operator));
    }
}
