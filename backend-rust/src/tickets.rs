//! Short-lived, single-use, session-scoped WebSocket upgrade tickets.
use anyhow::{anyhow, bail, Result};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

const TTL: Duration = Duration::from_secs(30);
const MAX_PENDING: usize = 256;

struct Ticket {
    expires: Instant,
    session_id: String,
    terminal_type: String,
    connection_id: Option<String>,
}

#[derive(Default)]
pub struct Tickets {
    pending: Mutex<HashMap<String, Ticket>>,
}

impl Tickets {
    pub fn issue(&self, session_id: &str, terminal_type: &str, connection_id: Option<&str>) -> Result<String> {
        if !crate::terminal::valid_session_id(session_id) {
            bail!("Invalid terminal session id");
        }
        match terminal_type {
            "local" if connection_id.is_none() => {}
            "ssh" if connection_id.is_some_and(crate::terminal::valid_session_id) => {}
            _ => bail!("Invalid terminal ticket scope"),
        }
        let mut pending = self.pending.lock().map_err(|_| anyhow!("Tickets poisoned"))?;
        pending.retain(|_, t| t.expires > Instant::now());
        if pending.len() >= MAX_PENDING {
            bail!("Maximum pending WebSocket tickets reached");
        }
        let token = Uuid::new_v4().to_string();
        pending.insert(token.clone(), Ticket {
            expires: Instant::now() + TTL,
            session_id: session_id.to_owned(),
            terminal_type: terminal_type.to_owned(),
            connection_id: connection_id.map(str::to_owned),
        });
        Ok(token)
    }

    pub fn consume(&self, token: &str, session_id: &str, terminal_type: &str, connection_id: Option<&str>) -> bool {
        if token.is_empty() {
            return false;
        }
        self.pending.lock().ok()
            .and_then(|mut pending| pending.remove(token))
            .is_some_and(|t| t.expires > Instant::now()
                && t.session_id == session_id
                && t.terminal_type == terminal_type
                && t.connection_id.as_deref() == connection_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_cannot_be_reused_or_cross_session_boundaries() {
        let store = Tickets::default();
        let token = store.issue("ssh-1", "ssh", Some("conn-1")).unwrap();
        assert!(!store.consume(&token, "ssh-2", "ssh", Some("conn-1")));
        assert!(!store.consume(&token, "ssh-1", "ssh", Some("conn-1")));
        let token = store.issue("ssh-1", "ssh", Some("conn-1")).unwrap();
        assert!(store.consume(&token, "ssh-1", "ssh", Some("conn-1")));
        assert!(!store.consume(&token, "ssh-1", "ssh", Some("conn-1")));
    }

    #[test]
    fn wrong_scope_is_rejected() {
        let store = Tickets::default();
        assert!(store.issue("terminal1", "ssh", None).is_err());
        assert!(store.issue("terminal1", "local", Some("conn")).is_err());
        assert!(store.issue("../etc", "local", None).is_err());
        let token = store.issue("terminal1", "local", None).unwrap();
        assert!(!store.consume(&token, "terminal1", "ssh", None));
    }
}
