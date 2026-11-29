//! Optional AES-256-GCM envelope for saved SSH credentials.
//! The 32-byte master key comes from a restricted local file; its path, not
//! the key material, is configured through an environment variable.
//! SQLite stores only non-secret metadata, nonce and authenticated ciphertext.
use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng, Payload},
    Aes256Gcm, Nonce,
};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};
use crate::ssh::{SshCredential, SshTarget};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialInfo {
    pub id: String,
    pub owner_id: String,
    pub label: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: String,
}

impl CredentialInfo {
    pub fn validate(&self) -> Result<()> {
        if uuid::Uuid::parse_str(&self.id).is_err()
            || !(3..=64).contains(&self.owner_id.len())
            || !self.owner_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || self.label.is_empty() || self.label.len() > 80
            || self.label.chars().any(char::is_control)
            || self.username.is_empty() || self.username.len() > 128
            || self.username.chars().any(char::is_control)
            || !matches!(self.auth_type.as_str(), "password" | "key")
        {
            bail!("Invalid SSH credential metadata");
        }
        SshTarget { host: self.host.clone(), port: self.port }.validate()
    }

    pub fn matches_target(&self, host: &str, port: u16, username: &str) -> bool {
        self.host == host.to_ascii_lowercase()
            && self.port == port && self.username == username
    }

    fn aad(&self) -> Vec<u8> {
        // The domain and every metadata field are authenticated. Swapping
        // ciphertext, owner or SSH target in SQLite fails decryption.
        format!("winkterm-vault-v1\0{}\0{}\0{}\0{}\0{}\0{}\0{}",
            self.id, self.owner_id, self.label, self.host, self.port,
            self.username, self.auth_type).into_bytes()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum WireCredential {
    Password { password: String },
    PrivateKey { private_key: String, passphrase: Option<String> },
}

impl Drop for WireCredential {
    fn drop(&mut self) {
        match self {
            Self::Password { password } => password.zeroize(),
            Self::PrivateKey { private_key, passphrase } => {
                private_key.zeroize();
                if let Some(passphrase) = passphrase { passphrase.zeroize(); }
            }
        }
    }
}

impl WireCredential {
    fn from_ssh(value: &SshCredential) -> Self {
        match value {
            SshCredential::Password(password) => Self::Password {
                password: password.to_string(),
            },
            SshCredential::PrivateKey { pem, passphrase } => Self::PrivateKey {
                private_key: pem.to_string(),
                passphrase: passphrase.as_ref().map(|secret| secret.to_string()),
            },
        }
    }

    fn into_ssh(mut self) -> SshCredential {
        match &mut self {
            Self::Password { password } => SshCredential::Password(
                Zeroizing::new(std::mem::take(password))
            ),
            Self::PrivateKey { private_key, passphrase } => SshCredential::PrivateKey {
                pem: Zeroizing::new(std::mem::take(private_key)),
                passphrase: passphrase.take().map(Zeroizing::new),
            },
        }
    }

    fn auth_type(&self) -> &'static str {
        match self { Self::Password { .. } => "password", Self::PrivateKey { .. } => "key" }
    }
}

pub struct VaultKey(Zeroizing<[u8; 32]>);

impl VaultKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self { Self(Zeroizing::new(bytes)) }

    // Only the offline archive implementation uses this cipher with a
    // separately provisioned, dedicated backup key.
    pub(crate) fn backup_cipher(&self) -> Result<Aes256Gcm> {
        Aes256Gcm::new_from_slice(&self.0[..])
            .map_err(|_| anyhow!("Invalid AES-256 backup key"))
    }

    pub(crate) fn same_key(&self, other: &Self) -> bool {
        use subtle::ConstantTimeEq;
        bool::from(self.0.as_slice().ct_eq(other.0.as_slice()))
    }

    /// Reject insecure permissions instead of silently trusting a secret
    /// readable by other local users. On Linux/macOS require <= 0600.
    pub fn from_file(path: &Path) -> Result<Self> {
        use std::io::Read;
        let expected = std::fs::symlink_metadata(path)
            .context("Cannot access SSH vault key file")?;
        if !expected.file_type().is_file() || expected.file_type().is_symlink() {
            bail!("SSH vault key must be a regular non-symlink file");
        }
        // Read through the SAME opened descriptor that was validated.
        // Never check permissions and then independently re-open by path.
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            crate::vault_windows_acl::verify_parent(path)?;
            // FILE_FLAG_OPEN_REPARSE_POINT: validate the opened object,
            // not a target reached through a final-component reparse point.
            let file = std::fs::OpenOptions::new().read(true)
                .custom_flags(0x00200000).open(path)
                .context("Cannot open SSH vault key file")?;
            crate::vault_windows_acl::verify_private_file(&file)?;
            file
        };
        #[cfg(not(windows))]
        let file = std::fs::File::open(path)
            .context("Cannot open SSH vault key file")?;
        let actual = file.metadata().context("Cannot inspect SSH vault key file")?;
        if !actual.is_file() || actual.len() != 32 {
            bail!("SSH vault key must be exactly 32 raw bytes in a regular file");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if actual.permissions().mode() & 0o077 != 0 {
                bail!("SSH vault key file must not be readable by group or others");
            }
            if actual.dev() != expected.dev() || actual.ino() != expected.ino() {
                bail!("SSH vault key path changed between validation and open");
            }
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(33));
        file.take(33).read_to_end(&mut bytes)
            .context("Cannot read SSH vault key file")?;
        let arr: [u8; 32] = bytes.as_slice().try_into()
            .map_err(|_| anyhow!("SSH vault key must be exactly 32 raw bytes"))?;
        Ok(Self::from_bytes(arr))
    }

    pub fn seal(&self, info: &CredentialInfo, credential: &SshCredential)
        -> Result<([u8; 12], Vec<u8>)>
    {
        info.validate()?;
        credential.validate()?;
        let wire = WireCredential::from_ssh(credential);
        if wire.auth_type() != info.auth_type {
            bail!("SSH credential type conflicts with its metadata");
        }
        let plaintext = Zeroizing::new(serde_json::to_vec(&wire)?);
        let cipher = Aes256Gcm::new_from_slice(&self.0[..])
            .map_err(|_| anyhow!("Invalid AES-256 vault key"))?;
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = cipher.encrypt(&nonce, Payload {
            msg: plaintext.as_slice(), aad: &info.aad(),
        }).map_err(|_| anyhow!("SSH credential encryption failed"))?;
        let mut nonce_array = [0u8; 12];
        nonce_array.copy_from_slice(&nonce);
        Ok((nonce_array, ciphertext))
    }

    pub fn open(&self, info: &CredentialInfo, nonce: &[u8], ciphertext: &[u8])
        -> Result<SshCredential>
    {
        info.validate()?;
        if nonce.len() != 12 || ciphertext.len() < 16 || ciphertext.len() > 80 * 1024 {
            bail!("Malformed encrypted credential record");
        }
        let cipher = Aes256Gcm::new_from_slice(&self.0[..])
            .map_err(|_| anyhow!("Invalid AES-256 vault key"))?;
        let plaintext = Zeroizing::new(cipher.decrypt(Nonce::from_slice(nonce), Payload {
            msg: ciphertext, aad: &info.aad(),
        }).map_err(|_| anyhow!("SSH vault authentication failed"))?);
        let wire: WireCredential = serde_json::from_slice(plaintext.as_slice())
            .context("Invalid decrypted SSH credential payload")?;
        if wire.auth_type() != info.auth_type {
            bail!("Credential record type mismatch");
        }
        let value = wire.into_ssh();
        value.validate()?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> CredentialInfo {
        CredentialInfo {
            id: uuid::Uuid::new_v4().to_string(), owner_id: "alice".into(),
            label: "Test server".into(), host: "example.org".into(),
            port: 22, username: "remote".into(), auth_type: "password".into(),
        }
    }

    #[test]
    fn encrypts_and_authenticates_owner_target_and_record() {
        let key = VaultKey::from_bytes([9; 32]);
        let info = example();
        let secret = SshCredential::Password(Zeroizing::new("top secret password".into()));
        let (nonce1, blob1) = key.seal(&info, &secret).unwrap();
        let (nonce2, blob2) = key.seal(&info, &secret).unwrap();
        assert_ne!(nonce1, nonce2);
        assert_ne!(blob1, blob2);
        assert!(!blob1.windows(10).any(|w| w == b"top secret"));
        match key.open(&info, &nonce1, &blob1).unwrap() {
            SshCredential::Password(s) => assert_eq!(s.as_str(), "top secret password"),
            _ => panic!("Incorrect credential type"),
        }
        let mut other = info.clone();
        other.owner_id = "bob".into();
        assert!(key.open(&other, &nonce1, &blob1).is_err());
        other = info.clone();
        other.host = "other.example".into();
        assert!(key.open(&other, &nonce1, &blob1).is_err());
        other = info.clone();
        other.id = uuid::Uuid::new_v4().to_string();
        assert!(key.open(&other, &nonce1, &blob1).is_err());
        let mut corrupted = blob1.clone();
        corrupted[0] ^= 1;
        assert!(key.open(&info, &nonce1, &corrupted).is_err());
        assert!(VaultKey::from_bytes([7; 32]).open(&info, &nonce1, &blob1).is_err());
    }

    #[test]
    fn pem_and_passphrase_round_trip_with_authenticated_type() {
        let key = VaultKey::from_bytes([0x31; 32]);
        let mut info = example();
        info.auth_type = "key".into();
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nexample-test-only\n-----END OPENSSH PRIVATE KEY-----";
        let credential = SshCredential::PrivateKey {
            pem: Zeroizing::new(pem.into()),
            passphrase: Some(Zeroizing::new("private-key-passphrase".into())),
        };
        let (nonce, ciphertext) = key.seal(&info, &credential).unwrap();
        assert!(!ciphertext.windows(b"private-key-passphrase".len())
            .any(|part| part == b"private-key-passphrase"));
        match key.open(&info, &nonce, &ciphertext).unwrap() {
            SshCredential::PrivateKey { pem: restored, passphrase } => {
                assert_eq!(restored.as_str(), pem);
                assert_eq!(passphrase.unwrap().as_str(), "private-key-passphrase");
            }
            _ => panic!("Stored PEM credential changed type"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn master_key_file_requires_32_binary_bytes_and_private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let filename = std::env::temp_dir()
            .join(format!("winkterm-vault-file-{}.key", uuid::Uuid::new_v4()));
        std::fs::write(&filename, [0x7Bu8; 32]).unwrap();
        std::fs::set_permissions(&filename,
            std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(VaultKey::from_file(&filename).is_ok());
        std::fs::set_permissions(&filename,
            std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(VaultKey::from_file(&filename).is_err());
        std::fs::set_permissions(&filename,
            std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&filename, [0x7Bu8; 31]).unwrap();
        assert!(VaultKey::from_file(&filename).is_err());
        let link = filename.with_extension("link");
        std::os::unix::fs::symlink(&filename, &link).unwrap();
        assert!(VaultKey::from_file(&link).is_err());
        let _ = std::fs::remove_file(&link);
        let _ = std::fs::remove_file(&filename);
    }

    #[test]
    fn rejects_mismatched_auth_type_and_invalid_metadata() {
        let key = VaultKey::from_bytes([5;32]);
        let mut info = example();
        let secret = SshCredential::Password(Zeroizing::new("hello".into()));
        info.auth_type = "key".into();
        assert!(key.seal(&info, &secret).is_err());
        info.auth_type = "password".into();
        info.label = "\ninvalid".into();
        assert!(key.seal(&info, &secret).is_err());
    }
}
