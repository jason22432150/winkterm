use axum::http::HeaderMap;
use subtle::ConstantTimeEq;

use crate::{config::{Config, Role}, storage::{Store, ApiTokenOverride, effective_api_token}};
use std::sync::Arc;
use anyhow::{bail, Result};
use sha2::{Digest, Sha256};

/// Compare supplied credentials without byte-by-byte short-circuiting.
pub fn key_matches(expected: &str, supplied: &str) -> bool {
    expected.as_bytes().ct_eq(supplied.as_bytes()).into()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal { pub id: String, pub role: Role }

pub fn principal_for_key(key: &str, cfg: &Config) -> Option<Principal> {
    if let Some(accounts) = &cfg.rbac_accounts {
        if !(32..=256).contains(&key.len()) { return None; }
        let digest: [u8; 32] = Sha256::digest(key.as_bytes()).into();
        let mut found = None;
        for account in accounts {
            if bool::from(account.token_hash.ct_eq(&digest)) {
                found = Some(Principal { id: account.id.clone(), role: account.role });
            }
        }
        found
    } else if key_matches(&cfg.access_key, key) {
        Some(Principal { id: "legacy-admin".into(), role: Role::Admin })
    } else { None }
}

pub fn principal(headers: &HeaderMap, cfg: &Config) -> Option<Principal> {
    headers.get("x-access-key").and_then(|v| v.to_str().ok())
        .and_then(|key| principal_for_key(key, cfg))
}

/// On every authenticated request consult SQLite to ensure a rotated or
/// revoked key is never accepted from its original environment configuration.
/// A database error fails closed rather than silently using stale config.
pub fn principal_for_digest_live(digest: &[u8; 32], cfg: &Config, store: &Store) -> Option<Principal> {
    let (recovered, overrides) = store.api_auth_state().ok()?;
    principal_from_auth_state(&store.web_sessions.origin_digest(digest), cfg, &overrides, recovered, !recovered || store.vault_enabled())
}

// Pure resolution for callers already holding the SQLite transaction.
// Do not reacquire Store locks from this function.
fn principal_from_auth_state(
    digest: &[u8; 32], cfg: &Config, overrides: &[ApiTokenOverride],
    recovered: bool, has_vault: bool,
) -> Option<Principal> {
    if recovered && (cfg.rbac_accounts.is_none() || !cfg.access_key.is_empty() || !has_vault) {
        return None;
    }
    if cfg.rbac_accounts.is_some() {
        rbac_principal_for_digest(digest, cfg, overrides, recovered)
    } else {
        let expected: [u8; 32] = Sha256::digest(cfg.access_key.as_bytes()).into();
        if !cfg.access_key.is_empty() && bool::from(expected.ct_eq(digest)) {
            Some(Principal { id: "legacy-admin".into(), role: Role::Admin })
        } else {
            None
        }
    }
}

/// Shared by live authentication and authorization inside the token
/// mutation transaction. Ambiguous effective digests fail closed.
pub(crate) fn rbac_principal_for_digest(
    digest: &[u8; 32], cfg: &Config, overrides: &[ApiTokenOverride], recovered: bool,
) -> Option<Principal> {
    let mut found = None;
    let mut ambiguous = false;
    for account in cfg.rbac_accounts.as_ref()? {
        let state = overrides.iter().find(|r| r.user_id == account.id);
        let Some(effective) = effective_api_token(account, state, recovered) else { continue; };
        if bool::from(effective.ct_eq(digest)) {
            ambiguous |= found.is_some();
            found = Some(Principal { id: account.id.clone(), role: account.role });
        }
    }
    if ambiguous { None } else { found }
}

pub fn principal_for_key_live(key: &str, cfg: &Config, store: &Store) -> Option<Principal> {
    if cfg.rbac_accounts.is_some() && !(32..=256).contains(&key.len()) {
        return None;
    }
    let digest: [u8; 32] = Sha256::digest(key.as_bytes()).into();
    principal_for_digest_live(&digest, cfg, store)
}

pub fn live_principal(headers: &HeaderMap, cfg: &Config, store: &Store) -> Option<Principal> {
    headers.get("x-access-key")
        .and_then(|value| value.to_str().ok())
        .and_then(|key| principal_for_key_live(key, cfg, store))
}

#[derive(Debug)]
pub(crate) struct AuthUnavailable;

async fn query_auth<T: Send + 'static>(
    slots: Arc<tokio::sync::Semaphore>,
    query: impl FnOnce() -> T + Send + 'static,
) -> std::result::Result<T, AuthUnavailable> {
    // No waiting queue. The actual blocking closure owns the permit even
    // when the request is cancelled or the deadline elapses.
    let permit = slots.try_acquire_owned().map_err(|_| AuthUnavailable)?;
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        query()
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), task).await
        .map_err(|_| AuthUnavailable)?
        .map_err(|_| AuthUnavailable)
}

pub(crate) async fn principal_for_digest_async(
    digest: &[u8; 32], cfg: &Arc<Config>, store: &Arc<Store>,
) -> std::result::Result<Option<Principal>, AuthUnavailable> {
    let digest = *digest;
    let cfg = cfg.clone();
    let store = store.clone();
    query_auth(store.auth_slots.clone(), move || {
        principal_for_digest_live(&digest, &cfg, &store)
    }).await
}

pub(crate) async fn principal_for_key_async(
    key: &str, cfg: &Arc<Config>, store: &Arc<Store>,
) -> std::result::Result<Option<Principal>, AuthUnavailable> {
    if cfg.rbac_accounts.is_some() && !(32..=256).contains(&key.len()) {
        return Ok(None);
    }
    let digest: [u8; 32] = Sha256::digest(key.as_bytes()).into();
    principal_for_digest_async(&digest, cfg, store).await
}

pub(crate) async fn live_principal_async(
    headers: &HeaderMap, cfg: &Arc<Config>, store: &Arc<Store>,
) -> std::result::Result<Option<Principal>, AuthUnavailable> {
    match headers.get("x-access-key").and_then(|value| value.to_str().ok()) {
        Some(key) => principal_for_key_async(key, cfg, store).await,
        None => Ok(None),
    }
}

pub(crate) fn auth_unavailable_response() -> axum::response::Response {
    use axum::{http::{StatusCode, header, HeaderValue}, response::IntoResponse, Json};
    let mut response = (StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({"detail":"AUTH_UNAVAILABLE"}))).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub fn token_digest_from_header(headers: &HeaderMap) -> Option<[u8; 32]> {
    let token = headers.get("x-access-key")?.to_str().ok()?;
    Some(Sha256::digest(token.as_bytes()).into())
}

/// A non-secret, request-scoped authorization lease for blocking SSH/SFTP
/// work. It is bound to the exact key hash that started the request:
/// changing or revoking that key invalidates the lease, even if the
/// same account subsequently receives another valid API token.
#[derive(Clone)]
pub struct ApiLease {
    cfg: Arc<Config>,
    store: Arc<Store>,
    owner_id: String,
    credential_digest: [u8; 32],
    required_role: Role,
}

impl ApiLease {
    pub fn new(
        cfg: Arc<Config>, store: Arc<Store>, principal: &Principal,
        credential_digest: [u8; 32], required_role: Role,
    ) -> Self {
        Self {
            cfg, store, owner_id: principal.id.clone(), credential_digest, required_role,
        }
    }

    pub(crate) fn owner_id(&self) -> &str { &self.owner_id }

    pub(crate) fn matches_snapshot(
        &self, overrides: &[ApiTokenOverride], recovered: bool, has_vault: bool,
    ) -> bool {
        principal_from_auth_state(&self.store.web_sessions.origin_digest(&self.credential_digest), &self.cfg, overrides, recovered, has_vault)
            .is_some_and(|p| p.id == self.owner_id && p.role.permits(self.required_role))
    }

    pub(crate) fn check_role(&self, role: Role) -> Result<()> {
        let identity = principal_for_digest_live(&self.credential_digest, &self.cfg, &self.store);
        if !identity.is_some_and(|p| p.id == self.owner_id && p.role.permits(self.required_role) && p.role.permits(role)) {
            bail!("Request authorization expired or was revoked");
        }
        Ok(())
    }

    pub(crate) async fn check_role_async(&self, role: Role) -> Result<()> {
        let identity = principal_for_digest_async(&self.credential_digest, &self.cfg, &self.store)
            .await.map_err(|_| anyhow::anyhow!("Authorization unavailable"))?;
        if !identity.is_some_and(|p| p.id == self.owner_id && p.role.permits(self.required_role) && p.role.permits(role)) {
            bail!("Request authorization expired or was revoked");
        }
        Ok(())
    }

    pub(crate) async fn check_async(&self) -> Result<()> {
        let identity = principal_for_digest_async(&self.credential_digest, &self.cfg, &self.store)
            .await.map_err(|_| anyhow::anyhow!("Authorization unavailable"))?;
        if !identity.is_some_and(|p| p.id == self.owner_id && p.role.permits(self.required_role)) {
            bail!("Request authorization expired or was revoked");
        }
        Ok(())
    }

    /// Fail closed on database errors and when the original credential
    /// changes, is revoked, or no longer has the required privileges.
    pub fn check(&self) -> Result<()> {
        let identity = principal_for_digest_live(
            &self.credential_digest, &self.cfg, &self.store,
        );
        if !identity.is_some_and(|current| {
            current.id == self.owner_id && current.role.permits(self.required_role)
        }) {
            bail!("SFTP request authorization expired or was revoked");
        }
        Ok(())
    }
}

/// Legacy clients may send the access key as a WebSocket query parameter.
/// The migration will replace this with a short-lived ticket before exposing
/// the Rust backend beyond a trusted reverse proxy.
pub fn authorized(headers: &HeaderMap, query_key: Option<&str>, cfg: &Config) -> bool {
    let header_key = headers
        .get("x-access-key")
        .and_then(|value| value.to_str().ok());
    header_key.or(query_key).and_then(|key| principal_for_key(key, cfg))
        .is_some_and(|p| p.role == Role::Admin)
}

/// Reject browser WebSocket connections from unexpected origins.
/// Non-browser clients without Origin still require a valid access key.
pub fn origin_allowed(headers: &HeaderMap, cfg: &Config) -> bool {
    let Some(origin) = headers.get("origin") else {
        return true;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    cfg.allowed_origins.iter().any(|allowed| allowed == origin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(super) fn cfg() -> Config {
        Config {
            bind: "127.0.0.1:8000".parse().unwrap(),
            access_key: "a-long-random-secret-key".into(),
            allowed_origins: vec!["http://localhost:3000".into()],
            database_path: PathBuf::new(),
            rbac_accounts: None,
        }
    }

    #[test]
    fn missing_or_invalid_credentials_fail_closed() {
        let c = cfg();
        let headers = HeaderMap::new();
        assert!(!authorized(&headers, None, &c));
        assert!(!authorized(&headers, Some("wrong"), &c));
        assert!(authorized(&headers, Some("a-long-random-secret-key"), &c));
    }

    #[test]
    fn websocket_browser_origins_are_explicit() {
        let c = cfg();
        let mut h = HeaderMap::new();
        h.insert("origin", "https://attacker.invalid".parse().unwrap());
        assert!(!origin_allowed(&h, &c));
        h.insert("origin", "http://localhost:3000".parse().unwrap());
        assert!(origin_allowed(&h, &c));
    }
}


#[cfg(test)]
mod identity_tests {
    use super::*;
    use crate::config::parse_rbac_accounts;
    #[test]
    fn multiuser_credentials_disable_legacy_master_and_authenticate_roles() {
        let mut cfg = super::tests::cfg();
        let admin = "A".repeat(40);
        let operator = "B".repeat(40);
        let viewer = "C".repeat(40);
        cfg.rbac_accounts = Some(parse_rbac_accounts(&serde_json::json!([
            {"id":"alice","role":"admin","token":admin},
            {"id":"bob","role":"operator","token":operator},
            {"id":"eve","role":"viewer","token":viewer}
        ]).to_string()).unwrap());
        assert!(principal_for_key("a-long-random-secret-key", &cfg).is_none());
        assert_eq!(principal_for_key(&admin, &cfg).unwrap().role, Role::Admin);
        assert_eq!(principal_for_key(&operator, &cfg).unwrap().id, "bob");
        assert_eq!(principal_for_key(&viewer, &cfg).unwrap().role, Role::Viewer);
        let mut headers = HeaderMap::new();
        headers.insert("x-access-key", operator.parse().unwrap());
        assert!(!authorized(&headers, None, &cfg));
        headers.insert("x-access-key", admin.parse().unwrap());
        assert!(authorized(&headers, None, &cfg));
    }
}


#[cfg(test)]
mod live_token_tests {
    use super::*;
    use crate::config::parse_rbac_accounts;

    #[test]
    fn rotating_and_revoking_tokens_invalidates_old_keys_immediately() {
        let mut cfg = super::tests::cfg();
        cfg.rbac_accounts = Some(parse_rbac_accounts(&serde_json::json!([
            {"id":"root","role":"admin","token":"A".repeat(40)},
            {"id":"alice","role":"operator","token":"B".repeat(40)}
        ]).to_string()).unwrap());
        let store = Store::in_memory().unwrap();
        assert_eq!(
            principal_for_key_live(&"B".repeat(40), &cfg, &store).unwrap().id, "alice"
        );
        let new_key = "C".repeat(40);
        store.rotate_api_token(&cfg, "alice", Sha256::digest(new_key.as_bytes()).into()).unwrap();
        assert!(principal_for_key_live(&"B".repeat(40), &cfg, &store).is_none());
        assert_eq!(principal_for_key_live(&new_key, &cfg, &store).unwrap().id, "alice");
        store.revoke_api_token(&cfg, "alice").unwrap();
        assert!(principal_for_key_live(&new_key, &cfg, &store).is_none());
        let digest: [u8; 32] = Sha256::digest(new_key.as_bytes()).into();
        assert!(principal_for_digest_live(&digest, &cfg, &store).is_none());
        assert_eq!(principal_for_key_live(&"A".repeat(40), &cfg, &store).unwrap().id, "root");
    }
}


#[cfg(test)]
mod sftp_lease_tests {
    use super::*;
    use crate::config::parse_rbac_accounts;

    #[test]
    fn lease_fails_after_token_rotation_even_if_account_is_reenabled() {
        let mut cfg = super::tests::cfg();
        cfg.rbac_accounts = Some(parse_rbac_accounts(&serde_json::json!([
            {"id":"root","role":"admin","token":"A".repeat(40)},
            {"id":"alice","role":"operator","token":"B".repeat(40)}
        ]).to_string()).unwrap());
        let cfg = Arc::new(cfg);
        let store = Arc::new(Store::in_memory().unwrap());
        let original = "B".repeat(40);
        let old_digest: [u8; 32] = Sha256::digest(original.as_bytes()).into();
        let alice = principal_for_digest_live(&old_digest, &cfg, &store).unwrap();
        let lease = ApiLease::new(cfg.clone(), store.clone(), &alice, old_digest, Role::Operator);
        assert!(lease.check().is_ok());
        let new_digest: [u8; 32] = Sha256::digest("C".repeat(40).as_bytes()).into();
        store.rotate_api_token(&cfg, "alice", new_digest).unwrap();
        assert!(lease.check().is_err());
        assert!(ApiLease::new(cfg.clone(), store.clone(), &alice, new_digest, Role::Operator).check().is_ok());
        store.revoke_api_token(&cfg, "alice").unwrap();
        assert!(ApiLease::new(cfg, store, &alice, new_digest, Role::Operator).check().is_err());
    }

    #[test]
    fn lease_remains_valid_in_legacy_mode_without_rbac() {
        let cfg = Arc::new(super::tests::cfg());
        let store = Arc::new(Store::in_memory().unwrap());
        let digest: [u8; 32] = Sha256::digest(cfg.access_key.as_bytes()).into();
        let admin = principal_for_digest_live(&digest, &cfg, &store).unwrap();
        assert!(ApiLease::new(cfg, store, &admin, digest, Role::Operator).check().is_ok());
    }
}

#[cfg(test)]
mod async_auth_tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn cancelled_waiter_does_not_release_running_worker_slot() {
        let slots = Arc::new(tokio::sync::Semaphore::new(1));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let task = tokio::spawn(query_auth(slots.clone(), move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(std::time::Duration::from_secs(5));
        }));
        tokio::time::timeout(std::time::Duration::from_secs(1), started_rx).await.unwrap().unwrap();
        // The current-thread runtime remains responsive with the worker blocked.
        task.abort();
        let _ = task.await;
        assert!(query_auth(slots.clone(), || ()).await.is_err());
        release_tx.send(()).unwrap();
        let permit = tokio::time::timeout(std::time::Duration::from_secs(1), slots.acquire()).await.unwrap().unwrap();
        drop(permit);
        assert!(query_auth(slots, || 7).await.is_ok_and(|n| n == 7));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn async_auth_observes_committed_rotation_without_cache() {
        use crate::config::parse_rbac_accounts;
        let mut cfg = super::tests::cfg();
        cfg.rbac_accounts = Some(parse_rbac_accounts(&serde_json::json!([
            {"id":"root","role":"admin","token":"A".repeat(40)},
            {"id":"alice","role":"operator","token":"B".repeat(40)}
        ]).to_string()).unwrap());
        let cfg = Arc::new(cfg);
        let store = Arc::new(Store::in_memory().unwrap());
        assert_eq!(principal_for_key_async(&"B".repeat(40), &cfg, &store).await.unwrap().unwrap().id, "alice");
        store.rotate_api_token(&cfg, "alice", Sha256::digest("C".repeat(40).as_bytes()).into()).unwrap();
        assert!(principal_for_key_async(&"B".repeat(40), &cfg, &store).await.unwrap().is_none());
        assert_eq!(principal_for_key_async(&"C".repeat(40), &cfg, &store).await.unwrap().unwrap().id, "alice");
    }
}
