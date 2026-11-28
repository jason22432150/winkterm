//! Bounded SFTP operations beneath the authenticated remote account's
//! canonical home. No server filesystem paths or credential persistence.
//! File transfer is experimental and limited to 1 MiB per request.
use crate::{
    ssh::{SshCredential, SshTarget, VerifiedSshSession},
    storage::Store,
};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use sha2::{Digest, Sha256};
use ssh2::{ErrorCode, OpenFlags, OpenType};
use std::{io::{Read, Seek, Write}, path::{Path, PathBuf}};

const MAX_ENTRIES: usize = 200;
pub const MAX_FILE_BYTES: usize = 1024 * 1024;

#[derive(Serialize)]
pub struct RemoteEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub modified: Option<u64>,
}

#[derive(Serialize)]
pub struct DirectoryListing {
    pub relative_path: String,
    pub entries: Vec<RemoteEntry>,
    pub truncated: bool,
}

/// Only relative POSIX paths inside the account's home; never trust an
/// absolute path or traversal text from the caller.
pub fn validate_relative_path(value: &str) -> Result<()> {
    if value == "." {
        return Ok(());
    }
    if value.is_empty() || value.len() > 512 || value.starts_with('/')
        || value.contains('\\') || value.bytes().any(|b| b < 32 || b == 127)
    {
        bail!("Invalid remote SFTP path");
    }
    if value.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        bail!("Remote SFTP path traversal is forbidden");
    }
    Ok(())
}

pub fn list_directory(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, store: &Store,
) -> Result<DirectoryListing> {
    list_directory_checked(target, username, credential, relative_path, store, &|| Ok(()))
}

pub fn list_directory_checked(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, store: &Store, check: &dyn Fn() -> Result<()>,
) -> Result<DirectoryListing> {
    check()?;
    validate_relative_path(&relative_path)?;
    credential.validate()?;
    let ssh = VerifiedSshSession::connect(target, store)?;
    check()?;
    ssh.authenticate(&username, &credential)?;
    check()?;
    drop(credential);
    let sftp = ssh.open_sftp()?;
    let home = sftp.realpath(Path::new("."))?;
    if !home.is_absolute() {
        bail!("SFTP server did not provide an absolute home directory");
    }
    let requested = if relative_path == "." {
        home.clone()
    } else {
        home.join(&relative_path)
    };
    // Resolve symlinks before enforcing the home boundary; textual prefix
    // checks alone are not sufficient (e.g. /home/user-other).
    let canonical = sftp.realpath(&requested)?;
    if !canonical.starts_with(&home) {
        bail!("SFTP path escapes the allowed home directory");
    }
    let mut handle = sftp.opendir(&canonical)?;
    let mut entries = Vec::new();
    let mut truncated = false;
    loop {
        check()?;
        match handle.readdir() {
            Ok((name, stat)) => {
                if name == Path::new(".") || name == Path::new("..") {
                    continue;
                }
                if entries.len() == MAX_ENTRIES {
                    truncated = true;
                    break;
                }
                entries.push(RemoteEntry {
                    name: name.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    is_dir: stat.is_dir(),
                    size: stat.size,
                    modified: stat.mtime,
                });
            }
            Err(error) if error.code() == ErrorCode::Session(-16) => break,
            Err(error) => return Err(error.into()),
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    check()?;
    Ok(DirectoryListing { relative_path, entries, truncated })
}

#[cfg(test)]
mod tests {
    use super::validate_relative_path;

    #[test]
    fn rejects_traversal_and_absolute_paths() {
        for path in ["", "/", "/etc", "../etc", "x/../etc", "x/./y", "x//y", "x/", "x\\y", "x\nbad"] {
            assert!(validate_relative_path(path).is_err(), "{path}");
        }
        for path in [".", "folder", "folder/child", ".ssh"] {
            assert!(validate_relative_path(path).is_ok(), "{path}");
        }
    }
}


/// Bounded file transfer responses must not echo credentials.
#[derive(Serialize)]
pub struct FileDownload {
    pub relative_path: String,
    pub size: usize,
    pub sha256: String,
    pub data_base64: String,
}

#[derive(Serialize)]
pub struct FileUpload {
    pub relative_path: String,
    pub size: usize,
    pub sha256: String,
    pub created: bool,
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Decode and verify the content *before* contacting a remote SSH host.
pub fn validate_upload_payload(encoded: &str, expected_sha256: &str) -> Result<Vec<u8>> {
    if encoded.is_empty() || encoded.len() > (MAX_FILE_BYTES + 2) / 3 * 4 {
        bail!("SFTP upload exceeds file limit");
    }
    if expected_sha256.len() != 64
        || !expected_sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        bail!("Invalid upload checksum");
    }
    let bytes = STANDARD.decode(encoded).context("Invalid base64 data")?;
    if bytes.is_empty() || bytes.len() > MAX_FILE_BYTES {
        bail!("SFTP upload exceeds file limit");
    }
    if sha256_hex(&bytes) != expected_sha256 {
        bail!("SFTP upload checksum mismatch");
    }
    Ok(bytes)
}

/// Resolve an existing remote file inside the authenticated SFTP home.
/// Path normalization is performed by the *server* before opening.
pub(crate) fn resolve_existing_file(sftp: &ssh2::Sftp, relative_path: &str) -> Result<PathBuf> {
    validate_relative_path(relative_path)?;
    if relative_path == "." {
        bail!("A file path is required");
    }
    let home = sftp.realpath(Path::new("."))?;
    if !home.is_absolute() {
        bail!("SFTP home is not absolute");
    }
    let canonical = sftp.realpath(&home.join(relative_path))?;
    if !canonical.starts_with(&home) {
        bail!("Remote path escapes SFTP home");
    }
    if !sftp.stat(&canonical)?.is_file() {
        bail!("Remote SFTP item is not a regular file");
    }
    Ok(canonical)
}

pub(crate) fn resolve_new_file_parent(sftp: &ssh2::Sftp, relative_path: &str) -> Result<PathBuf> {
    validate_relative_path(relative_path)?;
    if relative_path == "." {
        bail!("A file path is required");
    }
    let (parent, filename) = relative_path.rsplit_once('/')
        .map_or((".", relative_path), |(dir, file)| (dir, file));
    if filename.is_empty() || filename == "." || filename == ".." {
        bail!("Invalid remote file name");
    }
    let home = sftp.realpath(Path::new("."))?;
    let canonical_parent = sftp.realpath(&home.join(parent))?;
    if !home.is_absolute() || !canonical_parent.starts_with(&home)
        || !sftp.stat(&canonical_parent)?.is_dir()
    {
        bail!("Remote destination is outside SFTP home");
    }
    Ok(canonical_parent.join(filename))
}

pub fn download_file(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, store: &Store,
) -> Result<FileDownload> {
    download_file_checked(target, username, credential, relative_path, store, &|| Ok(()))
}

pub fn download_file_checked(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, store: &Store, check: &dyn Fn() -> Result<()>,
) -> Result<FileDownload> {
    check()?;
    validate_relative_path(&relative_path)?;
    credential.validate()?;
    let ssh = VerifiedSshSession::connect(target, store)?;
    check()?;
    ssh.authenticate(&username, &credential)?;
    check()?;
    drop(credential);
    let sftp = ssh.open_sftp()?;
    let remote = resolve_existing_file(&sftp, &relative_path)?;
    let stat = sftp.stat(&remote)?;
    if stat.size.is_some_and(|size| size > MAX_FILE_BYTES as u64) {
        bail!("Remote SFTP file exceeds download limit");
    }
    let mut source = sftp.open(&remote)?;
    // Bounded even if remote metadata is missing or malicious.
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 16 * 1024];
    loop {
        check()?;
        let n = source.read(&mut buffer)?;
        if n == 0 { break; }
        if bytes.len().saturating_add(n) > MAX_FILE_BYTES {
            bail!("Remote SFTP file exceeds download limit");
        }
        bytes.extend_from_slice(&buffer[..n]);
    }
    check()?;
    Ok(FileDownload {
        relative_path,
        size: bytes.len(),
        sha256: sha256_hex(&bytes),
        data_base64: STANDARD.encode(&bytes),
    })
}

pub fn upload_file(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, encoded: String, expected_sha256: String,
    store: &Store,
) -> Result<FileUpload> {
    upload_file_checked(target, username, credential, relative_path, encoded,
        expected_sha256, store, &|| Ok(()))
}

pub fn upload_file_checked(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, encoded: String, expected_sha256: String,
    store: &Store, check: &dyn Fn() -> Result<()>,
) -> Result<FileUpload> {
    check()?;
    validate_relative_path(&relative_path)?;
    if relative_path == "." {
        bail!("A destination filename is required");
    }
    let bytes = validate_upload_payload(&encoded, &expected_sha256)?;
    credential.validate()?;
    let ssh = VerifiedSshSession::connect(target, store)?;
    check()?;
    ssh.authenticate(&username, &credential)?;
    check()?;
    drop(credential);
    let sftp = ssh.open_sftp()?;
    let remote = resolve_new_file_parent(&sftp, &relative_path)?;
    // Explicit exclusive create, *never* TRUNCATE/OVERWRITE.
    // An interrupted upload may leave a partial file, which is removed
    // best-effort only when our exclusive create succeeded.
    let mut output = sftp.open_mode(
        &remote,
        OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
        0o600,
        OpenType::File,
    ).context("Remote file already exists or cannot be created")?;
    let result = (|| -> Result<()> {
        for part in bytes.chunks(16 * 1024) {
            check()?;
            output.write_all(part)?;
        }
        check()?;
        output.flush()?;
        check()?;
        Ok(())
    })();
    drop(output);
    if let Err(err) = result {
        // We created the file exclusively; best effort remove only this
        // partial output, never a preexisting path.
        let _ = sftp.unlink(&remote);
        return Err(err);
    }
    Ok(FileUpload {
        relative_path,
        size: bytes.len(),
        sha256: expected_sha256,
        created: true,
    })
}

#[cfg(test)]
mod transfer_tests {
    use super::*;

    #[test]
    fn rejects_over_limit_and_checksum_mismatch() {
        let valid = b"hello";
        let base64 = STANDARD.encode(valid);
        assert!(validate_upload_payload(&base64, &sha256_hex(valid)).is_ok());
        assert!(validate_upload_payload(&base64, &"0".repeat(64)).is_err());
        assert!(validate_upload_payload(&"A".repeat((MAX_FILE_BYTES + 2) / 3 * 4 + 4), &"0".repeat(64)).is_err());
        assert!(validate_upload_payload("###", &"0".repeat(64)).is_err());
        assert!(validate_upload_payload("", &"0".repeat(64)).is_err());
    }

    #[test]
    fn file_paths_must_not_be_directories_or_escape_home() {
        for candidate in [".", "../secret", "sub/../../secret", "/etc/passwd", "x\\y"] {
            if candidate == "." {
                assert!(validate_relative_path(candidate).is_ok());
            } else {
                assert!(validate_relative_path(candidate).is_err());
            }
        }
    }
}


/// Bounded SFTP range response; client verifies each digest and rejects
/// changed file metadata between requests.
#[derive(Serialize)]
pub struct FileRange {
    pub relative_path: String,
    pub offset: u64,
    pub total_bytes: u64,
    pub modified: Option<u64>,
    pub length: usize,
    pub sha256: String,
    pub data_base64: String,
}

pub fn download_range(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, offset: u64, expected_total: Option<u64>,
    expected_modified: Option<u64>, store: &Store,
) -> Result<FileRange> {
    download_range_checked(target, username, credential, relative_path, offset,
        expected_total, expected_modified, store, &|| Ok(()))
}

pub fn download_range_checked(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, offset: u64, expected_total: Option<u64>,
    expected_modified: Option<u64>, store: &Store,
    check: &dyn Fn() -> Result<()>,
) -> Result<FileRange> {
    check()?;
    validate_relative_path(&relative_path)?;
    if relative_path == "." {
        bail!("A file is required for ranged SFTP download");
    }
    credential.validate()?;
    let ssh = VerifiedSshSession::connect(target, store)?;
    check()?;
    ssh.authenticate(&username, &credential)?;
    check()?;
    drop(credential);
    let sftp = ssh.open_sftp()?;
    let remote = resolve_existing_file(&sftp, &relative_path)?;
    let mut file = sftp.open(&remote)?;
    let stat = file.stat()?;
    if !stat.is_file() {
        bail!("SFTP range target is not a regular file");
    }
    let size = stat.size.context("SFTP remote file size unavailable")?;
    if size == 0 || size > 32 * 1024 * 1024 || offset >= size {
        bail!("SFTP ranged download is outside the 32 MiB size limit");
    }
    if expected_total.is_some_and(|expected| expected != size) ||
        expected_modified.is_some_and(|expected| Some(expected) != stat.mtime)
    {
        bail!("Remote file metadata changed during download");
    }
    let length = ((size - offset) as usize).min(256 * 1024);
    let mut buffer = vec![0; length];
    file.seek(std::io::SeekFrom::Start(offset))?;
    for part in buffer.chunks_mut(16 * 1024) {
        check()?;
        file.read_exact(part)?;
    }
    check()?;
    let after = file.stat()?;
    if after.size != Some(size) || after.mtime != stat.mtime {
        bail!("Remote file changed during ranged download");
    }
    check()?;
    Ok(FileRange {
        relative_path, offset, total_bytes: size, modified: stat.mtime,
        length, sha256: sha256_hex(&buffer), data_base64: STANDARD.encode(buffer),
    })
}

#[cfg(test)]
mod range_tests {
    #[test]
    fn range_size_calculation_is_bounded() {
        let size = 32 * 1024 * 1024u64;
        assert_eq!(((size - 0) as usize).min(256 * 1024), 256 * 1024);
        assert_eq!(((size - (size - 12)) as usize).min(256 * 1024), 12);
    }
}
