//! Standalone VNC SSH transport. No listener or browser API in this slice.
//! Run blocking connection setup on an admitted worker, not a Tokio reactor.
use crate::{
    auth::ApiLease, config::Role, ssh::{SshTarget, VerifiedSshSession},
    storage::Store, vault::CredentialInfo,
};
use anyhow::{anyhow, bail, Result};

/// The transport and its sole channel have the same lifetime. Dropping the
/// handle abandons the dedicated SSH connection; never reuse a partial
/// libssh2 request on a terminal session.
#[allow(dead_code)] // Used by the next VNC actor slice and native fixture.
pub(crate) struct VncTunnel {
    pub(crate) channel: ssh2::Channel,
    pub(crate) ssh: VerifiedSshSession,
    info: CredentialInfo,
}

pub(crate) fn same_record(a: &CredentialInfo, b: &CredentialInfo) -> bool {
    a.id == b.id && a.owner_id == b.owner_id && a.label == b.label
        && a.host == b.host && a.port == b.port && a.username == b.username
        && a.auth_type == b.auth_type
}

fn saved_info(store: &Store, owner: &str, id: &str) -> Result<CredentialInfo> {
    let info = store.list_ssh_credentials(owner)?.into_iter()
        .find(|info| info.id == id && info.owner_id == owner)
        .ok_or_else(|| anyhow!("VNC credential unavailable"))?;
    info.validate()?;
    Ok(info)
}

#[allow(dead_code)]
impl VncTunnel {
    /// Metadata/lease revalidation during the dedicated transport lifetime.
    /// No database lock remains held when the caller performs SSH I/O.
    pub(crate) fn revalidate(&self, store: &Store, lease: &ApiLease) -> Result<()> {
        lease.check_role(Role::Operator)?;
        let current = saved_info(store, lease.owner_id(), &self.info.id)?;
        if !same_record(&self.info, &current) { bail!("VNC credential changed"); }
        lease.check_role(Role::Operator)
    }

    /// Requires an original identity-bound lease and a live cancellation
    /// check. Future upgrade handler must consume the exact VNC ticket and
    /// reserve worker/socket capacity before calling this method.
    pub(crate) fn connect_checked(
        store: &Store, lease: &ApiLease, credential_id: &str, port: u16,
        active: &dyn Fn() -> bool,
    ) -> Result<Self> {
        Self::connect_bound_checked(store, lease, credential_id, port, None, active)
    }

    pub(crate) fn connect_bound_checked(
        store: &Store, lease: &ApiLease, credential_id: &str, port: u16,
        expected: Option<&CredentialInfo>, active: &dyn Fn() -> bool,
    ) -> Result<Self> {
        if !(5900..=5999).contains(&port) || uuid::Uuid::parse_str(credential_id).is_err() {
            bail!("Invalid VNC scope");
        }
        let authorize = || -> Result<()> {
            if !active() { bail!("VNC connection cancelled"); }
            lease.check_role(Role::Operator)?;
            if !active() { bail!("VNC connection cancelled"); }
            Ok(())
        };
        authorize()?;
        let info = saved_info(store, lease.owner_id(), credential_id)?;
        if expected.is_some_and(|expected| !same_record(expected, &info)) { bail!("VNC credential changed"); }
        let recheck = || -> Result<()> {
            authorize()?;
            let current = saved_info(store, lease.owner_id(), credential_id)?;
            if !same_record(&info, &current) { bail!("VNC credential changed"); }
            authorize()
        };
        let target = SshTarget { host: info.host.clone(), port: info.port };
        let credential = store.load_ssh_credential(
            lease.owner_id(), credential_id, &target, &info.username,
        )?.ok_or_else(|| anyhow!("VNC credential unavailable"))?;
        credential.validate()?;
        recheck()?;
        // Host-key pinning must succeed before any secret is sent.
        let ssh = VerifiedSshSession::connect(target, store)?;
        recheck()?;
        ssh.authenticate(&info.username, &credential)?;
        drop(credential);
        recheck()?;
        let channel = ssh.open_vnc_channel(port)?;
        recheck()?;
        Ok(Self { channel, ssh, info })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{auth::Principal, config::Config, ssh::{SshCredential, probe_host},
        vault::VaultKey};
    use sha2::{Digest, Sha256};
    use std::{sync::Arc, io::{Read, Write}, net::TcpListener, time::{Duration, Instant}};
    use zeroize::Zeroizing;

    fn fixture() -> (Arc<Store>, Arc<Config>) {
        let store = Arc::new(Store::in_memory().unwrap());
        store.enable_vault(VaultKey::from_bytes([42; 32])).unwrap();
        let cfg = Arc::new(Config {
            bind: "127.0.0.1:0".parse().unwrap(),
            access_key: String::new(), allowed_origins: vec![],
            database_path: ":memory:".into(),
            rbac_accounts: Some(crate::config::parse_rbac_accounts(&serde_json::json!([
                {"id":"alice","role":"operator","token":"a".repeat(40)},
                {"id":"bob","role":"admin","token":"b".repeat(40)}
            ]).to_string()).unwrap()),
        });
        (store, cfg)
    }

    fn lease(store: &Arc<Store>, cfg: &Arc<Config>, owner: &str) -> ApiLease {
        let (role, token) = if owner == "alice" { (Role::Operator, "a".repeat(40)) }
            else { (Role::Admin, "b".repeat(40)) };
        ApiLease::new(cfg.clone(), store.clone(), &Principal { id: owner.into(), role },
            Sha256::digest(token.as_bytes()).into(), Role::Operator)
    }

    fn save(store: &Store, password: String) -> String {
        let info = CredentialInfo {
            id: uuid::Uuid::new_v4().to_string(), owner_id: "alice".into(),
            label: "VNC fixture".into(), host: "127.0.0.1".into(), port: 23222,
            username: "winktermtest".into(), auth_type: "password".into(),
        };
        store.save_ssh_credential(&info, &SshCredential::Password(Zeroizing::new(password))).unwrap();
        info.id
    }

    #[test]
    fn vnc_rejects_invalid_cancelled_foreign_or_deleted_scope_before_dial() {
        let (store, cfg) = fixture();
        let id = save(&store, "fixture-password".into());
        let alice = lease(&store, &cfg, "alice");
        let bob = lease(&store, &cfg, "bob");
        assert!(VncTunnel::connect_checked(&store, &alice, &id, 22, &|| panic!("invalid port admitted")).is_err());
        assert!(VncTunnel::connect_checked(&store, &alice, &id, 5901, &|| false).is_err());
        assert!(VncTunnel::connect_checked(&store, &bob, &id, 5901, &|| true).is_err());
        assert!(store.delete_ssh_credential("alice", &id).unwrap());
        assert!(VncTunnel::connect_checked(&store, &alice, &id, 5901, &|| true).is_err());
    }

    #[test]
    fn real_verified_vnc_direct_tcpip_round_trip() {
        if std::env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") { return; }
        let password = std::env::var("WINKTERM_SSH_E2E_PASSWORD").unwrap();
        let expected = std::env::var("WINKTERM_SSH_E2E_FINGERPRINT").unwrap();
        let (store, cfg) = fixture();
        let id = save(&store, password);
        let alice = lease(&store, &cfg, "alice");
        let target = SshTarget { host: "127.0.0.1".into(), port: 23222 };
        let observed = probe_host(target).unwrap();
        assert_eq!(observed.fingerprint_sha256, expected);
        let listener = (5900..=5999).find_map(|port| TcpListener::bind(("127.0.0.1", port)).ok())
            .expect("No free VNC fixture port");
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        assert!(VncTunnel::connect_checked(&store, &alice, &id, port, &|| true).is_err());
        // Unknown host must not open the remote loopback channel.
        assert_eq!(listener.accept().err().unwrap().kind(), std::io::ErrorKind::WouldBlock);
        store.pin_ssh_host_key(&observed).unwrap();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(15);
            let mut peer = loop {
                match listener.accept() {
                    Ok((peer, _)) => break peer,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                        std::thread::sleep(Duration::from_millis(10)),
                    Err(e) => panic!("Fixture accept failed: {e}"),
                }
            };
            peer.set_nonblocking(false).unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            peer.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            peer.write_all(b"RFB 003.008\n").unwrap();
            let mut response = [0u8; 12];
            peer.read_exact(&mut response).unwrap();
            assert_eq!(&response, b"RFB 003.008\n");
            peer.write_all(&[0, 255, 1, 128, 10]).unwrap();
        });
        let mut tunnel = VncTunnel::connect_checked(&store, &alice, &id, port, &|| true).unwrap();
        let mut banner = [0u8; 12];
        tunnel.channel.read_exact(&mut banner).unwrap();
        assert_eq!(&banner, b"RFB 003.008\n");
        tunnel.channel.write_all(&banner).unwrap();
        tunnel.channel.flush().unwrap();
        let mut binary = [0u8; 5];
        tunnel.channel.read_exact(&mut binary).unwrap();
        assert_eq!(binary, [0, 255, 1, 128, 10]);
        drop(tunnel);
        server.join().unwrap();
    }
    #[tokio::test]
    async fn real_vnc_actor_binary_round_trip_and_credential_revocation() {
        if std::env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") { return; }
        use crate::{vnc_actor::VncActor, vnc_limit::VncLimiter, work_limit::WorkLimiter};
        let password = std::env::var("WINKTERM_SSH_E2E_PASSWORD").unwrap();
        let expected = std::env::var("WINKTERM_SSH_E2E_FINGERPRINT").unwrap();
        let (store, cfg) = fixture();
        let id = save(&store, password);
        let alice = lease(&store, &cfg, "alice");
        let observed = probe_host(SshTarget { host: "127.0.0.1".into(), port: 23222 }).unwrap();
        assert_eq!(observed.fingerprint_sha256, expected);
        store.pin_ssh_host_key(&observed).unwrap();
        let listener = (5900..=5999).find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok()).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let peer = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(15);
            let mut tcp = loop {
                match listener.accept() {
                    Ok((tcp, _)) => break tcp,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                        std::thread::sleep(Duration::from_millis(10)),
                    Err(e) => panic!("Fixture accept failed: {e}"),
                }
            };
            tcp.set_nonblocking(false).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            tcp.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            tcp.write_all(b"RFB 003.008\n").unwrap();
            let mut input = [0; 4];
            tcp.read_exact(&mut input).unwrap();
            assert_eq!(input, [0, 255, 128, 1]);
            tcp.write_all(&[8, 0, 255, 9]).unwrap();
            let mut tail = [0; 1];
            assert_eq!(tcp.read(&mut tail).unwrap(), 0, "Revoked tunnel remained open");
        });
        let limiter = Arc::new(VncLimiter::default());
        let work = Arc::new(WorkLimiter::default());
        let permit = limiter.acquire("alice", "desktop-1").ok().unwrap();
        let held = limiter.acquire("alice", "desktop-2").ok().unwrap();
        let work1 = work.acquire("alice").ok().unwrap();
        let work2 = work.acquire("alice").ok().unwrap();
        let expected = saved_info(&store, "alice", &id).unwrap();
        let mut actor = VncActor::start(permit, store.clone(), alice, expected, port);
        assert!(tokio::time::timeout(Duration::from_secs(20), actor.ready()).await.unwrap());
        assert!(limiter.acquire("alice", "desktop-1").is_err());
        assert!(limiter.acquire("alice", "desktop-3").is_err());
        assert!(work.acquire("alice").is_err());
        drop((work1, work2));
        assert!(work.acquire("alice").is_ok());
        async fn read_exact(actor: &mut VncActor, expected: &[u8]) {
            let mut bytes = Vec::new();
            while bytes.len() < expected.len() {
                bytes.extend(tokio::time::timeout(Duration::from_secs(5), actor.recv()).await.unwrap().unwrap());
            }
            assert_eq!(bytes, expected);
        }
        read_exact(&mut actor, b"RFB 003.008\n").await;
        actor.send(&[0, 255, 128, 1]).unwrap();
        read_exact(&mut actor, &[8, 0, 255, 9]).await;
        assert!(store.delete_ssh_credential("alice", &id).unwrap());
        assert!(tokio::time::timeout(Duration::from_secs(8), actor.recv()).await.unwrap().is_none());
        tokio::time::timeout(Duration::from_secs(8), actor.finish()).await.unwrap().unwrap();
        assert!(limiter.acquire("alice", "desktop-1").is_ok());
        drop(held);
        peer.join().unwrap();
    }

    #[tokio::test]
    async fn real_vnc_actor_stalled_output_reclaims_capacity() {
        if std::env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") { return; }
        use crate::{vnc_actor::VncActor, vnc_limit::VncLimiter};
        let (store, cfg) = fixture();
        let id = save(&store, std::env::var("WINKTERM_SSH_E2E_PASSWORD").unwrap());
        let alice = lease(&store, &cfg, "alice");
        let observed = probe_host(SshTarget { host: "127.0.0.1".into(), port: 23222 }).unwrap();
        assert_eq!(observed.fingerprint_sha256, std::env::var("WINKTERM_SSH_E2E_FINGERPRINT").unwrap());
        store.pin_ssh_host_key(&observed).unwrap();
        let listener = (5900..=5999).find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok()).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let (sent_tx, sent_rx) = tokio::sync::oneshot::channel();
        let peer = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(15);
            let mut tcp = loop {
                match listener.accept() {
                    Ok((tcp, _)) => break tcp,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                        std::thread::sleep(Duration::from_millis(10)),
                    Err(e) => panic!("Fixture accept failed: {e}"),
                }
            };
            tcp.set_nonblocking(false).unwrap();
            tcp.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
            // Twice the actor's 256 KiB output queue; remain open and
            // wait for actual remote disconnect, not synthetic EOF.
            tcp.write_all(&vec![0xA5; 512 * 1024]).unwrap();
            sent_tx.send(()).unwrap();
            let mut byte = [0; 1];
            assert_eq!(tcp.read(&mut byte).unwrap(), 0, "Stalled tunnel remained open");
        });
        let limiter = Arc::new(VncLimiter::default());
        let permit = limiter.acquire("alice", "slow-output").ok().unwrap();
        let expected = saved_info(&store, "alice", &id).unwrap();
        let mut actor = VncActor::start(permit, store, alice, expected, port);
        assert!(tokio::time::timeout(Duration::from_secs(20), actor.ready()).await.unwrap());
        tokio::time::timeout(Duration::from_secs(8), sent_rx).await.unwrap().unwrap();
        assert!(limiter.acquire("alice", "slow-output").is_err());
        // Do not receive output or stop the actor. The 5s queue stall
        // must close the worker autonomously and release its reservation.
        tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                if let Ok(permit) = limiter.acquire("alice", "slow-output") {
                    drop(permit);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }).await.unwrap();
        actor.finish().await.unwrap();
        peer.join().unwrap();
    }

}
