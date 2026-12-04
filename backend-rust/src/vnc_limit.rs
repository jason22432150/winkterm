//! Independent, non-queuing admission for VNC transport workers.
//! A reservation covers connecting, active and stopping workers. A fresh
//! ticket does not let a caller replace a still-running session.
use std::{collections::HashSet, sync::{Arc, Mutex}};
use axum::{http::StatusCode, response::{IntoResponse, Response}};

const MAX_VNC: usize = 4;
const MAX_PER_OWNER: usize = 2;

#[derive(Default)]
pub(crate) struct VncLimiter {
    active: Mutex<HashSet<(String, String)>>,
}

pub(crate) struct VncPermit {
    limiter: Arc<VncLimiter>,
    key: (String, String),
}

impl VncLimiter {
    pub(crate) fn acquire(self: &Arc<Self>, owner: &str, session: &str) -> Result<VncPermit, Response> {
        if owner.is_empty() || owner.len() > 64 || !crate::terminal::valid_session_id(session) {
            return Err(StatusCode::BAD_REQUEST.into_response());
        }
        let key = (owner.to_owned(), session.to_owned());
        let mut active = self.active.lock().map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
        if active.contains(&key) || active.len() >= MAX_VNC
            || active.iter().filter(|(id, _)| id == owner).count() >= MAX_PER_OWNER
        {
            return Err(crate::rate_limit::rate_limited(1));
        }
        active.insert(key.clone());
        Ok(VncPermit { limiter: self.clone(), key })
    }
}

impl VncPermit {
    pub(crate) fn spawn<F, T>(self, job: F) -> tokio::task::JoinHandle<T>
    where F: FnOnce() -> T + Send + 'static, T: Send + 'static,
    {
        tokio::task::spawn_blocking(move || {
            let _permit = self;
            job()
        })
    }
}

impl Drop for VncPermit {
    fn drop(&mut self) {
        if let Ok(mut active) = self.limiter.active.lock() {
            active.remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work_limit::WorkLimiter;
    use std::time::Duration;

    #[test]
    fn independent_owner_global_and_duplicate_session_limits() {
        let vnc = Arc::new(VncLimiter::default());
        let work = Arc::new(WorkLimiter::default());
        let w1 = work.acquire("alice").ok().unwrap();
        let w2 = work.acquire("alice").ok().unwrap();
        assert!(work.acquire("alice").is_err());
        let a1 = vnc.acquire("alice", "desktop-1").ok().unwrap();
        assert_eq!(vnc.acquire("alice", "desktop-1").err().unwrap().status(), StatusCode::TOO_MANY_REQUESTS);
        let a2 = vnc.acquire("alice", "desktop-2").ok().unwrap();
        assert!(vnc.acquire("alice", "desktop-3").is_err());
        let b1 = vnc.acquire("bob", "desktop-1").ok().unwrap();
        let b2 = vnc.acquire("bob", "desktop-2").ok().unwrap();
        assert!(vnc.acquire("other", "desktop-1").is_err());
        assert!(vnc.acquire("alice", "../bad").is_err());
        drop(w1);
        drop(w2);
        assert!(work.acquire("alice").is_ok());
        drop(a1);
        let replacement = vnc.acquire("alice", "desktop-1").ok().unwrap();
        drop((replacement, a2, b1, b2));
        assert!(vnc.active.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancelled_waiter_cannot_release_still_running_transport_reservation() {
        let limiter = Arc::new(VncLimiter::default());
        let permit = limiter.acquire("alice", "desktop-1").ok().unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let worker = permit.spawn(move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });
        started_rx.await.unwrap();
        let waiter = tokio::spawn(async move { worker.await.unwrap(); });
        waiter.abort();
        assert!(waiter.await.unwrap_err().is_cancelled());
        assert!(limiter.acquire("alice", "desktop-1").is_err());
        release_tx.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(permit) = limiter.acquire("alice", "desktop-1") {
                    drop(permit);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.unwrap();
        assert!(limiter.active.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn worker_panic_reclaims_reservation() {
        let limiter = Arc::new(VncLimiter::default());
        let permit = limiter.acquire("alice", "desktop-1").ok().unwrap();
        assert!(permit.spawn(|| panic!("disposable worker panic")).await.unwrap_err().is_panic());
        assert!(limiter.acquire("alice", "desktop-1").is_ok());
    }
}
