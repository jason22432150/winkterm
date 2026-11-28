//! Explicit, read-only master-key sources. Never provision or rotate a key
//! implicitly during server startup.
use crate::vault::VaultKey;
use anyhow::{bail, Result};
use std::{ffi::OsString, path::PathBuf};

pub const KEYCHAIN_SERVICE: &str = "org.winkterm.vault.master-key.v1";

pub enum VaultKeySource {
    File(PathBuf),
    MacOsKeychain { account: String, path: PathBuf },
    LinuxSecretService { account: String },
}

impl VaultKeySource {
    pub fn from_env() -> Result<Option<Self>> {
        Self::from_settings(
            std::env::var_os("WINKTERM_VAULT_KEY_FILE"),
            std::env::var_os("WINKTERM_VAULT_KEYCHAIN_ACCOUNT"),
            std::env::var_os("WINKTERM_VAULT_KEYCHAIN_PATH"),
            std::env::var_os("WINKTERM_VAULT_SECRET_SERVICE_ACCOUNT"),
        )
    }

    fn from_settings(file: Option<OsString>, account: Option<OsString>, path: Option<OsString>, linux: Option<OsString>)
        -> Result<Option<Self>>
    {
        match (file, account, path, linux) {
            (None, None, None, None) => Ok(None),
            (Some(file), None, None, None) if !file.is_empty() => Ok(Some(Self::File(file.into()))),
            (None, Some(account), Some(path), None) => {
                let account = account.into_string()
                    .map_err(|_| anyhow::anyhow!("Invalid Keychain account identifier"))?;
                let path = PathBuf::from(path);
                if !(1..=64).contains(&account.len())
                    || !account.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    || !path.is_absolute()
                {
                    bail!("Keychain requires a 1–64 character ASCII account identifier and an absolute keychain path");
                }
                Ok(Some(Self::MacOsKeychain { account, path }))
            }
            (None, None, None, Some(account)) => {
                let account = account.into_string()
                    .map_err(|_| anyhow::anyhow!("Invalid Secret Service account identifier"))?;
                if !(1..=64).contains(&account.len())
                    || !account.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    bail!("Secret Service requires a 1–64 character ASCII account identifier");
                }
                Ok(Some(Self::LinuxSecretService { account }))
            }
            _ => bail!("Specify exactly one complete vault key source: file, macOS Keychain, or Linux Secret Service"),
        }
    }

    pub fn load(&self) -> Result<VaultKey> {
        match self {
            Self::File(path) => VaultKey::from_file(path),
            Self::MacOsKeychain { account, path } => load_macos_keychain(account, path),
            Self::LinuxSecretService { account } => load_linux_secret_service(account),
        }
    }
}

// The administrator provisions a 64-character hex password separately. Do
// not accept malformed, truncated, or partially decoded key material.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn decode_native_key(bytes: &[u8]) -> Result<VaultKey> {
    use zeroize::Zeroizing;
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if bytes.len() != 64 || !bytes.iter().all(u8::is_ascii_hexdigit) {
        bail!("Native vault item must contain exactly 64 hexadecimal characters");
    }
    let mut decoded = Zeroizing::new([0u8; 32]);
    for (i, pair) in bytes.chunks_exact(2).enumerate() {
        let pair = std::str::from_utf8(pair)?;
        decoded[i] = u8::from_str_radix(pair, 16)?;
    }
    Ok(VaultKey::from_bytes(*decoded))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn read_native_key(mut command: std::process::Command, provider: &str) -> Result<VaultKey> {
    use anyhow::Context;
    use std::{process::Stdio, time::{Duration, Instant}};
    use zeroize::Zeroizing;

    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().with_context(|| format!("Cannot start {provider} lookup"))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("{provider} lookup timed out or failed; unlock and authorize the configured item");
            }
        }
    }
    let output = child.wait_with_output().with_context(|| format!("Cannot read {provider} lookup result"))?;
    let stdout = Zeroizing::new(output.stdout);
    let _stderr = Zeroizing::new(output.stderr);
    if !output.status.success() {
        bail!("{provider} item missing, locked, or inaccessible");
    }
    decode_native_key(&stdout)
}

#[cfg(target_os = "macos")]
fn load_macos_keychain(account: &str, path: &std::path::Path) -> Result<VaultKey> {
    // Fixed OS executable, no shell, no key in argv or environment.
    let mut command = std::process::Command::new("/usr/bin/security");
    command.args(["find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", account, "-w"])
        .arg(path);
    read_native_key(command, "macOS Keychain")
}

#[cfg(not(target_os = "macos"))]
fn load_macos_keychain(_: &str, _: &std::path::Path) -> Result<VaultKey> {
    bail!("macOS Keychain key source is unavailable on this platform")
}

#[cfg(target_os = "linux")]
fn load_linux_secret_service(account: &str) -> Result<VaultKey> {
    // Do not implicitly launch a different session bus or fall back to a file.
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none_or(|value| value.is_empty()) {
        bail!("Linux Secret Service requires an existing D-Bus session address");
    }
    let mut command = std::process::Command::new("/usr/bin/secret-tool");
    command.args(["lookup", "service", KEYCHAIN_SERVICE, "account", account]);
    read_native_key(command, "Linux Secret Service")
}

#[cfg(not(target_os = "linux"))]
fn load_linux_secret_service(_: &str) -> Result<VaultKey> {
    bail!("Linux Secret Service key source is unavailable on this platform")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_sources_are_mutually_exclusive_and_complete() {
        assert!(VaultKeySource::from_settings(None, None, None, None).unwrap().is_none());
        assert!(matches!(VaultKeySource::from_settings(Some("vault.key".into()), None, None, None).unwrap(),
            Some(VaultKeySource::File(_))));
        let absolute = std::env::temp_dir().join("test.keychain").into_os_string();
        assert!(matches!(VaultKeySource::from_settings(None, Some("instance-1".into()), Some(absolute.clone()), None).unwrap(),
            Some(VaultKeySource::MacOsKeychain { .. })));
        assert!(matches!(VaultKeySource::from_settings(None, None, None, Some("instance-1".into())).unwrap(),
            Some(VaultKeySource::LinuxSecretService { .. })));
        assert!(VaultKeySource::from_settings(Some("".into()), None, None, None).is_err());
        assert!(VaultKeySource::from_settings(None, Some("instance".into()), None, None).is_err());
        assert!(VaultKeySource::from_settings(None, None, Some(absolute.clone()), None).is_err());
        assert!(VaultKeySource::from_settings(Some("vault.key".into()), Some("instance".into()), Some(absolute.clone()), None).is_err());
        assert!(VaultKeySource::from_settings(None, Some("invalid account".into()), Some(absolute.clone()), None).is_err());
        assert!(VaultKeySource::from_settings(None, Some("instance".into()), Some("relative.keychain".into()), None).is_err());
        assert!(VaultKeySource::from_settings(Some("vault.key".into()), None, None, Some("linux".into())).is_err());
        assert!(VaultKeySource::from_settings(None, Some("mac".into()), Some(absolute), Some("linux".into())).is_err());
        assert!(VaultKeySource::from_settings(None, None, None, Some("".into())).is_err());
        assert!(VaultKeySource::from_settings(None, None, None, Some("invalid account".into())).is_err());
    }

    #[test]
    fn native_encoding_rejects_invalid_values() {
        assert!(decode_native_key("aB".repeat(32).as_bytes()).is_ok());
        assert!(decode_native_key(format!("{}\n", "ab".repeat(32)).as_bytes()).is_ok());
        for input in ["", "ab", &"a".repeat(63), &"g".repeat(64), &"a".repeat(65)] {
            assert!(decode_native_key(input.as_bytes()).is_err());
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn unsupported_native_source_never_falls_back() {
        let source = VaultKeySource::MacOsKeychain {
            account: "instance".into(), path: std::env::temp_dir().join("fixture.keychain"),
        };
        assert!(source.load().is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keychain_fixture() {
        // This test never touches a personal Keychain. CI creates an isolated
        // fixture and passes its explicit path.
        let Some(path) = std::env::var_os("WINKTERM_CI_KEYCHAIN_PATH") else {
            return;
        };
        let path = PathBuf::from(path);
        let source = VaultKeySource::MacOsKeychain { account: "ci-good".into(), path: path.clone() };
        let key = source.load().unwrap();
        let info = crate::vault::CredentialInfo {
            id: uuid::Uuid::new_v4().to_string(), owner_id: "test".into(),
            label: "CI fixture".into(), host: "example.org".into(), port: 22,
            username: "remote".into(), auth_type: "password".into(),
        };
        let fixture_key = VaultKey::from_bytes([0xab; 32]);
        let secret = crate::ssh::SshCredential::Password(zeroize::Zeroizing::new("fixture".into()));
        let (nonce, ciphertext) = fixture_key.seal(&info, &secret).unwrap();
        assert!(key.open(&info, &nonce, &ciphertext).is_ok());
        for account in ["ci-missing", "ci-malformed"] {
            assert!(VaultKeySource::MacOsKeychain { account: account.into(), path: path.clone() }.load().is_err());
        }
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn unsupported_linux_source_never_falls_back() {
        assert!(VaultKeySource::LinuxSecretService { account: "instance".into() }.load().is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_secret_service_fixture() {
        // CI starts a dedicated bus and isolated GNOME Keyring; ordinary
        // local tests never access a user's existing secret collection.
        if std::env::var_os("WINKTERM_CI_SECRET_SERVICE").is_none() { return; }
        let source = VaultKeySource::LinuxSecretService { account: "ci-good".into() };
        let key = source.load().unwrap();
        let info = crate::vault::CredentialInfo {
            id: uuid::Uuid::new_v4().to_string(), owner_id: "test".into(),
            label: "CI fixture".into(), host: "example.org".into(), port: 22,
            username: "remote".into(), auth_type: "password".into(),
        };
        let expected = VaultKey::from_bytes([0xcd; 32]);
        let secret = crate::ssh::SshCredential::Password(zeroize::Zeroizing::new("fixture".into()));
        let (nonce, ciphertext) = expected.seal(&info, &secret).unwrap();
        assert!(key.open(&info, &nonce, &ciphertext).is_ok());
        for account in ["ci-missing", "ci-malformed"] {
            assert!(VaultKeySource::LinuxSecretService { account: account.into() }.load().is_err());
        }
    }
}
