//! Verified SSH host keys. A successful handshake is NOT a trusted connection:
//! trust must be confirmed against an independently obtained fingerprint.
//! No authentication or shell is allowed from an unpinned key.

use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ssh2::{Channel, Session, Sftp};
use crate::storage::Store;
use std::path::Path;
use zeroize::Zeroizing;
use std::{
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

fn default_ssh_port() -> u16 {
    22
}

#[derive(Clone, Debug, Deserialize)]
pub struct SshTarget {
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
}

impl SshTarget {
    pub fn validate(&self) -> Result<()> {
        let host = self.host.as_str();
        if self.port == 0 || host.is_empty() || host.len() > 253 || host.trim() != host {
            bail!("Invalid SSH host or port");
        }
        if host.contains(':') {
            host.parse::<std::net::Ipv6Addr>()
                .context("IPv6 SSH targets must be valid unbracketed addresses")?;
        } else {
            if host.starts_with('-') || host.ends_with('.') {
                bail!("Invalid SSH host name");
            }
            if !host.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_')) {
                bail!("Invalid SSH host name");
            }
        }
        Ok(())
    }

    pub fn canonical_host(&self) -> String {
        self.host.to_ascii_lowercase()
    }
}

/// The server's raw public host key remains private to the backend.
#[derive(Clone, Debug)]
pub struct ObservedHostKey {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint_sha256: String,
    pub public_key: Vec<u8>,
}

impl ObservedHostKey {
    pub fn from_key(host: String, port: u16, algorithm: String, public_key: Vec<u8>) -> Self {
        let digest = Sha256::digest(&public_key);
        Self {
            host,
            port,
            algorithm,
            fingerprint_sha256: format!("SHA256:{}", STANDARD_NO_PAD.encode(digest)),
            public_key,
        }
    }
}

/// Do the handshake, but never run authentication or commands in the probe.
fn handshake(target: SshTarget) -> Result<(Session, ObservedHostKey)> {
    target.validate()?;
    let host = target.canonical_host();
    let addrs = (host.as_str(), target.port)
        .to_socket_addrs()
        .context("Cannot resolve SSH host")?;
    let mut stream = None;
    for address in addrs.take(4) {
        if let Ok(tcp) = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            stream = Some(tcp);
            break;
        }
    }
    let stream = stream.ok_or_else(|| anyhow!("SSH host is unreachable"))?;
    stream.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;

    let mut session = Session::new().context("Cannot create SSH transport")?;
    session.set_timeout(5_000);
    session.set_tcp_stream(stream);
    session.handshake().context("SSH handshake failed")?;
    let (raw_key, key_type) = session.host_key().context("SSH host did not provide a key")?;
    if raw_key.is_empty() {
        bail!("SSH host key was empty");
    }
    let observed = ObservedHostKey::from_key(
        host,
        target.port,
        format!("{key_type:?}"),
        raw_key.to_vec(),
    );
    Ok((session, observed))
}

/// Read a fingerprint without trying to authenticate.
pub fn probe_host(target: SshTarget) -> Result<ObservedHostKey> {
    let (_, observed) = handshake(target)?;
    Ok(observed)
}

/// Fail closed for unknown or changed host keys before any credentials are sent.
pub fn require_trusted_host(store: &Store, observed: &ObservedHostKey) -> Result<()> {
    match store.check_ssh_host_key(observed)? {
        HostTrust::Trusted => Ok(()),
        HostTrust::Unknown => bail!("Untrusted SSH host: confirm the host-key fingerprint first"),
        HostTrust::Changed => bail!("SSH host key changed: connection refused"),
    }
}

/// Transient secrets are zeroized when they leave authentication scope.
/// Never serialize or print this enum in request logs.
pub enum SshCredential {
    Password(Zeroizing<String>),
    PrivateKey {
        pem: Zeroizing<String>,
        passphrase: Option<Zeroizing<String>>,
    },
}

impl SshCredential {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Password(p) if !p.is_empty() && p.len() <= 1024 => Ok(()),
            Self::PrivateKey { pem, passphrase } if !pem.is_empty()
                && pem.len() <= 64 * 1024
                && passphrase.as_ref().is_none_or(|p| p.len() <= 4096)
                && pem.contains("-----BEGIN ")
                && pem.contains("PRIVATE KEY-----") => Ok(()),
            _ => bail!("Invalid SSH authentication credentials"),
        }
    }
}

/// Native SSH transport; the object cannot be created until the host key has
/// been freshly validated against the pinned SQLite key.
pub struct VerifiedSshSession {
    session: Session,
}

impl VerifiedSshSession {
    pub fn connect(target: SshTarget, store: &Store) -> Result<Self> {
        let (session, observed) = handshake(target)?;
        require_trusted_host(store, &observed)?;
        Ok(Self { session })
    }

    pub fn authenticate_password(&self, username: &str, password: &str) -> Result<()> {
        validate_username(username)?;
        if password.is_empty() {
            bail!("SSH password cannot be empty");
        }
        self.session.userauth_password(username, password)
            .context("SSH password authentication failed")?;
        if !self.session.authenticated() {
            bail!("SSH authentication incomplete");
        }
        Ok(())
    }

    pub fn authenticate_key_file(
        &self,
        username: &str,
        private_key: &Path,
        passphrase: Option<&str>,
    ) -> Result<()> {
        validate_username(username)?;
        self.session.userauth_pubkey_file(username, None, private_key, passphrase)
            .context("SSH public key authentication failed")?;
        if !self.session.authenticated() {
            bail!("SSH authentication incomplete");
        }
        Ok(())
    }

    /// In-memory auth prevents remote clients from selecting arbitrary
    /// private-key file paths on the server.
    pub fn authenticate_key_memory(
        &self, username: &str, private_key: &str, passphrase: Option<&str>,
    ) -> Result<()> {
        validate_username(username)?;
        if private_key.is_empty() || private_key.len() > 64 * 1024 {
            bail!("Invalid SSH private key");
        }
        self.session.userauth_pubkey_memory(username, None, private_key, passphrase)
            .context("SSH in-memory key authentication failed")?;
        if !self.session.authenticated() {
            bail!("SSH authentication incomplete");
        }
        Ok(())
    }

    pub fn authenticate(&self, username: &str, credential: &SshCredential) -> Result<()> {
        credential.validate()?;
        match credential {
            SshCredential::Password(password) => self.authenticate_password(username, password),
            SshCredential::PrivateKey { pem, passphrase } => self.authenticate_key_memory(
                username, pem, passphrase.as_ref().map(|p| p.as_str())
            ),
        }
    }

    pub fn open_shell(&self, cols: u16, rows: u16) -> Result<Channel> {
        if !self.session.authenticated() {
            bail!("SSH authentication required before starting a shell");
        }
        if !(20..=500).contains(&cols) || !(5..=200).contains(&rows) {
            bail!("Invalid remote terminal dimensions");
        }
        let mut channel = self.session.channel_session()?;
        channel.request_pty("xterm-256color", None, Some((cols.into(), rows.into(), 0, 0)))?;
        channel.shell()?;
        Ok(channel)
    }

    /// Dedicated VNC transport only. The remote destination is fixed to
    /// loopback; never accept an arbitrary host or generic forwarding port.
    pub(crate) fn open_vnc_channel(&self, port: u16) -> Result<Channel> {
        if !self.session.authenticated() {
            bail!("SSH authentication required before opening VNC");
        }
        if !(5900..=5999).contains(&port) {
            bail!("Invalid VNC port");
        }
        self.session.channel_direct_tcpip("127.0.0.1", port, Some(("127.0.0.1", 0)))
            .context("Unable to open VNC SSH tunnel")
    }

    /// Must only be called after opening a channel; allows one dedicated actor
    /// to multiplex stdin, stdout and resize without blocking other Tokio tasks.
    pub fn set_nonblocking(&self) {
        self.session.set_blocking(false);
    }

    /// Standalone independent exec channel on an already verified and
    /// authenticated transport. Consumes the transport, including on error:
    /// an incomplete libssh2 request must not be retried on a reused session.
    /// This is an internal building block, not a socket approval API.
    pub fn execute_independent_checked(self, proposal: &crate::ai_approval::CommandProposal,
        check: impl Fn() -> bool) -> Result<crate::ai_ssh_exec::SshOutput, &'static str>
    {
        self.execute_actor_channel(proposal, check)
    }

    /// Exclusive actor operation: no concurrent PTY requests. The actor
    /// must abandon the entire transport on any error after starting.
    pub(crate) fn execute_actor_channel(&self, proposal: &crate::ai_approval::CommandProposal,
        check: impl Fn() -> bool) -> Result<crate::ai_ssh_exec::SshOutput, &'static str>
    {
        crate::ai_ssh_exec::execute(&self.session, proposal, check)
    }

    pub fn open_sftp(&self) -> Result<Sftp> {
        if !self.session.authenticated() {
            bail!("SSH authentication required before opening SFTP");
        }
        self.session.sftp().context("Unable to open SFTP subsystem")
    }
}

fn validate_username(username: &str) -> Result<()> {
    if username.is_empty() || username.len() > 128
        || username.trim() != username || username.contains('\0')
        || username.contains('\r') || username.contains('\n')
    {
        bail!("Invalid SSH username");
    }
    Ok(())
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostTrust {
    Unknown,
    Trusted,
    Changed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PinResult {
    Added,
    AlreadyTrusted,
    Changed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_hostnames() {
        for host in ["", " host", "-oProxyCommand=evil", "a/b", "bad host", "host;command", "[::1]"] {
            assert!(SshTarget {host: host.into(), port: 22}.validate().is_err(), "{host}");
        }
        assert!(SshTarget {host: "::1".into(), port: 22}.validate().is_ok());
        assert!(SshTarget {host: "server.internal".into(), port: 2222}.validate().is_ok());
        assert!(SshTarget {host: "server".into(), port: 0}.validate().is_err());
    }

    #[test]
    fn untrusted_or_changed_keys_cannot_be_used_for_authentication() {
        let store = Store::in_memory().unwrap();
        let valid = ObservedHostKey::from_key(
            "server.example".into(), 22, "Ed25519".into(), b"legitimate".to_vec(),
        );
        let attacker = ObservedHostKey::from_key(
            "server.example".into(), 22, "Ed25519".into(), b"intercepted".to_vec(),
        );
        assert!(require_trusted_host(&store, &valid).is_err());
        assert_eq!(store.pin_ssh_host_key(&valid).unwrap(), PinResult::Added);
        assert!(require_trusted_host(&store, &valid).is_ok());
        assert!(require_trusted_host(&store, &attacker).is_err());
    }

    #[test]
    fn rejects_malformed_usernames_before_ssh_auth() {
        for username in ["", " user", "alice\nbob"] {
            assert!(validate_username(username).is_err());
        }
        assert!(validate_username("alice@example.test").is_ok());
    }

    #[test]
    fn malformed_key_and_empty_password_are_rejected() {
        assert!(SshCredential::Password(Zeroizing::new(String::new())).validate().is_err());
        assert!(SshCredential::PrivateKey {
            pem: Zeroizing::new("not a PEM key".into()), passphrase: None
        }.validate().is_err());
        assert!(SshCredential::PrivateKey {
            pem: Zeroizing::new("-----BEGIN RSA PRIVATE KEY-----\nxxx\n-----END RSA PRIVATE KEY-----".into()),
            passphrase: None
        }.validate().is_ok());
    }

    #[test]
    fn fingerprint_is_sha256_without_padding() {
        let key = ObservedHostKey::from_key("example.test".into(), 22, "Ed25519".into(), b"public-host-key".to_vec());
        assert!(key.fingerprint_sha256.starts_with("SHA256:"));
        assert!(!key.fingerprint_sha256.contains('='));
        assert_eq!(key.fingerprint_sha256.len(), 50);
    }
}
