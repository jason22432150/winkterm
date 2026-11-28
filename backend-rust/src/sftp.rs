//! Read-only, bounded SFTP directory listing beneath the authenticated
//! remote account's canonical home directory. No server-side file paths,
//! uploads, downloads, or credential persistence in this Alpha.
use crate::{
    ssh::{SshCredential, SshTarget, VerifiedSshSession},
    storage::Store,
};
use anyhow::{bail, Result};
use serde::Serialize;
use ssh2::ErrorCode;
use std::path::Path;

const MAX_ENTRIES: usize = 200;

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
    target: SshTarget,
    username: String,
    credential: SshCredential,
    relative_path: String,
    store: &Store,
) -> Result<DirectoryListing> {
    validate_relative_path(&relative_path)?;
    credential.validate()?;
    let ssh = VerifiedSshSession::connect(target, store)?;
    ssh.authenticate(&username, &credential)?;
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
