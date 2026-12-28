//! Shared by the isolated backend and trusted native launcher.
/// Accept only the verified CLI's PKCE web flow. Never take a URL from HTTP or JS.
pub(crate) fn valid_oauth_url(raw: &str) -> bool {
    if raw.len() > 8192
        || !raw.starts_with("https://auth.openai.com/oauth/authorize?")
        || !raw.is_ascii()
        || raw
            .bytes()
            .any(|b| b.is_ascii_control() || b == b' ' || b == b'\\')
    {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    if url.fragment().is_some()
        || url.host_str() != Some("auth.openai.com")
        || url.path() != "/oauth/authorize"
    {
        return false;
    }
    let mut pairs = std::collections::HashMap::new();
    for (k, v) in url.query_pairs() {
        // A pushed/embedded OAuth request could override the independently
        // checked redirect and PKCE fields; never forward one.
        if matches!(k.as_ref(), "request" | "request_uri")
            || k.chars().any(char::is_control)
            || v.chars().any(char::is_control)
            || pairs.insert(k, v).is_some() {
            return false;
        }
    }
    let param = |k: &str| pairs.get(k).map(|v| v.as_ref()).unwrap_or("");
    let Ok(cb) = reqwest::Url::parse(param("redirect_uri")) else {
        return false;
    };
    // PKCE, OAuth state and installed CLI client identifiers are opaque
    // URL-safe strings. Do not bind to one client ID without vendor evidence.
    let opaque = |s: &str| !s.is_empty() && s.len() <= 1024 &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.~".contains(&b));
    let challenge = param("code_challenge");
    cb.scheme() == "http"
        && matches!(cb.host_str(), Some("127.0.0.1" | "localhost"))
        && cb.port().is_some()
        && cb.username().is_empty()
        && cb.password().is_none()
        && cb.query().is_none()
        && cb.fragment().is_none()
        && cb.path() == "/auth/callback"
        && param("response_type") == "code"
        && param("code_challenge_method") == "S256"
        && challenge.len() == 43
        && challenge.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        && opaque(param("client_id"))
        && opaque(param("state"))
}

/// Cursor task navigation is restricted to a canonical UUID path.
pub(crate) fn valid_browser_url(raw: &str) -> bool {
    if valid_oauth_url(raw) { return true; }
    let Some(id) = raw.strip_prefix("https://cursor.com/agents/bc-") else { return false; };
    id.len() == 36 && id.bytes().enumerate().all(|(i, b)| {
        if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn broker_only_allows_official_destinations() {
        let cursor = "https://cursor.com/agents/bc-12345678-1234-abcd-1234-123456789abc";
        assert!(valid_browser_url(cursor));
        for bad in [format!("{cursor}?url=https://evil.invalid"), format!("{cursor}/"), cursor.replace("cursor.com","cursor.com.evil.invalid"), "file:///etc/passwd".into(), "https://auth.openai.com/oauth/authorize?redirect_uri=https://evil.invalid".into()] {
            assert!(!valid_browser_url(&bad));
        }
    }
}
