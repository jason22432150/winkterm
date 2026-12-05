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
const MAX_PENDING_PER_OWNER: usize = 8;

#[derive(Debug)]
pub(crate) enum TicketIssueFailure {
    Capacity { retry_after: u64 },
    Unavailable,
}

impl std::fmt::Display for TicketIssueFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Capacity { .. } => f.write_str("Pending WebSocket ticket capacity reached"),
            Self::Unavailable => f.write_str("WebSocket ticket registry unavailable"),
        }
    }
}

impl std::error::Error for TicketIssueFailure {}

fn retry_after(expiry: Instant, now: Instant) -> u64 {
    let remaining = expiry.saturating_duration_since(now);
    (remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0)).max(1)
}

struct Ticket {
    expires: Instant,
    session_id: String,
    terminal_type: String,
    connection_id: Option<String>,
    vnc_port: Option<u16>,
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
        self.issue_inner(session_id, terminal_type, connection_id, None, None)
    }

    pub fn issue_for(
        &self, session_id: &str, terminal_type: &str, connection_id: Option<&str>,
        owner_id: &str, credential_digest: [u8; 32],
    ) -> Result<String> {
        if owner_id.is_empty() || owner_id.len() > 64 {
            bail!("Invalid ticket owner");
        }
        self.issue_inner(session_id, terminal_type, connection_id, None,
            Some((owner_id, credential_digest)))
    }

    /// Internal capability foundation; no HTTP issuer or VNC transport yet.
    /// Callers must authorize the current owner, SSH connection and target
    /// port before issuance, and revalidate all of them before use.
    pub fn issue_vnc_for(
        &self, session_id: &str, connection_id: &str, port: u16,
        owner_id: &str, credential_digest: [u8; 32],
    ) -> Result<String> {
        if owner_id.is_empty() || owner_id.len() > 64 {
            bail!("Invalid ticket owner");
        }
        self.issue_inner(session_id, "vnc", Some(connection_id), Some(port),
            Some((owner_id, credential_digest)))
    }

    fn issue_inner(
        &self, session_id: &str, terminal_type: &str, connection_id: Option<&str>,
        vnc_port: Option<u16>, owner: Option<(&str, [u8; 32])>,
    ) -> Result<String> {
        if !crate::terminal::valid_session_id(session_id) {
            bail!("Invalid terminal session id");
        }
        match terminal_type {
            "local" if connection_id.is_none() && vnc_port.is_none() => {}
            "chat" if session_id == "chat" && connection_id.is_none() && owner.is_some() && vnc_port.is_none() => {}
            "ssh" if connection_id.is_some_and(crate::terminal::valid_session_id) && vnc_port.is_none() => {}
            // Initial personal-use policy: conventional RFB display ports.
            // Do not turn this capability into a general TCP forwarding API.
            "vnc" if connection_id.is_some_and(crate::terminal::valid_session_id)
                && owner.is_some() && vnc_port.is_some_and(|p| (5900..=5999).contains(&p)) => {}
            _ => bail!("Invalid terminal ticket scope"),
        }
        let mut pending = self.pending.lock().map_err(|_| TicketIssueFailure::Unavailable)?;
        let now = Instant::now();
        pending.retain(|_, t| t.expires > now);
        // Count by owner, not token digest or session scope. A rotating
        // credential must not create a second independent capacity pool.
        // The legacy unbound helper shares its own bounded pool.
        let owner_id = owner.as_ref().map(|(id, _)| *id);
        let owned = pending.values().filter(|t| t.owner_id.as_deref() == owner_id);
        let mut owner_retry = 0;
        if owned.clone().count() >= MAX_PENDING_PER_OWNER {
            owner_retry = owned.map(|t| retry_after(t.expires, now)).min().unwrap_or(TTL.as_secs());
        }
        let mut global_retry = 0;
        if pending.len() >= MAX_PENDING {
            global_retry = pending.values().map(|t| retry_after(t.expires, now)).min().unwrap_or(TTL.as_secs());
        }
        let wait = owner_retry.max(global_retry);
        if wait > 0 {
            return Err(TicketIssueFailure::Capacity { retry_after: wait }.into());
        }
        // Do not silently replace an existing live capability on collision.
        let token = Uuid::new_v4().to_string();
        if pending.contains_key(&token) {
            return Err(TicketIssueFailure::Unavailable.into());
        }
        pending.insert(token.clone(), Ticket {
            expires: now + TTL,
            session_id: session_id.to_owned(),
            terminal_type: terminal_type.to_owned(),
            connection_id: connection_id.map(str::to_owned),
            vnc_port,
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

    pub(crate) fn purge_generation(&self, owner: &str, digest: &[u8; 32]) -> Result<usize> {
        let mut pending = self.pending.lock().map_err(|_| anyhow!("Tickets poisoned"))?;
        let before = pending.len();
        pending.retain(|_, ticket| !(ticket.owner_id.as_deref() == Some(owner)
            && ticket.credential_digest.as_ref() == Some(digest)));
        Ok(before - pending.len())
    }

    /// Remove an exact ticket issued during an authorization-change race.
    /// A failed cleanup never authorizes the ticket: upgrades revalidate
    /// the original credential digest independently.
    pub(crate) fn discard(&self, token: &str) -> Result<()> {
        self.pending.lock().map_err(|_| anyhow!("Tickets poisoned"))?.remove(token);
        Ok(())
    }

    pub fn consume(&self, token: &str, session_id: &str, terminal_type: &str, connection_id: Option<&str>) -> bool {
        self.take(token, session_id, terminal_type, connection_id, None)
            .is_some_and(|t| t.owner_id.is_none())
    }

    /// Production WebSockets only accept identity-bound tickets.
    /// The caller MUST revalidate the credential digest against the current
    /// SQLite override before starting or continuing the socket.
    pub fn consume_for(
        &self, token: &str, session_id: &str, terminal_type: &str, connection_id: Option<&str>,
    ) -> Option<TicketClaim> {
        let ticket = self.take(token, session_id, terminal_type, connection_id, None)?;
        Some(TicketClaim {
            owner_id: ticket.owner_id?,
            credential_digest: ticket.credential_digest?,
        })
    }

    /// Only the VNC-specific consumer may redeem a port-bound capability.
    /// A mismatch consumes the ticket just like other WebSocket scopes.
    /// The claim is not proof of current authorization.
    pub fn consume_vnc_for(
        &self, token: &str, session_id: &str, connection_id: &str, port: u16,
    ) -> Option<TicketClaim> {
        let ticket = self.take(token, session_id, "vnc", Some(connection_id), Some(port))?;
        Some(TicketClaim {
            owner_id: ticket.owner_id?,
            credential_digest: ticket.credential_digest?,
        })
    }

    fn take(&self, token: &str, session_id: &str, terminal_type: &str,
            connection_id: Option<&str>, vnc_port: Option<u16>) -> Option<Ticket> {
        // Production tickets are UUID v4 strings. Do not retain or hash
        // arbitrary long user-controlled query values in the registry.
        if token.len() != 36 { return None; }
        let mut pending = self.pending.lock().ok()?;
        let now = Instant::now();
        pending.retain(|_, t| t.expires > now);
        let ticket = pending.remove(token)?;
        if ticket.expires > now
            && ticket.session_id == session_id
            && ticket.terminal_type == terminal_type
            && ticket.connection_id.as_deref() == connection_id
            && ticket.vnc_port == vnc_port {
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

#[cfg(test)]
mod capacity_tests {
    use super::*;

    fn capacity_error(error: anyhow::Error) -> u64 {
        match error.downcast_ref::<TicketIssueFailure>() {
            Some(TicketIssueFailure::Capacity { retry_after }) => *retry_after,
            other => panic!("Expected ticket capacity error, got {other:?}"),
        }
    }

    #[test]
    fn owner_capacity_shared_across_scopes_and_tokens_and_released_on_consume() {
        let tickets = Tickets::default();
        let mut issued = Vec::new();
        for i in 0..MAX_PENDING_PER_OWNER {
            issued.push(tickets.issue_for(&format!("local-{i}"), "local", None, "alice", [i as u8;32]).unwrap());
        }
        let retry = capacity_error(tickets.issue_for("extra", "local", None, "alice", [99;32]).unwrap_err());
        assert!((1..=30).contains(&retry));
        let other = tickets.issue_for("extra", "local", None, "bob", [99;32]).unwrap();
        assert!(tickets.consume_for(&issued[0], "local-0", "local", None).is_some());
        assert!(tickets.consume_for(&issued[0], "local-0", "local", None).is_none());
        tickets.issue_for("extra", "local", None, "alice", [99;32]).unwrap();
        assert!(tickets.issue_for("extra", "local", None, "alice", [99;32]).is_err());
        assert_eq!(tickets.purge_owner("alice").unwrap(), MAX_PENDING_PER_OWNER);
        assert!(tickets.consume_for(&other, "extra", "local", None).is_some());
        assert!(tickets.issue_for("extra", "local", None, "alice", [99;32]).is_ok());
    }

    #[test]
    fn expiry_and_global_capacity_do_not_evict_live_tickets() {
        let tickets = Tickets::default();
        let mut first = None;
        for owner in 0..(MAX_PENDING / MAX_PENDING_PER_OWNER) {
            for i in 0..MAX_PENDING_PER_OWNER {
                let token = tickets.issue_for("local-1", "local", None, &format!("owner-{owner}"), [i as u8;32]).unwrap();
                if first.is_none() { first = Some(token); }
            }
        }
        let retry = capacity_error(tickets.issue_for("local-1", "local", None, "another", [1;32]).unwrap_err());
        assert!((1..=30).contains(&retry));
        let first = first.unwrap();
        {
            let mut pending = tickets.pending.lock().unwrap();
            assert_eq!(pending.len(), MAX_PENDING);
            pending.get_mut(&first).unwrap().expires = Instant::now();
        }
        let added = tickets.issue_for("local-1", "local", None, "another", [1;32]).unwrap();
        assert!(tickets.consume_for(&first, "local-1", "local", None).is_none());
        assert!(tickets.consume_for(&added, "local-1", "local", None).is_some());
        assert_eq!(tickets.pending.lock().unwrap().len(), MAX_PENDING - 1);
    }

    #[test]
    fn concurrent_issuance_never_exceeds_owner_capacity() {
        use std::sync::{Arc, Barrier};
        let tickets = Arc::new(Tickets::default());
        let barrier = Arc::new(Barrier::new(16));
        let workers: Vec<_> = (0..16).map(|_| {
            let tickets = tickets.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                tickets.issue_for("local-1", "local", None, "alice", [1;32]).is_ok()
            })
        }).collect();
        let successes = workers.into_iter().map(|w| w.join().unwrap()).filter(|ok| *ok).count();
        assert_eq!(successes, MAX_PENDING_PER_OWNER);
        assert_eq!(tickets.pending.lock().unwrap().len(), MAX_PENDING_PER_OWNER);
    }

    #[tokio::test]
    async fn actual_ticket_api_capacity_returns_429_and_no_store() {
        use crate::{config::{Config, parse_rbac_accounts}, storage::Store,
            server::{router, AppState}, terminal::Sessions, ssh_terminal::RemoteSessions,
            sftp_chunk::UploadRegistry};
        use axum::{body::{Body, to_bytes}, http::{Request, StatusCode, header}};
        use std::sync::Arc;
        use tower::ServiceExt;
        let alice = "a".repeat(40);
        let bob = "b".repeat(40);
        let config = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(),
            access_key: String::new(),
            allowed_origins: vec!["http://127.0.0.1:3000".into()],
            database_path: std::path::PathBuf::new(),
            rbac_accounts: Some(parse_rbac_accounts(&serde_json::json!([
                {"id":"alice","role":"admin","token":alice},
                {"id":"bob","role":"admin","token":bob}
            ]).to_string()).unwrap()),
        });
        let tickets = Arc::new(Tickets::default());
        let app = router(AppState {
            config, store: Arc::new(Store::in_memory().unwrap()),
            sessions: Arc::new(Sessions::default()), ssh_sessions: Arc::new(RemoteSessions::default()),
            upload_sessions: Arc::new(UploadRegistry::default()), tickets: tickets.clone(),
        });
        let request = |token: &str| Request::post("/api/auth/ws-ticket")
            .header("content-type", "application/json").header("x-access-key", token)
            .header("origin", "http://127.0.0.1:3000")
            .body(Body::from(r#"{"session_id":"local-1","terminal_type":"local"}"#)).unwrap();
        let mut issued = Vec::new();
        for _ in 0..MAX_PENDING_PER_OWNER {
            let response = app.clone().oneshot(request(&alice)).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            let data: serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
            issued.push(data["ticket"].as_str().unwrap().to_owned());
        }
        let response = app.clone().oneshot(request(&alice)).await.unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!((1..=30).contains(&response.headers()[header::RETRY_AFTER].to_str().unwrap().parse::<u64>().unwrap()));
        assert_eq!(app.clone().oneshot(request(&bob)).await.unwrap().status(), StatusCode::OK);
        assert!(tickets.consume_for(&issued[0], "local-1", "local", None).is_some());
        assert_eq!(app.oneshot(request(&alice)).await.unwrap().status(), StatusCode::OK);
    }
}

#[cfg(test)]
mod generation_tests {
    use super::*;

    #[test]
    fn delayed_generation_purge_preserves_new_and_other_owner_tickets() {
        let tickets = Tickets::default();
        let old = tickets.issue_for("local", "local", None, "alice", [1;32]).unwrap();
        let new = tickets.issue_for("local", "local", None, "alice", [2;32]).unwrap();
        let other = tickets.issue_for("local", "local", None, "bob", [1;32]).unwrap();
        assert_eq!(tickets.purge_generation("alice", &[1;32]).unwrap(), 1);
        assert!(tickets.consume_for(&old, "local", "local", None).is_none());
        assert!(tickets.consume_for(&new, "local", "local", None).is_some());
        assert!(tickets.consume_for(&other, "local", "local", None).is_some());
    }
}

#[cfg(test)]
mod chat_ticket_tests {
    use super::*;
    #[test]
    fn chat_scope_is_identity_bound_and_not_a_terminal_ticket() {
        let tickets = Tickets::default();
        assert!(tickets.issue("chat", "chat", None).is_err());
        assert!(tickets.issue_for("other", "chat", None, "alice", [1;32]).is_err());
        assert!(tickets.issue_for("chat", "chat", Some("conn"), "alice", [1;32]).is_err());
        let token = tickets.issue_for("chat", "chat", None, "alice", [1;32]).unwrap();
        assert!(tickets.consume_for(&token, "chat", "local", None).is_none());
        let token = tickets.issue_for("chat", "chat", None, "alice", [1;32]).unwrap();
        assert_eq!(tickets.consume_for(&token, "chat", "chat", None).unwrap().owner_id, "alice");
        assert!(tickets.consume_for(&token, "chat", "chat", None).is_none());
    }
}

#[cfg(test)]
mod vnc_ticket_tests {
    use super::*;

    #[test]
    fn vnc_claim_is_single_use_and_bound_to_exact_target() {
        let tickets = Tickets::default();
        let issue = || tickets.issue_vnc_for("vnc-1", "conn-1", 5901, "alice", [7; 32]).unwrap();
        let token = issue();
        let claim = tickets.consume_vnc_for(&token, "vnc-1", "conn-1", 5901).unwrap();
        assert_eq!(claim.owner_id, "alice");
        assert_eq!(claim.credential_digest, [7; 32]);
        assert!(tickets.consume_vnc_for(&token, "vnc-1", "conn-1", 5901).is_none());
        for (session, connection, port) in [
            ("vnc-2", "conn-1", 5901), ("vnc-1", "conn-2", 5901),
            ("vnc-1", "conn-1", 5902),
        ] {
            let token = issue();
            assert!(tickets.consume_vnc_for(&token, session, connection, port).is_none());
            assert!(tickets.consume_vnc_for(&token, "vnc-1", "conn-1", 5901).is_none());
        }
    }

    #[test]
    fn vnc_scope_cannot_be_issued_or_redeemed_by_generic_helpers() {
        let tickets = Tickets::default();
        assert!(tickets.issue("vnc-1", "vnc", Some("conn-1")).is_err());
        assert!(tickets.issue_for("vnc-1", "vnc", Some("conn-1"), "alice", [7; 32]).is_err());
        for scope in ["vnc", "ssh", "local", "chat"] {
            let token = tickets.issue_vnc_for("vnc-1", "conn-1", 5901, "alice", [7; 32]).unwrap();
            assert!(tickets.consume_for(&token, "vnc-1", scope, Some("conn-1")).is_none());
            assert!(tickets.consume_vnc_for(&token, "vnc-1", "conn-1", 5901).is_none());
        }
        let token = tickets.issue_for("vnc-1", "ssh", Some("conn-1"), "alice", [7; 32]).unwrap();
        assert!(tickets.consume_vnc_for(&token, "vnc-1", "conn-1", 5901).is_none());
    }

    #[test]
    fn vnc_rejects_invalid_scope_and_port() {
        let tickets = Tickets::default();
        for port in [0, 22, 5899, 6000, 65535] {
            assert!(tickets.issue_vnc_for("vnc-1", "conn-1", port, "alice", [7; 32]).is_err());
        }
        for (session, connection, owner) in [("../bad", "conn-1", "alice"),
            ("vnc-1", "../bad", "alice"), ("vnc-1", "conn-1", "")] {
            assert!(tickets.issue_vnc_for(session, connection, 5901, owner, [7; 32]).is_err());
        }
        for port in [5900, 5999] {
            assert!(tickets.issue_vnc_for("vnc-1", "conn-1", port, "alice", [7; 32]).is_ok());
        }
    }

    #[test]
    fn vnc_shares_capacity_expiry_and_credential_revocation() {
        let tickets = Tickets::default();
        let old = tickets.issue_vnc_for("vnc-1", "conn-1", 5901, "alice", [7; 32]).unwrap();
        let new = tickets.issue_vnc_for("vnc-1", "conn-1", 5901, "alice", [8; 32]).unwrap();
        let bob = tickets.issue_vnc_for("vnc-1", "conn-1", 5901, "bob", [7; 32]).unwrap();
        assert_eq!(tickets.purge_generation("alice", &[7; 32]).unwrap(), 1);
        assert!(tickets.consume_vnc_for(&old, "vnc-1", "conn-1", 5901).is_none());
        for _ in 1..MAX_PENDING_PER_OWNER {
            tickets.issue_for("ssh-1", "ssh", Some("conn-1"), "alice", [8; 32]).unwrap();
        }
        assert!(matches!(tickets.issue_vnc_for("vnc-1", "conn-1", 5901, "alice", [9; 32])
            .unwrap_err().downcast_ref::<TicketIssueFailure>(), Some(TicketIssueFailure::Capacity { .. })));
        assert_eq!(tickets.purge_owner("alice").unwrap(), MAX_PENDING_PER_OWNER);
        assert!(tickets.consume_vnc_for(&new, "vnc-1", "conn-1", 5901).is_none());
        assert_eq!(tickets.consume_vnc_for(&bob, "vnc-1", "conn-1", 5901).unwrap().owner_id, "bob");
        let expired = tickets.issue_vnc_for("vnc-1", "conn-1", 5901, "alice", [8; 32]).unwrap();
        tickets.pending.lock().unwrap().get_mut(&expired).unwrap().expires = Instant::now();
        assert!(tickets.consume_vnc_for(&expired, "vnc-1", "conn-1", 5901).is_none());
    }
}
