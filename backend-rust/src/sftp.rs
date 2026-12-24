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
use ssh2::{ErrorCode, OpenFlags, OpenType, RenameFlags};
use std::{io::{Read, Seek, Write}, path::{Path, PathBuf}};

const MAX_ENTRIES: usize = 200;
const MAX_SCANNED_ENTRIES: usize = 1024;
const STAGE_PREFIX: &str = ".winkterm-upload-";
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
    validate_relative_syntax(value)?;
    if value.split('/').any(reserved_component) {
        bail!("Reserved internal SFTP staging namespace");
    }
    Ok(())
}

fn reserved_component(name: &str) -> bool {
    name.get(..STAGE_PREFIX.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(STAGE_PREFIX))
}

fn validate_relative_syntax(value: &str) -> Result<()> {
    if value == "." {
        return Ok(());
    }
    if value.is_empty() || value.len() > 512 || value.starts_with('/')
        || value.contains(['\\', ':']) || value.bytes().any(|b| b < 32 || b == 127)
    {
        bail!("Invalid remote SFTP path");
    }
    if value.split('/').count() > 32 || value.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        bail!("Remote SFTP path traversal is forbidden");
    }
    Ok(())
}

// Remote paths use POSIX syntax, independent of the backend OS. Do not
// use native Path::join, starts_with or component normalization for
// server-provided paths: Windows drive and separator rules differ.
fn posix_absolute(path: &Path) -> Result<&str> {
    let value = path.to_str().context("Non-UTF-8 remote canonical path")?;
    if !value.starts_with('/') || value.contains(['\\', ':'])
        || value.bytes().any(|b| b < 32 || b == 127)
        || (value != "/" && value[1..].split('/').any(|p| p.is_empty() || p == "." || p == ".."))
    {
        bail!("Invalid canonical POSIX SFTP path");
    }
    Ok(value)
}

fn remote_child(parent: &Path, name: &str) -> Result<PathBuf> {
    let parent = posix_absolute(parent)?;
    // Internal staging names are allowed only through this private
    // constructor; public input must pass validate_relative_path first.
    validate_relative_syntax(name)?;
    if name == "." || name.contains('/') { bail!("Invalid remote path component"); }
    Ok(PathBuf::from(format!("{}/{name}", parent.trim_end_matches('/'))))
}

pub(crate) fn remote_sibling(path: &Path, name: &str) -> Result<PathBuf> {
    let (parent, _) = posix_absolute(path)?.rsplit_once('/').context("Remote parent missing")?;
    remote_child(Path::new(if parent.is_empty() { "/" } else { parent }), name)
}

fn require_canonical(sftp: &ssh2::Sftp, path: &Path) -> Result<()> {
    let actual = sftp.realpath(path)?;
    if posix_absolute(&actual)? != posix_absolute(path)? {
        bail!("Remote path changed or contains a symbolic link");
    }
    Ok(())
}

fn resolve_directory(sftp: &ssh2::Sftp, relative_path: &str) -> Result<PathBuf> {
    validate_relative_path(relative_path)?;
    let mut path = sftp.realpath(Path::new("."))?;
    posix_absolute(&path)?;
    if !sftp.lstat(&path)?.is_dir() { bail!("Remote home is not a directory"); }
    if relative_path != "." {
        for part in relative_path.split('/') {
            path = remote_child(&path, part)?;
            if !sftp.lstat(&path)?.is_dir() {
                bail!("Remote path component is not a real directory");
            }
            require_canonical(sftp, &path)?;
        }
    }
    require_canonical(sftp, &path)?;
    Ok(path)
}

pub(crate) fn checked_regular_stat(sftp: &ssh2::Sftp, path: &Path) -> Result<ssh2::FileStat> {
    let stat = sftp.lstat(path)?;
    if !stat.is_file() { bail!("Remote item is not a regular file"); }
    require_canonical(sftp, path)?;
    Ok(stat)
}

// SFTP v3 attributes do not carry inode/device identity. These checks
// catch visible substitutions, not a malicious concurrent path swap.
pub(crate) fn same_attributes(a: &ssh2::FileStat, b: &ssh2::FileStat) -> bool {
    a.is_file() && b.is_file() && a.size == b.size && a.mtime == b.mtime
        && a.uid == b.uid && a.gid == b.gid && a.perm == b.perm
}

pub(crate) fn open_checked_regular(sftp: &ssh2::Sftp, path: &Path, flags: OpenFlags) -> Result<ssh2::File> {
    let before = checked_regular_stat(sftp, path)?;
    let mut file = sftp.open_mode(path, flags, 0, OpenType::File)?;
    let handle = file.stat()?;
    if !same_attributes(&before, &handle)
        || !same_attributes(&handle, &checked_regular_stat(sftp, path)?) {
        bail!("Remote file changed while opening");
    }
    Ok(file)
}

pub(crate) fn require_missing(sftp: &ssh2::Sftp, path: &Path) -> Result<()> {
    match sftp.lstat(path) {
        Err(err) if err.code() == ErrorCode::SFTP(2) => Ok(()),
        Err(err) => Err(err.into()),
        Ok(_) => { bail!("Remote destination already exists"); }
    }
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
    let canonical = resolve_directory(&sftp, &relative_path)?;
    let mut handle = sftp.opendir(&canonical)?;
    require_canonical(&sftp, &canonical)?;
    let mut entries = Vec::new();
    let mut truncated = false;
    let mut scanned = 0;
    loop {
        check()?;
        match handle.readdir() {
            Ok((name, stat)) => {
                scanned += 1;
                if scanned > MAX_SCANNED_ENTRIES {
                    truncated = true;
                    break;
                }
                // Skip internal staging, ambiguous/non-UTF-8 names and
                // special files. Never normalize an untrusted entry name
                // using the backend OS's native path semantics.
                let Some(name) = name.to_str() else { continue; };
                if name == "." || name == ".." || name.contains('/')
                    || validate_relative_path(name).is_err()
                    || !(stat.is_dir() || stat.is_file()) {
                    continue;
                }
                if entries.len() == MAX_ENTRIES {
                    truncated = true;
                    break;
                }
                entries.push(RemoteEntry {
                    name: name.to_owned(),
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
    require_canonical(&sftp, &canonical)?;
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
        for path in ["C:relative", "folder/D:drive", "a:b", &vec!["a"; 33].join("/")] {
            assert!(validate_relative_path(path).is_err(), "{path}");
        }
        for path in [".winkterm-upload-x.part", "dir/.WINKTERM-UPLOAD-x.part", ".winkterm-upload-dir/file"] {
            assert!(validate_relative_path(path).is_err(), "{path}");
        }
        for path in [".", "folder", "folder/child", ".ssh", "dir/winkterm-upload-file"] {
            assert!(validate_relative_path(path).is_ok(), "{path}");
        }
    }
}


/// Create exactly one directory under an already existing canonical parent.
#[derive(Serialize)]
pub struct DirectoryCreated {
    pub relative_path: String,
    pub created: bool,
}

pub fn create_directory_checked(
    target: SshTarget, username: String, credential: SshCredential,
    relative_path: String, store: &Store, check: &dyn Fn() -> Result<()>,
) -> Result<DirectoryCreated> {
    check()?;
    validate_relative_path(&relative_path)?;
    if relative_path == "." { bail!("A new directory name is required"); }
    credential.validate()?;
    let ssh = VerifiedSshSession::connect(target, store)?;
    check()?;
    ssh.authenticate(&username, &credential)?;
    check()?;
    drop(credential);
    let sftp = ssh.open_sftp()?;
    let (parent, name) = relative_path.rsplit_once('/')
        .map_or((".", relative_path.as_str()), |(dir, name)| (dir, name));
    let canonical_parent = resolve_directory(&sftp, parent)?;
    let remote = remote_child(&canonical_parent, name)?;
    require_missing(&sftp, &remote)?;
    // Re-resolve the entire parent chain immediately before mutation.
    if resolve_directory(&sftp, parent)? != canonical_parent {
        bail!("Remote directory parent changed");
    }
    require_missing(&sftp, &remote)?;
    check()?;
    // SFTP mkdir is non-recursive and fails on an existing name.
    // Request private permissions; the server may apply its own umask.
    sftp.mkdir(&remote, 0o700)?;
    // No automatic rollback: a later error does not prove that a remote
    // mkdir failed, nor that the name still refers to the created directory.
    if resolve_directory(&sftp, &relative_path)? != remote {
        bail!("Remote directory changed after creation");
    }
    check()?;
    Ok(DirectoryCreated { relative_path, created:true })
}

/// Rename one real file or directory within its existing parent.
pub fn validate_rename_path(path: &str, new_name: &str) -> Result<String> {
    validate_relative_path(path)?;
    validate_relative_path(new_name)?;
    if path == "." || new_name == "." || new_name.contains('/') || new_name.trim() != new_name {
        bail!("Invalid rename scope");
    }
    let (parent, old_name) = path.rsplit_once('/').map_or((".",path), |(p,n)|(p,n));
    if old_name == new_name { bail!("Source and destination are identical"); }
    let destination = if parent == "." { new_name.to_owned() } else { format!("{parent}/{new_name}") };
    validate_relative_path(&destination)?;
    Ok(destination)
}

#[derive(Serialize)]
pub struct EntryRenamed {
    pub old_path: String,
    pub relative_path: String,
    pub is_dir: bool,
}

fn checked_entry_stat(sftp: &ssh2::Sftp, path: &Path, is_dir: bool) -> Result<ssh2::FileStat> {
    let stat = sftp.lstat(path)?;
    if !(if is_dir { stat.is_dir() } else { stat.is_file() }) {
        bail!("Unexpected remote item type");
    }
    require_canonical(sftp,path)?;
    Ok(stat)
}

fn same_entry_attributes(a: &ssh2::FileStat, b: &ssh2::FileStat, is_dir: bool) -> bool {
    if !is_dir { return same_attributes(a,b); }
    a.is_dir() && b.is_dir() && a.size == b.size && a.mtime == b.mtime &&
        a.uid == b.uid && a.gid == b.gid && a.perm == b.perm
}

pub fn rename_entry_checked(
    target: SshTarget, username: String, credential: SshCredential,
    path: String, new_name: String, is_dir: bool, store: &Store,
    check: &dyn Fn() -> Result<()>,
) -> Result<EntryRenamed> {
    check()?;
    let relative_path = validate_rename_path(&path,&new_name)?;
    credential.validate()?;
    let ssh = VerifiedSshSession::connect(target,store)?;
    check()?;
    ssh.authenticate(&username,&credential)?;
    check()?;
    drop(credential);
    let sftp = ssh.open_sftp()?;
    let (parent,name) = path.rsplit_once('/').map_or((".",path.as_str()), |(p,n)|(p,n));
    let canonical = resolve_directory(&sftp,parent)?;
    let source = remote_child(&canonical,name)?;
    let destination = remote_child(&canonical,&new_name)?;
    let before = checked_entry_stat(&sftp,&source,is_dir)?;
    require_missing(&sftp,&destination)?;
    if resolve_directory(&sftp,parent)? != canonical ||
        !same_entry_attributes(&before,&checked_entry_stat(&sftp,&source,is_dir)?,is_dir) {
        bail!("Remote source or parent changed");
    }
    require_missing(&sftp,&destination)?;
    check()?;
    // Never request OVERWRITE, ATOMIC or NATIVE (the latter may use a
    // POSIX overwrite extension). No automatic retry or reverse rename.
    sftp.rename(&source,&destination,Some(RenameFlags::empty()))?;
    if resolve_directory(&sftp,parent)? != canonical ||
        !same_entry_attributes(&before,&checked_entry_stat(&sftp,&destination,is_dir)?,is_dir) {
        bail!("Remote rename could not be verified");
    }
    require_missing(&sftp,&source)?;
    check()?;
    Ok(EntryRenamed {old_path:path,relative_path,is_dir})
}

#[cfg(test)]
mod rename_tests {
    use super::*;
    #[test]
    fn same_parent_rename_only() {
        assert_eq!(validate_rename_path("folder/a","b").unwrap(),"folder/b");
        assert_eq!(validate_rename_path("a","新名稱").unwrap(),"新名稱");
        for (path,name) in [(".","a"),("a","a"),("a","."),("a",".."),("a","b/c"),
            ("a","/b"),("a",".WINKTERM-UPLOAD-test"),("../a","b"),("a"," b"),("a","b\\c")] {
            assert!(validate_rename_path(path,name).is_err());
        }
        let path = format!("{}/a","a".repeat(510));
        assert!(validate_rename_path(&path,"longer").is_err());
    }
}

/// Only an explicitly named regular file or empty real directory can be
/// deleted. The home, staging namespace and recursive deletion are excluded.
pub fn validate_delete_path(path: &str, confirmation: &str) -> Result<()> {
    validate_relative_path(path)?;
    if path == "." || path != confirmation { bail!("Invalid deletion scope or confirmation"); }
    Ok(())
}

#[derive(Serialize)]
pub struct EntryDeleted {
    pub relative_path: String,
    pub is_dir: bool,
    pub deleted: bool,
}

pub fn delete_entry_checked(
    target: SshTarget, username: String, credential: SshCredential,
    path: String, confirmation: String, is_dir: bool, store: &Store,
    check: &dyn Fn() -> Result<()>,
) -> Result<EntryDeleted> {
    check()?;
    validate_delete_path(&path,&confirmation)?;
    credential.validate()?;
    let ssh = VerifiedSshSession::connect(target,store)?;
    check()?;
    ssh.authenticate(&username,&credential)?;
    check()?;
    drop(credential);
    let sftp = ssh.open_sftp()?;
    let (parent,name) = path.rsplit_once('/').map_or((".",path.as_str()), |(p,n)|(p,n));
    let canonical = resolve_directory(&sftp,parent)?;
    let source = remote_child(&canonical,name)?;
    let before = checked_entry_stat(&sftp,&source,is_dir)?;
    if resolve_directory(&sftp,parent)? != canonical ||
        !same_entry_attributes(&before,&checked_entry_stat(&sftp,&source,is_dir)?,is_dir) {
        bail!("Remote source or parent changed");
    }
    check()?;
    // rmdir is a single server-side empty-directory operation. Never scan
    // and remove its contents, use a shell, or fall back to another kind.
    if is_dir { sftp.rmdir(&source)?; } else { sftp.unlink(&source)?; }
    if resolve_directory(&sftp,parent)? != canonical { bail!("Remote parent changed after deletion"); }
    require_missing(&sftp,&source)?;
    check()?;
    Ok(EntryDeleted {relative_path:path,is_dir,deleted:true})
}

#[cfg(test)]
mod delete_tests {
    use super::*;
    #[test]
    fn exact_delete_confirmation_and_relative_path_required() {
        assert!(validate_delete_path("dir/file","dir/file").is_ok());
        for (path,confirm) in [(".","."),("a","b"),("a",""),("../a","../a"),
            ("/etc/file","/etc/file"),("a//b","a//b"),(".WINKTERM-UPLOAD-x",".WINKTERM-UPLOAD-x")] {
            assert!(validate_delete_path(path,confirm).is_err());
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
    let path = resolve_new_file_parent(sftp, relative_path)?;
    checked_regular_stat(sftp, &path)?;
    Ok(path)
}

pub(crate) fn resolve_new_file_parent(sftp: &ssh2::Sftp, relative_path: &str) -> Result<PathBuf> {
    validate_relative_path(relative_path)?;
    if relative_path == "." { bail!("A file path is required"); }
    let (parent, filename) = relative_path.rsplit_once('/')
        .map_or((".", relative_path), |(dir, file)| (dir, file));
    remote_child(&resolve_directory(sftp, parent)?, filename)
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
    let mut source = open_checked_regular(&sftp, &remote, OpenFlags::READ)?;
    let stat = source.stat()?;
    if stat.size.is_none_or(|size| size > MAX_FILE_BYTES as u64) {
        bail!("Remote SFTP file size unavailable or exceeds download limit");
    }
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
    if stat.size != Some(bytes.len() as u64)
        || !same_attributes(&stat, &source.stat()?)
        || !same_attributes(&stat, &checked_regular_stat(&sftp, &remote)?) {
        bail!("Remote file changed during download");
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
    // Never automatically unlink a path after failure: SFTP does not
    // prove that the name still identifies our exclusively created file.
    require_missing(&sftp, &remote)?;
    check()?;
    let mut output = sftp.open_mode(
        &remote,
        OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
        0o600,
        OpenType::File,
    ).context("Remote file already exists or cannot be created")?;
    let result = (|| -> Result<()> {
        if !same_attributes(&output.stat()?, &checked_regular_stat(&sftp, &remote)?) {
            bail!("Remote upload path changed during creation");
        }
        for part in bytes.chunks(16 * 1024) {
            check()?;
            output.write_all(part)?;
        }
        check()?;
        output.flush()?;
        let final_stat = output.stat()?;
        if final_stat.size != Some(bytes.len() as u64)
            || !same_attributes(&final_stat, &checked_regular_stat(&sftp, &remote)?) {
            bail!("Remote upload changed during write");
        }
        check()?;
        Ok(())
    })();
    drop(output);
    result?;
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
    let mut file = open_checked_regular(&sftp, &remote, OpenFlags::READ)?;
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
    if !same_attributes(&stat, &after)
        || !same_attributes(&after, &checked_regular_stat(&sftp, &remote)?) {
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
