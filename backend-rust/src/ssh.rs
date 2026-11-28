//! Verified SSH host keys. A successful handshake is NOT a trusted connection:
//! trust must be confirmed against an independently obtained fingerprint.
//! No authentication or shell is allowed from an unpinned key.

use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ssh2::Session;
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
pub fn probe_host(target: SshTarget) -> Result<ObservedHostKey> {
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
    Ok(ObservedHostKey::from_key(
        host,
        target.port,
        format!("{key_type:?}"),
        raw_key.to_vec(),
    ))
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
    fn fingerprint_is_sha256_without_padding() {
        let key = ObservedHostKey::from_key("example.test".into(), 22, "Ed25519".into(), b"public-host-key".to_vec());
        assert!(key.fingerprint_sha256.starts_with("SHA256:"));
        assert!(!key.fingerprint_sha256.contains('='));
        assert_eq!(key.fingerprint_sha256.len(), 50);
    }
}
