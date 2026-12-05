//! Socket admission and heartbeat policy. Hold the permit from authorized
//! upgrade until the upgraded socket future ends, including failed upgrades.
use axum::extract::ws::Message;
use futures_util::{Sink, SinkExt};
use std::{collections::HashMap, sync::{Arc, Mutex}, time::{Duration, Instant}};

const MAX_SOCKETS: usize = 32;
const MAX_SOCKETS_PER_OWNER: usize = 4;
const PING_INTERVAL: Duration = Duration::from_secs(20);
const PONG_TIMEOUT: Duration = Duration::from_secs(15);
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Counts {
    total: usize,
    owners: HashMap<String, usize>,
}

#[derive(Default)]
pub(crate) struct SocketLimiter {
    counts: Mutex<Counts>,
}

pub(crate) struct SocketPermit {
    limiter: Arc<SocketLimiter>,
    owner: String,
}

impl SocketLimiter {
    pub(crate) fn acquire(self: &Arc<Self>, owner: &str) -> Result<SocketPermit, axum::response::Response> {
        let mut counts = self.counts.lock().map_err(|_| crate::rate_limit::rate_limited(1))?;
        if counts.total >= MAX_SOCKETS
            || counts.owners.get(owner).copied().unwrap_or(0) >= MAX_SOCKETS_PER_OWNER
        {
            return Err(crate::rate_limit::rate_limited(1));
        }
        *counts.owners.entry(owner.to_owned()).or_default() += 1;
        counts.total += 1;
        Ok(SocketPermit { limiter: self.clone(), owner: owner.to_owned() })
    }
}

impl Drop for SocketPermit {
    fn drop(&mut self) {
        if let Ok(mut counts) = self.limiter.counts.lock() {
            counts.total -= 1;
            if let Some(count) = counts.owners.get_mut(&self.owner) {
                *count -= 1;
                if *count == 0 { counts.owners.remove(&self.owner); }
            }
        }
    }
}

pub(crate) enum HeartbeatAction {
    Idle,
    Ping([u8; 16]),
    Expired,
}

pub(crate) struct Heartbeat {
    next_ping: Instant,
    pending: Option<([u8; 16], Instant)>,
}

impl Heartbeat {
    pub(crate) fn new(now: Instant) -> Self {
        Self { next_ping: now + PING_INTERVAL, pending: None }
    }

    pub(crate) fn poll(&mut self, now: Instant) -> HeartbeatAction {
        if let Some((_, deadline)) = self.pending {
            return if now >= deadline { HeartbeatAction::Expired } else { HeartbeatAction::Idle };
        }
        if now < self.next_ping { return HeartbeatAction::Idle; }
        let nonce = *uuid::Uuid::new_v4().as_bytes();
        self.pending = Some((nonce, now + PONG_TIMEOUT));
        self.next_ping = now + PING_INTERVAL;
        HeartbeatAction::Ping(nonce)
    }

    pub(crate) fn pong(&mut self, now: Instant, payload: &[u8]) {
        if self.pending.is_some_and(|(nonce, deadline)| now < deadline && payload == nonce) {
            self.pending = None;
        }
    }
}

/// A timed-out sink is abandoned, not retried: cancellation can leave
/// tungstenite's write state partially progressed.
pub(crate) async fn send_bounded<S: Sink<Message> + Unpin>(sender: &mut S, message: Message) -> bool {
    send_with_timeout(sender, message, SEND_TIMEOUT).await
}

async fn send_with_timeout<S: Sink<Message> + Unpin>(sender: &mut S, message: Message, duration: Duration) -> bool {
    match tokio::time::timeout(duration, sender.send(message)).await {
        Ok(Ok(())) => true,
        Ok(Err(_)) => false,
        Err(_) => {
            // No credential, path, session identifier or payload in logs.
            tracing::warn!("WebSocket send deadline exceeded");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_and_global_capacity_are_independent_and_released_on_drop() {
        let limiter = Arc::new(SocketLimiter::default());
        let mut permits = Vec::new();
        for owner in 0..MAX_SOCKETS / MAX_SOCKETS_PER_OWNER {
            let id = format!("owner-{owner}");
            for _ in 0..MAX_SOCKETS_PER_OWNER {
                permits.push(limiter.acquire(&id).ok().unwrap());
            }
            assert_eq!(limiter.acquire(&id).err().unwrap().status(), axum::http::StatusCode::TOO_MANY_REQUESTS);
        }
        assert!(limiter.acquire("extra").is_err());
        drop(permits.pop());
        assert!(limiter.acquire("extra").is_ok());
        drop(permits);
        let counts = limiter.counts.lock().unwrap();
        assert_eq!(counts.total, 0);
        assert!(counts.owners.is_empty());
    }

    #[test]
    fn only_matching_timely_pong_clears_pending_ping() {
        let now = Instant::now();
        let mut heartbeat = Heartbeat::new(now);
        assert!(matches!(heartbeat.poll(now), HeartbeatAction::Idle));
        let sent = now + PING_INTERVAL;
        let HeartbeatAction::Ping(nonce) = heartbeat.poll(sent) else { panic!("Expected ping"); };
        let mut wrong = nonce;
        wrong[0] ^= 1;
        heartbeat.pong(sent + Duration::from_secs(1), &wrong);
        assert!(matches!(heartbeat.poll(sent + PONG_TIMEOUT - Duration::from_secs(1)), HeartbeatAction::Idle));
        heartbeat.pong(sent + PONG_TIMEOUT, &nonce);
        assert!(matches!(heartbeat.poll(sent + PONG_TIMEOUT), HeartbeatAction::Expired));

        let mut heartbeat = Heartbeat::new(now);
        let HeartbeatAction::Ping(nonce) = heartbeat.poll(sent) else { panic!("Expected ping"); };
        heartbeat.pong(sent + Duration::from_secs(1), &nonce);
        assert!(matches!(heartbeat.poll(sent + PONG_TIMEOUT), HeartbeatAction::Idle));
        assert!(matches!(heartbeat.poll(sent + PING_INTERVAL), HeartbeatAction::Ping(_)));
    }

    #[tokio::test]
    async fn stalled_sink_times_out_and_socket_future_cancellation_releases_capacity() {
        let mut sink = Box::pin(futures_util::sink::unfold((), |(), _: Message| {
            std::future::pending::<Result<(), std::io::Error>>()
        }));
        assert!(!send_with_timeout(&mut sink, Message::Text("fixture".into()), Duration::from_millis(20)).await);

        let limiter = Arc::new(SocketLimiter::default());
        let permit = limiter.acquire("alice").ok().unwrap();
        let task = tokio::spawn(async move {
            let _permit = permit;
            std::future::pending::<()>().await;
        });
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(limiter.counts.lock().unwrap().total, 0);
    }
}
