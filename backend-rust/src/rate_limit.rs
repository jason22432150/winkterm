//! Bounded pre-authentication request admission. The only peer identity is
//! the accepted TCP socket, not client-controlled forwarding headers.
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(60);
const MAX_PEERS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class { Login, Status, Upgrade, Api }

impl Class {
    fn classify(method: &Method, path: &str) -> Option<Self> {
        if *method == Method::OPTIONS { return None; }
        match path {
            "/api/auth/login" | "/api/auth/setup" => Some(Self::Login),
            "/api/auth/status" => Some(Self::Status),
            _ if path.starts_with("/ws/") => Some(Self::Upgrade),
            _ if path.starts_with("/api/") => Some(Self::Api),
            _ => None,
        }
    }

    // (per TCP peer, aggregate accepted requests per window)
    fn limits(self) -> (u32, u32) {
        match self {
            Self::Login => (20, 300),
            Self::Status => (120, 1200),
            Self::Upgrade => (60, 600),
            Self::Api => (600, 6000),
        }
    }

    fn index(self) -> usize {
        match self { Self::Login => 0, Self::Status => 1, Self::Upgrade => 2, Self::Api => 3 }
    }
}

#[derive(Clone, Copy)]
struct Counter { start: Instant, used: u32 }

impl Counter {
    fn new(now: Instant) -> Self { Self { start: now, used: 0 } }
    fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= WINDOW
    }
    fn refresh(&mut self, now: Instant) {
        if self.expired(now) { *self = Self::new(now); }
    }
    fn retry_after(&self, now: Instant) -> u64 {
        let left = WINDOW.saturating_sub(now.saturating_duration_since(self.start));
        left.as_secs().saturating_add(u64::from(left.subsec_nanos() != 0)).max(1)
    }
}

struct Bucket {
    global: Counter,
    // None is a single shared bucket when no ConnectInfo exists, never a bypass.
    peers: HashMap<Option<IpAddr>, Counter>,
}

impl Bucket {
    fn new(now: Instant) -> Self {
        Self { global: Counter::new(now), peers: HashMap::new() }
    }
    fn admit(&mut self, now: Instant, peer: Option<IpAddr>, limits: (u32, u32)) -> Result<(), u64> {
        if self.global.expired(now) {
            self.global.refresh(now);
            self.peers.retain(|_, counter| !counter.expired(now));
        }
        if self.global.used >= limits.1 {
            return Err(self.global.retry_after(now));
        }
        if !self.peers.contains_key(&peer) && self.peers.len() >= MAX_PEERS {
            self.peers.retain(|_, counter| !counter.expired(now));
            if self.peers.len() >= MAX_PEERS {
                // Never evict an active counter to admit a new peer. This
                // prevents cycling source addresses to reset the quota.
                return Err(self.peers.values().map(|c| c.retry_after(now)).min().unwrap_or(60));
            }
        }
        let counter = self.peers.entry(peer).or_insert_with(|| Counter::new(now));
        counter.refresh(now);
        if counter.used >= limits.0 { return Err(counter.retry_after(now)); }
        // Rejected peer attempts do not consume the global accepted quota.
        counter.used += 1;
        self.global.used += 1;
        Ok(())
    }
}

pub(crate) struct RequestLimiter { buckets: Mutex<[Bucket; 4]> }

impl Default for RequestLimiter {
    fn default() -> Self {
        let now = Instant::now();
        Self { buckets: Mutex::new(std::array::from_fn(|_| Bucket::new(now))) }
    }
}

impl RequestLimiter {
    fn admit(&self, class: Class, peer: Option<IpAddr>) -> Result<(), u64> {
        let mut buckets = self.buckets.lock().map_err(|_| 60u64)?;
        buckets[class.index()].admit(Instant::now(), peer.map(|ip| ip.to_canonical()), class.limits())
    }
}

pub(crate) async fn limit_requests(
    State(limiter): State<Arc<RequestLimiter>>, request: Request, next: Next,
) -> Response {
    if let Some(class) = Class::classify(request.method(), request.uri().path()) {
        let peer = request.extensions().get::<ConnectInfo<SocketAddr>>().map(|p| p.0.ip());
        if let Err(seconds) = limiter.admit(class, peer) {
            let mut response = (StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({"detail":"RATE_LIMITED"}))).into_response();
            // Generated only from bounded integer seconds.
            response.headers_mut().insert(header::RETRY_AFTER,
                HeaderValue::from_str(&seconds.to_string()).unwrap_or(HeaderValue::from_static("60")));
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            return response;
        }
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, middleware, routing::{get, post}, Router};
    use tower::ServiceExt;

    #[test]
    fn peer_and_global_quotas_and_exact_reset_boundary() {
        let now = Instant::now();
        let a = Some("192.0.2.1".parse().unwrap());
        let b = Some("192.0.2.2".parse().unwrap());
        let mut bucket = Bucket::new(now);
        assert!(bucket.admit(now, a, (2, 3)).is_ok());
        assert!(bucket.admit(now, a, (2, 3)).is_ok());
        assert_eq!(bucket.admit(now + Duration::from_millis(1), a, (2, 3)), Err(60));
        assert!(bucket.admit(now, b, (2, 3)).is_ok());
        assert_eq!(bucket.admit(now, b, (2, 3)), Err(60));
        assert!(bucket.admit(now + WINDOW, a, (2, 3)).is_ok());
    }

    #[test]
    fn bounded_peer_map_never_evicts_active_counters() {
        let now = Instant::now();
        let mut bucket = Bucket::new(now);
        for i in 0..MAX_PEERS {
            let ip = IpAddr::V4(std::net::Ipv4Addr::from(0x0a000000u32 + i as u32));
            assert!(bucket.admit(now, Some(ip), (1, 2000)).is_ok());
        }
        assert!(bucket.admit(now, None, (1, 2000)).is_err());
        assert_eq!(bucket.peers.len(), MAX_PEERS);
        assert!(bucket.admit(now + WINDOW, None, (1, 2000)).is_ok());
        assert_eq!(bucket.peers.len(), 1);
    }

    #[tokio::test]
    async fn middleware_limits_before_handler_ignores_forwarded_headers_and_preserves_health() {
        let app = Router::new()
            .route("/api/auth/login", post(|| async { StatusCode::UNAUTHORIZED }))
            .route("/api/auth/status", get(|| async { StatusCode::OK }))
            .route("/health", get(|| async { StatusCode::OK }))
            .layer(middleware::from_fn_with_state(Arc::new(RequestLimiter::default()), limit_requests));
        let request = |path: &str, method: Method, peer: Option<&str>, n: usize| {
            let mut req = Request::builder().method(method).uri(path)
                .header("x-forwarded-for", format!("198.51.100.{}", n % 200 + 1))
                .header("forwarded", format!("for=198.51.100.{}", n % 200 + 1))
                .body(Body::empty()).unwrap();
            if let Some(peer) = peer {
                req.extensions_mut().insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
            }
            req
        };
        for i in 0..20 {
            assert_eq!(app.clone().oneshot(request("/api/auth/login", Method::POST, Some("192.0.2.1:1234"), i)).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        }
        // Changing source port, IPv4-mapped IPv6 or forwarding headers
        // does not create a new bucket.
        let denied = app.clone().oneshot(request("/api/auth/login", Method::POST, Some("[::ffff:192.0.2.1]:4321"), 20)).await.unwrap();
        assert_eq!(denied.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(denied.headers().contains_key(header::RETRY_AFTER));
        assert_eq!(denied.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(app.clone().oneshot(request("/api/auth/login", Method::POST, Some("192.0.2.2:1234"), 0)).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        assert_eq!(app.clone().oneshot(request("/api/auth/status", Method::GET, Some("192.0.2.1:1234"), 0)).await.unwrap().status(), StatusCode::OK);
        assert_eq!(app.clone().oneshot(request("/health", Method::GET, Some("192.0.2.1:1234"), 0)).await.unwrap().status(), StatusCode::OK);
        for i in 0..20 {
            assert_eq!(app.clone().oneshot(request("/api/auth/login", Method::POST, None, i)).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        }
        assert_eq!(app.oneshot(request("/api/auth/login", Method::POST, None, 21)).await.unwrap().status(), StatusCode::TOO_MANY_REQUESTS);
    }
}
