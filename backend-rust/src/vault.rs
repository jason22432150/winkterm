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

/// Server-wide model credential metadata. Bind the secret to the exact
/// configured endpoint and model, not merely the provider's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiKeyInfo {
    pub id: String,
    pub provider: String,
    pub model: String,
    pub base_url: String,
}

impl AiKeyInfo {
    pub fn validate(&self) -> Result<()> {
        if uuid::Uuid::parse_str(&self.id).is_err()
            || self.model.trim().is_empty() || self.model.len() > 160
            || self.model.trim() != self.model || self.model.chars().any(char::is_control)
            || self.base_url.len() > 2048 || self.base_url.chars().any(char::is_control)
            || self.base_url.trim() != self.base_url || self.base_url.contains('\\')
        { bail!("Invalid AI credential metadata"); }
        let kind = crate::ai_provider::ProviderKind::parse(&self.provider)
            .map_err(|_| anyhow!("Invalid AI credential provider"))?;
        if kind.name() != self.provider { bail!("AI credential provider must be canonical"); }
        let url = reqwest::Url::parse(&self.base_url).map_err(|_| anyhow!("Invalid AI credential endpoint"))?;
        if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some()
            || url.query().is_some() || url.fragment().is_some()
            || !matches!(url.scheme(), "http" | "https")
            || (url.scheme() != "https" && !matches!(url.host_str(), Some("127.0.0.1" | "[::1]")))
        { bail!("AI credential endpoint requires HTTPS or explicit loopback"); }
        Ok(())
    }

    fn aad(&self) -> Vec<u8> {
        format!("winkterm-ai-key-v1\0{}\0{}\0{}\0{}", self.id, self.provider,
            self.model, self.base_url).into_bytes()
    }
}

fn validate_ai_secret(secret: &str) -> Result<()> {
    if secret.is_empty() || secret.len() > 4096 ||
        !secret.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
    { bail!("Invalid AI API key"); }
    Ok(())
}

/// Bounded maintenance snapshot; no plaintext is retained in these records.
pub(crate) struct AiKeyEnvelope {
    pub(crate) info: AiKeyInfo,
    pub(crate) nonce: Vec<u8>,
    pub(crate) ciphertext: Vec<u8>,
}

pub(crate) fn ai_key_records(db: &rusqlite::Connection) -> Result<Vec<AiKeyEnvelope>> {
    // Older snapshots predate this table and must remain readable.
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='ai_provider_keys' AND type='table')",
        [], |row| row.get(0),
    )?;
    if !exists { return Ok(Vec::new()); }
    let mut stmt = db.prepare("SELECT id,provider,model,base_url,nonce,ciphertext
        FROM ai_provider_keys ORDER BY id LIMIT 17")?;
    let rows = stmt.query_map([], |row| Ok(AiKeyEnvelope {
        info: AiKeyInfo { id: row.get(0)?, provider: row.get(1)?,
            model: row.get(2)?, base_url: row.get(3)? },
        nonce: row.get(4)?, ciphertext: row.get(5)?,
    }))?;
    let records = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    if records.len() > 16 { bail!("AI credential capacity exceeded"); }
    Ok(records)
}

pub(crate) fn verify_ai_keys(db: &rusqlite::Connection, key: &VaultKey) -> Result<usize> {
    let records = ai_key_records(db)?;
    for record in &records {
        key.open_ai_key(&record.info, &record.nonce, &record.ciphertext)
            .map_err(|_| anyhow!("AI vault verification failed: wrong key or damaged record"))?;
    }
    Ok(records.len())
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

    /// Dedicated domain-separated AI credential envelope. No plaintext
    /// enters SQL, and the exact endpoint is authenticated with the key.
    pub fn seal_ai_key(&self, info: &AiKeyInfo, secret: &str)
        -> Result<([u8; 12], Vec<u8>)>
    {
        info.validate()?;
        validate_ai_secret(secret)?;
        let cipher = Aes256Gcm::new_from_slice(&self.0[..])
            .map_err(|_| anyhow!("Invalid AES-256 vault key"))?;
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = cipher.encrypt(&nonce, Payload {
            msg: secret.as_bytes(), aad: &info.aad(),
        }).map_err(|_| anyhow!("AI credential encryption failed"))?;
        let mut bytes = [0u8; 12];
        bytes.copy_from_slice(&nonce);
        Ok((bytes, ciphertext))
    }

    pub fn open_ai_key(&self, info: &AiKeyInfo, nonce: &[u8], ciphertext: &[u8])
        -> Result<Zeroizing<String>>
    {
        info.validate()?;
        if nonce.len() != 12 || !(17..=4112).contains(&ciphertext.len()) {
            bail!("Malformed AI credential envelope");
        }
        let cipher = Aes256Gcm::new_from_slice(&self.0[..])
            .map_err(|_| anyhow!("Invalid AES-256 vault key"))?;
        let plaintext = Zeroizing::new(cipher.decrypt(Nonce::from_slice(nonce), Payload {
            msg: ciphertext, aad: &info.aad(),
        }).map_err(|_| anyhow!("AI vault authentication failed"))?);
        let secret = std::str::from_utf8(plaintext.as_slice()).map_err(|_| anyhow!("Invalid AI credential payload"))?;
        validate_ai_secret(secret)?;
        Ok(Zeroizing::new(secret.to_owned()))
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
    fn ai_key_envelope_authenticates_all_metadata_and_rejects_cross_domain() {
        let key = VaultKey::from_bytes([9;32]);
        let info = AiKeyInfo { id: uuid::Uuid::new_v4().to_string(),
            provider:"openai".into(), model:"fixture".into(), base_url:"https://example.test/v1".into() };
        let secret = "fixture-private-api-key";
        let (nonce, ciphertext) = key.seal_ai_key(&info,secret).unwrap();
        let (other_nonce, other_ciphertext) = key.seal_ai_key(&info,secret).unwrap();
        assert_ne!(nonce,other_nonce);
        assert_ne!(ciphertext,other_ciphertext);
        assert!(!ciphertext.windows(secret.len()).any(|part| part == secret.as_bytes()));
        assert_eq!(key.open_ai_key(&info,&nonce,&ciphertext).unwrap().as_str(),secret);
        for changed in [
            AiKeyInfo {id:uuid::Uuid::new_v4().to_string(), ..info.clone()},
            AiKeyInfo {provider:"anthropic".into(), ..info.clone()},
            AiKeyInfo {model:"other".into(), ..info.clone()},
            AiKeyInfo {base_url:"https://other.test/v1".into(), ..info.clone()},
        ] {
            assert!(key.open_ai_key(&changed,&nonce,&ciphertext).is_err());
        }
        assert!(VaultKey::from_bytes([8;32]).open_ai_key(&info,&nonce,&ciphertext).is_err());
        let mut bad = ciphertext.clone();
        bad[0] ^= 1;
        assert!(key.open_ai_key(&info,&nonce,&bad).is_err());
        assert!(key.open(&example(),&nonce,&ciphertext).is_err());
        let (ssh_nonce, ssh_ciphertext) = key.seal(&example(),
            &SshCredential::Password(Zeroizing::new("fixture".into()))).unwrap();
        assert!(key.open_ai_key(&info,&ssh_nonce,&ssh_ciphertext).is_err());
        for invalid in ["", "bad key", "bad\nkey"] {
            assert!(key.seal_ai_key(&info,invalid).is_err());
        }
        assert!(key.seal_ai_key(&info,&"x".repeat(4097)).is_err());
        let lan = AiKeyInfo {base_url:"http://192.168.1.2:8080/v1".into(), ..info.clone()};
        assert!(key.seal_ai_key(&lan,secret).is_err());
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
