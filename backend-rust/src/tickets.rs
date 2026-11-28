//! Short-lived, single-use tickets for authenticated WebSocket upgrades.
use anyhow::{anyhow, bail, Result};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

const TTL: Duration = Duration::from_secs(30);
const MAX_PENDING: usize = 256;

#[derive(Default)]
pub struct Tickets {
    pending: Mutex<HashMap<String, Instant>>,
}

impl Tickets {
    pub fn issue(&self) -> Result<String> {
        let mut pending = self.pending.lock().map_err(|_| anyhow!("Tickets poisoned"))?;
        pending.retain(|_, expiry| *expiry > Instant::now());
        if pending.len() >= MAX_PENDING {
            bail!("Maximum pending WebSocket tickets reached");
        }
        let token = Uuid::new_v4().to_string();
        pending.insert(token.clone(), Instant::now() + TTL);
        Ok(token)
    }

    pub fn consume(&self, ticket: &str) -> bool {
        if ticket.is_empty() {
            return false;
        }
        self.pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.remove(ticket))
            .is_some_and(|expiry| expiry > Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickets_can_only_be_used_once() {
        let store = Tickets::default();
        let token = store.issue().unwrap();
        assert!(!store.consume("not-a-token"));
        assert!(store.consume(&token));
        assert!(!store.consume(&token));
    }
}
