use axum::http::HeaderMap;
use subtle::ConstantTimeEq;

use crate::config::{Config, Role};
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
