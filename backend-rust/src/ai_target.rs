//! Resolve a user-selected existing terminal; never spawn or execute.
//! Weak handles do not keep idle sessions alive. Name reuse cannot retarget.
use crate::{auth::ApiLease, config::Role, terminal::{Sessions, Terminal}, ssh_terminal::{RemoteSessions, RemoteTerminal}};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum TargetSpec {
    Local { session_id: String },
    Ssh { session_id: String, connection_id: String },
}
impl TargetSpec {
    pub(crate) fn session_id(&self) -> &str {
        match self { Self::Local { session_id } | Self::Ssh { session_id, .. } => session_id }
    }
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if !crate::terminal::valid_session_id(self.session_id()) { return Err("Invalid terminal target"); }
        if let Self::Ssh { connection_id, .. } = self {
            if !crate::terminal::valid_session_id(connection_id) { return Err("Invalid terminal target"); }
        }
        Ok(())
    }
}
#[derive(Clone)]
enum Handle {
    Local(Weak<Terminal>),
    Ssh(Weak<RemoteTerminal>),
}
#[derive(Clone)]
pub(crate) struct BoundTarget {
    pub(crate) spec: TargetSpec,
    pub(crate) instance: Uuid,
    handle: Handle,
}
impl BoundTarget {
    pub(crate) async fn resolve(spec: TargetSpec, lease: &ApiLease, sessions: &Sessions,
        remote: &RemoteSessions) -> Result<Self, &'static str>
    {
        spec.validate()?;
        let handle = match &spec {
            TargetSpec::Local { session_id } => {
                lease.check_role_async(Role::Admin).await.map_err(|_| "Terminal target unavailable")?;
                Handle::Local(Arc::downgrade(&sessions.get_existing(session_id).ok_or("Terminal target unavailable")?))
            }
            TargetSpec::Ssh { session_id, connection_id } => {
                lease.check_async().await.map_err(|_| "Terminal target unavailable")?;
                // Deliberately owner-only, including administrators.
                Handle::Ssh(Arc::downgrade(&remote.get_owned(session_id, connection_id, lease.owner_id(), false)
                    .ok_or("Terminal target unavailable")?))
            }
        };
        Ok(Self { spec, instance: Uuid::new_v4(), handle })
    }

    /// Immediate local-only handle identity check; caller separately checks
    /// the live administrator lease. No await between this and dispatch.
    pub(crate) fn local_handle_valid(&self, sessions: &Sessions) -> bool {
        match (&self.spec, &self.handle) {
            (TargetSpec::Local { session_id }, Handle::Local(original)) =>
                original.upgrade().zip(sessions.get_existing(session_id))
                    .is_some_and(|(a,b)| Arc::ptr_eq(&a,&b) && a.is_alive()),
            _ => false,
        }
    }

    /// Return only the original owned live actor. No administrator bypass.
    pub(crate) fn ssh_handle(&self, remote: &RemoteSessions, owner: &str) -> Option<Arc<RemoteTerminal>> {
        match (&self.spec, &self.handle) {
            (TargetSpec::Ssh { session_id, connection_id }, Handle::Ssh(original)) =>
                original.upgrade().zip(remote.get_owned(session_id, connection_id, owner, false))
                    .and_then(|(a,b)| (Arc::ptr_eq(&a,&b) && a.is_alive()).then_some(a)),
            _ => None,
        }
    }

    pub(crate) async fn valid(&self, lease: &ApiLease, sessions: &Sessions, remote: &RemoteSessions) -> bool {
        match (&self.spec, &self.handle) {
            (TargetSpec::Local { session_id }, Handle::Local(original)) => {
                if lease.check_role_async(Role::Admin).await.is_err() { return false; }
                original.upgrade().zip(sessions.get_existing(session_id))
                    .is_some_and(|(a,b)| Arc::ptr_eq(&a,&b) && a.is_alive())
            }
            (TargetSpec::Ssh { session_id, connection_id }, Handle::Ssh(original)) => {
                if lease.check_async().await.is_err() { return false; }
                original.upgrade().zip(remote.get_owned(session_id, connection_id, lease.owner_id(), false))
                    .is_some_and(|(a,b)| Arc::ptr_eq(&a,&b) && a.is_alive())
            }
            _ => false,
        }
    }
}
