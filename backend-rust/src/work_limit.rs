//! Non-queuing admission for expensive blocking SSH/SFTP work.
//! The permit belongs to the actual blocking closure, not its HTTP waiter.
use std::{collections::HashMap, sync::{Arc, Mutex}};

const MAX_WORK: usize = 8;
const MAX_WORK_PER_OWNER: usize = 2;

#[derive(Default)]
struct Counts {
    total: usize,
    owners: HashMap<String, usize>,
}

#[derive(Default)]
pub(crate) struct WorkLimiter {
    counts: Mutex<Counts>,
}

pub(crate) struct WorkPermit {
    limiter: Arc<WorkLimiter>,
    owner: String,
}

impl WorkLimiter {
    pub(crate) fn acquire(self: &Arc<Self>, owner: &str) -> Result<WorkPermit, axum::response::Response> {
        let mut counts = self.counts.lock().map_err(|_| crate::rate_limit::rate_limited(1))?;
        if counts.total >= MAX_WORK
            || counts.owners.get(owner).copied().unwrap_or(0) >= MAX_WORK_PER_OWNER
        {
            return Err(crate::rate_limit::rate_limited(1));
        }
        *counts.owners.entry(owner.to_owned()).or_default() += 1;
        counts.total += 1;
        Ok(WorkPermit { limiter: self.clone(), owner: owner.to_owned() })
    }
}

impl WorkPermit {
    pub(crate) fn spawn<F, T>(self, job: F) -> tokio::task::JoinHandle<T>
    where F: FnOnce() -> T + Send + 'static, T: Send + 'static,
    {
        tokio::task::spawn_blocking(move || {
            let _permit = self;
            job()
        })
    }
}

impl Drop for WorkPermit {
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;

    #[test]
    fn capacity_is_shared_across_owners_and_reclaimed_on_drop() {
        let limiter = Arc::new(WorkLimiter::default());
        let mut permits = Vec::new();
        for owner in 0..4 {
            let id = format!("owner-{owner}");
            for _ in 0..2 { permits.push(limiter.acquire(&id).ok().unwrap()); }
            assert_eq!(limiter.acquire(&id).err().unwrap().status(), StatusCode::TOO_MANY_REQUESTS);
        }
        assert_eq!(limiter.acquire("extra").err().unwrap().status(), StatusCode::TOO_MANY_REQUESTS);
        drop(permits.pop());
        assert!(limiter.acquire("extra").is_ok());
        drop(permits);
        let counts = limiter.counts.lock().unwrap();
        assert_eq!(counts.total, 0);
        assert!(counts.owners.is_empty());
    }

    #[tokio::test]
    async fn cancelled_http_waiter_does_not_release_running_worker_capacity() {
        let limiter = Arc::new(WorkLimiter::default());
        let first = limiter.acquire("alice").ok().unwrap();
        let second = limiter.acquire("alice").ok().unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let handle = first.spawn(move || {
            let _ = started_tx.send(());
            // Bound test duration even if the parent assertion fails.
            let _ = release_rx.recv_timeout(std::time::Duration::from_secs(5));
        });
        let waiter = tokio::spawn(async move { handle.await.unwrap(); });
        started_rx.await.unwrap();
        waiter.abort();
        assert!(waiter.await.unwrap_err().is_cancelled());
        assert!(limiter.acquire("alice").is_err());
        release_tx.send(()).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                if let Ok(permit) = limiter.acquire("alice") { drop(permit); break; }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        }).await.unwrap();
        drop(second);
        assert_eq!(limiter.counts.lock().unwrap().total, 0);
    }

    #[tokio::test]
    async fn panic_releases_worker_permit() {
        let limiter = Arc::new(WorkLimiter::default());
        let permit = limiter.acquire("alice").ok().unwrap();
        let result = permit.spawn(|| panic!("disposable worker panic")).await;
        assert!(result.unwrap_err().is_panic());
        assert_eq!(limiter.counts.lock().unwrap().total, 0);
    }
}
