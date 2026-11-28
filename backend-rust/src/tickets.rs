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
    owner_id: Option<String>,
    credential_digest: Option<[u8; 32]>,
}

pub struct TicketClaim {
    pub owner_id: String,
    pub credential_digest: [u8; 32],
}

#[derive(Default)]
pub struct Tickets {
    pending: Mutex<HashMap<String, Ticket>>,
}

impl Tickets {
    pub fn issue(&self, session_id: &str, terminal_type: &str, connection_id: Option<&str>) -> Result<String> {
        self.issue_inner(session_id, terminal_type, connection_id, None)
    }

    pub fn issue_for(
        &self, session_id: &str, terminal_type: &str, connection_id: Option<&str>,
        owner_id: &str, credential_digest: [u8; 32],
    ) -> Result<String> {
        if owner_id.is_empty() || owner_id.len() > 64 {
            bail!("Invalid ticket owner");
        }
        self.issue_inner(session_id, terminal_type, connection_id,
            Some((owner_id, credential_digest)))
    }

    fn issue_inner(
        &self, session_id: &str, terminal_type: &str, connection_id: Option<&str>,
        owner: Option<(&str, [u8; 32])>,
    ) -> Result<String> {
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
            owner_id: owner.as_ref().map(|(id, _)| (*id).to_owned()),
            credential_digest: owner.map(|(_, hash)| hash),
        });
        Ok(token)
    }

    /// Remove outstanding single-use tickets for this user, including
    /// tickets issued before a rotation/revocation. This is defense in
    /// depth: every WebSocket upgrade must additionally validate the
    /// credential hash against current SQLite state.
    pub fn purge_owner(&self, owner: &str) -> Result<usize> {
        let mut pending = self.pending.lock()
            .map_err(|_| anyhow!("Tickets poisoned"))?;
        let before = pending.len();
        pending.retain(|_, ticket| ticket.owner_id.as_deref() != Some(owner));
        Ok(before - pending.len())
    }

    pub fn consume(&self, token: &str, session_id: &str, terminal_type: &str, connection_id: Option<&str>) -> bool {
        self.take(token, session_id, terminal_type, connection_id)
            .is_some_and(|t| t.owner_id.is_none())
    }

    /// Production WebSockets only accept identity-bound tickets.
    /// The caller MUST revalidate the credential digest against the current
    /// SQLite override before starting or continuing the socket.
    pub fn consume_for(
        &self, token: &str, session_id: &str, terminal_type: &str, connection_id: Option<&str>,
    ) -> Option<TicketClaim> {
        let ticket = self.take(token, session_id, terminal_type, connection_id)?;
        Some(TicketClaim {
            owner_id: ticket.owner_id?,
            credential_digest: ticket.credential_digest?,
        })
    }

    fn take(&self, token: &str, session_id: &str, terminal_type: &str,
            connection_id: Option<&str>) -> Option<Ticket> {
        if token.is_empty() { return None; }
        let ticket = self.pending.lock().ok()?.remove(token)?;
        if ticket.expires > Instant::now()
            && ticket.session_id == session_id
            && ticket.terminal_type == terminal_type
            && ticket.connection_id.as_deref() == connection_id {
            Some(ticket)
        } else {
            None
        }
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


#[cfg(test)]
mod credential_ticket_tests {
    use super::*;
    #[test]
    fn scoped_ticket_returns_credential_binding_once_only() {
        let tickets = Tickets::default();
        let hash = [0x5A; 32];
        let id = tickets.issue_for("ssh-alice", "ssh", Some("conn-alice"), "alice", hash).unwrap();
        let claim = tickets.consume_for(&id, "ssh-alice", "ssh", Some("conn-alice")).unwrap();
        assert_eq!(claim.owner_id, "alice");
        assert_eq!(claim.credential_digest, hash);
        assert!(tickets.consume_for(&id, "ssh-alice", "ssh", Some("conn-alice")).is_none());
        let id = tickets.issue_for("ssh-alice", "ssh", Some("conn-alice"), "alice", hash).unwrap();
        assert!(!tickets.consume(&id, "ssh-alice", "ssh", Some("conn-alice")));
    }

    #[test]
    fn legacy_unscoped_ticket_cannot_upgrade_a_production_socket() {
        let tickets = Tickets::default();
        let token = tickets.issue("pty-1", "local", None).unwrap();
        assert!(tickets.consume_for(&token, "pty-1", "local", None).is_none());
    }
}


#[cfg(test)]
mod owner_purge_tests {
    use super::*;
    #[test]
    fn rotate_or_revoke_purges_only_target_accounts_pending_tickets() {
        let tickets = Tickets::default();
        let a = tickets.issue_for("ssh-a","ssh",Some("cap-a"),"alice",[1;32]).unwrap();
        let b = tickets.issue_for("ssh-b","ssh",Some("cap-b"),"bob",[2;32]).unwrap();
        let a2 = tickets.issue_for("ssh-a","ssh",Some("cap-a"),"alice",[1;32]).unwrap();
        assert_eq!(tickets.purge_owner("alice").unwrap(), 2);
        assert_eq!(tickets.purge_owner("alice").unwrap(), 0);
        assert!(tickets.consume_for(&a,"ssh-a","ssh",Some("cap-a")).is_none());
        assert!(tickets.consume_for(&a2,"ssh-a","ssh",Some("cap-a")).is_none());
        assert!(tickets.consume_for(&b,"ssh-b","ssh",Some("cap-b")).is_some());
    }
}
