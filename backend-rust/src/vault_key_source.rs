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
    WindowsCredentialManager { account: String },
}

impl VaultKeySource {
    pub fn from_env() -> Result<Option<Self>> {
        Self::from_prefix("WINKTERM_VAULT_")
    }

    /// The replacement is separately provisioned and is never written by rotation.
    pub fn replacement_from_env() -> Result<Option<Self>> {
        Self::from_prefix("WINKTERM_VAULT_NEW_")
    }

    /// Dedicated archive key, never implicitly reused from the SSH vault.
    pub fn backup_from_env() -> Result<Option<Self>> {
        Self::from_prefix("WINKTERM_VAULT_BACKUP_")
    }

    fn from_prefix(prefix: &str) -> Result<Option<Self>> {
        Self::from_settings(
            std::env::var_os(format!("{prefix}KEY_FILE")),
            std::env::var_os(format!("{prefix}KEYCHAIN_ACCOUNT")),
            std::env::var_os(format!("{prefix}KEYCHAIN_PATH")),
            std::env::var_os(format!("{prefix}SECRET_SERVICE_ACCOUNT")),
            std::env::var_os(format!("{prefix}WINDOWS_ACCOUNT")),
        )
    }

    fn from_settings(file: Option<OsString>, account: Option<OsString>, path: Option<OsString>, linux: Option<OsString>, windows: Option<OsString>)
        -> Result<Option<Self>>
    {
        match (file, account, path, linux, windows) {
            (None, None, None, None, None) => Ok(None),
            (Some(file), None, None, None, None) if !file.is_empty() => Ok(Some(Self::File(file.into()))),
            (None, Some(account), Some(path), None, None) => {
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
            (None, None, None, Some(account), None) => {
                let account = account.into_string()
                    .map_err(|_| anyhow::anyhow!("Invalid Secret Service account identifier"))?;
                if !(1..=64).contains(&account.len())
                    || !account.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    bail!("Secret Service requires a 1–64 character ASCII account identifier");
                }
                Ok(Some(Self::LinuxSecretService { account }))
            }
            (None, None, None, None, Some(account)) => {
                let account = account.into_string()
                    .map_err(|_| anyhow::anyhow!("Invalid Windows Credential Manager account identifier"))?;
                if !(1..=64).contains(&account.len())
                    || !account.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    bail!("Windows Credential Manager requires a 1–64 character ASCII account identifier");
                }
                // Windows target names are case-insensitive; require a
                // canonical lowercase identifier to avoid ambiguous aliases.
                if account.bytes().any(|b| b.is_ascii_uppercase()) {
                    bail!("Windows Credential Manager account identifier must be lowercase");
                }
                Ok(Some(Self::WindowsCredentialManager { account }))
            }
            _ => bail!("Specify exactly one complete vault key source: file, macOS Keychain, Linux Secret Service, or Windows Credential Manager"),
        }
    }

    pub fn load(&self) -> Result<VaultKey> {
        match self {
            Self::File(path) => VaultKey::from_file(path),
            Self::MacOsKeychain { account, path } => load_macos_keychain(account, path),
            Self::LinuxSecretService { account } => load_linux_secret_service(account),
            Self::WindowsCredentialManager { account } => load_windows_credential(account),
        }
    }
}

// The administrator provisions a 64-character hex password separately. Do
// not accept malformed, truncated, or partially decoded key material.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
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

// The Win32 generic credential blob is application-defined. Accept only
// 64 hexadecimal ASCII characters encoded as UTF-16LE, with an optional
// single UTF-16 NUL terminator from the provisioning application.
#[cfg(any(target_os = "windows", test))]
fn decode_windows_key(bytes: &[u8]) -> Result<VaultKey> {
    use zeroize::Zeroizing;
    let bytes = if bytes.len() == 130 && bytes.ends_with(&[0, 0]) {
        &bytes[..128]
    } else { bytes };
    if bytes.len() != 128 {
        bail!("Windows vault item must contain 64 UTF-16LE hexadecimal characters");
    }
    let mut ascii = Zeroizing::new([0u8; 64]);
    for (i, pair) in bytes.chunks_exact(2).enumerate() {
        if pair[1] != 0 || !pair[0].is_ascii_hexdigit() {
            bail!("Windows vault item must contain 64 UTF-16LE hexadecimal characters");
        }
        ascii[i] = pair[0];
    }
    decode_native_key(&ascii[..])
}

#[cfg(not(target_os = "windows"))]
fn load_windows_credential(_: &str) -> Result<VaultKey> {
    bail!("Windows Credential Manager key source is unavailable on this platform")
}

#[cfg(target_os = "windows")]
fn load_windows_credential(account: &str) -> Result<VaultKey> {
    windows_credential::read(account)
}

#[cfg(target_os = "windows")]
mod windows_credential {
    use super::*;
    use std::{ffi::c_void, ptr::NonNull};

    const CRED_TYPE_GENERIC: u32 = 1;
    const MAX_BLOB_SIZE: u32 = 2560;

    // ABI matches the Windows SDK CREDENTIALW/FILETIME structures. Only
    // these few Win32 APIs are needed; avoid a shell, helper executable,
    // extra dependency or plaintext command line.
    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[repr(C)]
    struct CredentialW {
        flags: u32,
        kind: u32,
        target_name: *mut u16,
        comment: *mut u16,
        last_written: FileTime,
        blob_size: u32,
        blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut c_void,
        target_alias: *mut u16,
        user_name: *mut u16,
    }

    #[link(name = "Advapi32")]
    extern "system" {
        fn CredReadW(target: *const u16, kind: u32, flags: u32, result: *mut *mut CredentialW) -> i32;
        fn CredFree(buffer: *mut c_void);
        #[cfg(test)]
        fn CredWriteW(credential: *const CredentialW, flags: u32) -> i32;
        #[cfg(test)]
        fn CredDeleteW(target: *const u16, kind: u32, flags: u32) -> i32;
    }

    fn target(account: &str) -> Vec<u16> {
        format!("{KEYCHAIN_SERVICE}/{account}").encode_utf16().chain(Some(0)).collect()
    }

    struct CredentialBuffer(NonNull<CredentialW>);
    impl Drop for CredentialBuffer {
        fn drop(&mut self) {
            // SAFETY: CredReadW allocated the single buffer and transfers
            // ownership on success. Exactly one CredFree releases it.
            unsafe { CredFree(self.0.as_ptr().cast()) };
        }
    }

    pub(super) fn read(account: &str) -> Result<VaultKey> {
        let target = target(account);
        let mut result = std::ptr::null_mut();
        // SAFETY: target is NUL-terminated, result is a writable out-pointer.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut result) } == 0 {
            bail!("Windows Credential Manager item missing or inaccessible");
        }
        let buffer = CredentialBuffer(NonNull::new(result)
            .ok_or_else(|| anyhow::anyhow!("Windows Credential Manager returned no item"))?);
        // SAFETY: buffer remains owned and live until this function returns.
        let item = unsafe { buffer.0.as_ref() };
        if item.kind != CRED_TYPE_GENERIC || item.blob.is_null()
            || item.blob_size > MAX_BLOB_SIZE || !matches!(item.blob_size, 128 | 130)
        {
            bail!("Invalid Windows Credential Manager vault item");
        }
        // SAFETY: successful CredReadW provides blob_size readable bytes;
        // the bounded slice never outlives the owned credential allocation.
        let bytes = unsafe { std::slice::from_raw_parts(item.blob, item.blob_size as usize) };
        decode_windows_key(bytes)
    }

    #[cfg(test)]
    mod fixture_tests {
        use super::*;

        struct Fixture(Vec<u16>);
        impl Drop for Fixture {
            fn drop(&mut self) {
                // SAFETY: fixture target is NUL-terminated and belongs only
                // to this test. Never delete a pre-existing user item.
                unsafe { CredDeleteW(self.0.as_ptr(), CRED_TYPE_GENERIC, 0) };
            }
        }

        fn create(account: &str, value: &str) -> Fixture {
            let mut target = target(account);
            let mut user: Vec<u16> = "winkterm-ci".encode_utf16().chain(Some(0)).collect();
            let mut blob = zeroize::Zeroizing::new(
                value.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
            );
            let item = CredentialW {
                flags: 0, kind: CRED_TYPE_GENERIC, target_name: target.as_mut_ptr(),
                comment: std::ptr::null_mut(), last_written: FileTime { low: 0, high: 0 },
                blob_size: blob.len() as u32, blob: blob.as_mut_ptr(),
                persist: 1, // CRED_PERSIST_SESSION: disposable logon session only.
                attribute_count: 0, attributes: std::ptr::null_mut(),
                target_alias: std::ptr::null_mut(), user_name: user.as_mut_ptr(),
            };
            assert!(read(account).is_err(), "Unexpected existing CI item");
            // SAFETY: all input buffers remain live through the synchronous
            // call. This function exists only in the opt-in test build.
            assert_ne!(unsafe { CredWriteW(&item, 0) }, 0, "Cannot create isolated CI credential");
            Fixture(target)
        }

        #[test]
        fn windows_credential_manager_vault_fixture() {
            if std::env::var_os("WINKTERM_CI_WINDOWS_CREDENTIALS").is_none() { return; }
            let account = format!("ci-{}", uuid::Uuid::new_v4().simple());
            let good = format!("{account}-good");
            let malformed = format!("{account}-bad");
            let missing = format!("{account}-missing");
            let _good_fixture = create(&good, &"ef".repeat(32));
            let _bad_fixture = create(&malformed, "invalid");
            let key = VaultKeySource::WindowsCredentialManager { account: good }.load().unwrap();
            let info = crate::vault::CredentialInfo {
                id: uuid::Uuid::new_v4().to_string(), owner_id: "test".into(),
                label: "CI fixture".into(), host: "example.org".into(),
                port: 22, username: "remote".into(), auth_type: "password".into(),
            };
            let expected = VaultKey::from_bytes([0xef; 32]);
            let secret = crate::ssh::SshCredential::Password(zeroize::Zeroizing::new("fixture".into()));
            let (nonce, ciphertext) = expected.seal(&info, &secret).unwrap();
            assert!(key.open(&info, &nonce, &ciphertext).is_ok());
            for account in [malformed, missing] {
                assert!(VaultKeySource::WindowsCredentialManager { account }.load().is_err());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_sources_are_mutually_exclusive_and_complete() {
        assert!(VaultKeySource::from_settings(None, None, None, None, None).unwrap().is_none());
        assert!(matches!(VaultKeySource::from_settings(Some("vault.key".into()), None, None, None, None).unwrap(),
            Some(VaultKeySource::File(_))));
        let absolute = std::env::temp_dir().join("test.keychain").into_os_string();
        assert!(matches!(VaultKeySource::from_settings(None, Some("instance-1".into()), Some(absolute.clone()), None, None).unwrap(),
            Some(VaultKeySource::MacOsKeychain { .. })));
        assert!(matches!(VaultKeySource::from_settings(None, None, None, Some("instance-1".into()), None).unwrap(),
            Some(VaultKeySource::LinuxSecretService { .. })));
        assert!(VaultKeySource::from_settings(Some("".into()), None, None, None, None).is_err());
        assert!(VaultKeySource::from_settings(None, Some("instance".into()), None, None, None).is_err());
        assert!(VaultKeySource::from_settings(None, None, Some(absolute.clone()), None, None).is_err());
        assert!(VaultKeySource::from_settings(Some("vault.key".into()), Some("instance".into()), Some(absolute.clone()), None, None).is_err());
        assert!(VaultKeySource::from_settings(None, Some("invalid account".into()), Some(absolute.clone()), None, None).is_err());
        assert!(VaultKeySource::from_settings(None, Some("instance".into()), Some("relative.keychain".into()), None, None).is_err());
        assert!(VaultKeySource::from_settings(Some("vault.key".into()), None, None, Some("linux".into()), None).is_err());
        assert!(VaultKeySource::from_settings(None, Some("mac".into()), Some(absolute), Some("linux".into()), None).is_err());
        assert!(VaultKeySource::from_settings(None, None, None, Some("".into()), None).is_err());
        assert!(VaultKeySource::from_settings(None, None, None, Some("invalid account".into()), None).is_err());
        assert!(matches!(VaultKeySource::from_settings(None, None, None, None, Some("instance-1".into())).unwrap(),
            Some(VaultKeySource::WindowsCredentialManager { .. })));
        assert!(VaultKeySource::from_settings(Some("vault.key".into()), None, None, None, Some("windows".into())).is_err());
        assert!(VaultKeySource::from_settings(None, None, None, Some("linux".into()), Some("windows".into())).is_err());
        assert!(VaultKeySource::from_settings(None, None, None, None, Some("".into())).is_err());
        assert!(VaultKeySource::from_settings(None, None, None, None, Some("UPPER".into())).is_err());
    }

    #[test]
    fn native_encoding_rejects_invalid_values() {
        assert!(decode_native_key("aB".repeat(32).as_bytes()).is_ok());
        assert!(decode_native_key(format!("{}\n", "ab".repeat(32)).as_bytes()).is_ok());
        for input in ["", "ab", &"a".repeat(63), &"g".repeat(64), &"a".repeat(65)] {
            assert!(decode_native_key(input.as_bytes()).is_err());
        }
    }

    #[test]
    fn windows_encoding_accepts_only_utf16_hex() {
        let hex = "ef".repeat(32);
        let mut bytes: Vec<u8> = hex.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(decode_windows_key(&bytes).is_ok());
        bytes.extend_from_slice(&[0, 0]);
        assert!(decode_windows_key(&bytes).is_ok());
        bytes[1] = 1;
        assert!(decode_windows_key(&bytes).is_err());
        assert!(decode_windows_key(hex.as_bytes()).is_err());
        assert!(decode_windows_key(&[0u8; 129]).is_err());
        assert!(decode_windows_key(&[0u8; 130]).is_err());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn unsupported_windows_source_never_falls_back() {
        assert!(VaultKeySource::WindowsCredentialManager { account: "instance".into() }.load().is_err());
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
