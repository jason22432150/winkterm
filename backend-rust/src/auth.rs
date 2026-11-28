use axum::http::HeaderMap;
use subtle::ConstantTimeEq;

use crate::config::Config;

/// Compare supplied credentials without byte-by-byte short-circuiting.
pub fn key_matches(expected: &str, supplied: &str) -> bool {
    expected.as_bytes().ct_eq(supplied.as_bytes()).into()
}

/// Legacy clients may send the access key as a WebSocket query parameter.
/// The migration will replace this with a short-lived ticket before exposing
/// the Rust backend beyond a trusted reverse proxy.
pub fn authorized(headers: &HeaderMap, query_key: Option<&str>, cfg: &Config) -> bool {
    let header_key = headers
        .get("x-access-key")
        .and_then(|value| value.to_str().ok());
    header_key
        .or(query_key)
        .is_some_and(|key| key_matches(&cfg.access_key, key))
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

    fn cfg() -> Config {
        Config {
            bind: "127.0.0.1:8000".parse().unwrap(),
            access_key: "a-long-random-secret-key".into(),
            allowed_origins: vec!["http://localhost:3000".into()],
            database_path: PathBuf::new(),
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
