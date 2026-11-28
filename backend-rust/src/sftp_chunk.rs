//! Experimental bounded, resumable SFTP upload with remote staging.
//! The session registry persists only metadata, not SSH passwords or keys.
//! Resumption survives HTTP/network interruptions *within the same backend
//! process*. A backend restart loses the registry and may orphan the remote
//! .winkterm-upload-<UUID>.part file; do not use for production data.
use crate::{
    sftp::{resolve_new_file_parent, validate_relative_path},
    ssh::{SshCredential, SshTarget, VerifiedSshSession},
    storage::Store,
};
use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use sha2::{Digest, Sha256};
use ssh2::{OpenFlags, OpenType, RenameFlags};
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub const MAX_UPLOAD_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_CHUNK_BYTES: usize = 256 * 1024;
const MAX_ACTIVE_UPLOADS: usize = 4;
const UPLOAD_LIFETIME: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Serialize)]
pub struct UploadStatus {
    pub upload_id: String,
    pub relative_path: String,
    pub offset: u64,
    pub total_bytes: u64,
    pub chunk_bytes: usize,
    pub expires_in_seconds: u64,
}

struct Upload {
    id: String,
    host: String,
    port: u16,
    username: String,
    relative_path: String,
    remote_stage_name: String,
    total_bytes: u64,
    expected_sha256: String,
    offset: u64,
    started: Instant,
}

impl Upload {
    fn status(&self) -> UploadStatus {
        UploadStatus {
            upload_id: self.id.clone(),
            relative_path: self.relative_path.clone(),
            offset: self.offset,
            total_bytes: self.total_bytes,
            chunk_bytes: MAX_CHUNK_BYTES,
            expires_in_seconds: UPLOAD_LIFETIME.saturating_sub(self.started.elapsed()).as_secs(),
        }
    }

    fn check_owner(&self, target: &SshTarget, username: &str) -> Result<()> {
        if self.host != target.canonical_host() || self.port != target.port || self.username != username {
            bail!("SSH upload target identity mismatch");
        }
        Ok(())
    }

    fn check_identity(&self, target: &SshTarget, username: &str) -> Result<()> {
        self.check_owner(target, username)?;
        if self.started.elapsed() >= UPLOAD_LIFETIME {
            bail!("Upload session expired; use authenticated abort for staged-file cleanup");
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct UploadRegistry {
    uploads: Mutex<HashMap<String, Arc<Mutex<Upload>>>>,
}

impl UploadRegistry {
    fn reserve(
        &self, target: &SshTarget, username: &str, relative_path: &str,
        total_bytes: u64, expected_sha256: &str,
    ) -> Result<(String, Arc<Mutex<Upload>>)> {
        target.validate()?;
        validate_relative_path(relative_path)?;
        if relative_path == "." || username.is_empty() || username.len() > 128 ||
            username.contains(&['\r', '\n', '\0'][..])
        {
            bail!("Invalid resumable upload destination or user");
        }
        if !(1..=MAX_UPLOAD_BYTES).contains(&total_bytes) {
            bail!("Resumable upload size is out of bounds");
        }
        validate_hex_sha256(expected_sha256)?;
        let mut uploads = self.uploads.lock().map_err(|_| anyhow!("Upload registry poisoned"))?;
        if uploads.len() >= MAX_ACTIVE_UPLOADS {
            bail!("Too many active SFTP uploads; abort one before starting another");
        }
        let id = Uuid::new_v4().to_string();
        let upload = Arc::new(Mutex::new(Upload {
            id: id.clone(),
            host: target.canonical_host(),
            port: target.port,
            username: username.into(),
            relative_path: relative_path.into(),
            remote_stage_name: format!(".winkterm-upload-{id}.part"),
            total_bytes,
            expected_sha256: expected_sha256.into(),
            offset: 0,
            started: Instant::now(),
        }));
        uploads.insert(id.clone(), upload.clone());
        Ok((id, upload))
    }

    fn get(&self, id: &str) -> Result<Arc<Mutex<Upload>>> {
        if Uuid::parse_str(id).is_err() {
            bail!("Invalid upload identifier");
        }
        self.uploads.lock().map_err(|_| anyhow!("Upload registry poisoned"))?
            .get(id).cloned().ok_or_else(|| anyhow!("Upload session not found"))
    }

    fn remove(&self, id: &str) {
        if let Ok(mut sessions) = self.uploads.lock() {
            sessions.remove(id);
        }
    }

    pub fn status(&self, id: &str, target: &SshTarget, username: &str) -> Result<UploadStatus> {
        let state = self.get(id)?;
        let guard = state.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        guard.check_identity(target, username)?;
        Ok(guard.status())
    }

    pub fn start(
        &self, target: SshTarget, username: String, credential: SshCredential,
        relative_path: String, total_bytes: u64, expected_sha256: String, store: &Store,
    ) -> Result<UploadStatus> {
        credential.validate()?;
        let (id, upload) = self.reserve(&target, &username, &relative_path, total_bytes, &expected_sha256)?;
        let result = (|| -> Result<()> {
            let ssh = connect(&target, &username, &credential, store)?;
            let sftp = ssh.open_sftp()?;
            let final_path = resolve_new_file_parent(&sftp, &relative_path)?;
            if sftp.lstat(&final_path).is_ok() {
                bail!("Destination already exists");
            }
            let remote_stage = final_path.with_file_name(&upload.lock()
                .map_err(|_| anyhow!("Upload session poisoned"))?.remote_stage_name);
            let mut stage = sftp.open_mode(
                &remote_stage,
                OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
                0o600,
                OpenType::File,
            ).context("Unable to create exclusive SFTP stage file")?;
            stage.flush()?;
            Ok(())
        })();
        if let Err(err) = result {
            self.remove(&id);
            return Err(err);
        }
        let status = upload.lock().map_err(|_| anyhow!("Upload session poisoned"))?.status();
        Ok(status)
    }

    pub fn write(
        &self, id: &str, target: SshTarget, username: String, credential: SshCredential,
        offset: u64, encoded: &str, chunk_sha256: &str, store: &Store,
    ) -> Result<UploadStatus> {
        credential.validate()?;
        let bytes = decode_chunk(encoded, chunk_sha256)?;
        let session = self.get(id)?;
        let mut upload = session.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        upload.check_identity(&target, &username)?;
        if offset.checked_add(bytes.len() as u64).is_none_or(|end| end > upload.total_bytes) {
            bail!("Chunk exceeds total upload size");
        }
        if offset > upload.offset || (offset < upload.offset
            && offset + bytes.len() as u64 > upload.offset)
        {
            bail!("Out-of-order SFTP chunk");
        }
        let ssh = connect(&target, &username, &credential, store)?;
        let sftp = ssh.open_sftp()?;
        let stage_path = checked_remote_stage(&sftp, &upload)?;
        let stat = sftp.stat(&stage_path)?;
        if stat.size != Some(upload.offset) {
            bail!("Remote stage length has diverged; abort the upload");
        }
        if offset < upload.offset {
            // Idempotent retry only when the previously accepted bytes match.
            let mut file = sftp.open(&stage_path)?;
            file.seek(SeekFrom::Start(offset))?;
            let mut remote = vec![0; bytes.len()];
            file.read_exact(&mut remote)?;
            if remote != bytes {
                bail!("Conflicting replayed chunk");
            }
            return Ok(upload.status());
        }
        let mut writer = sftp.open_mode(
            &stage_path, OpenFlags::WRITE, 0o600, OpenType::File,
        )?;
        if !writer.stat()?.is_file() || writer.stat()?.size != Some(upload.offset) {
            bail!("Remote staging file changed");
        }
        writer.seek(SeekFrom::Start(offset))?;
        writer.write_all(&bytes)?;
        writer.flush()?;
        drop(writer);
        let mut reader = sftp.open(&stage_path)?;
        reader.seek(SeekFrom::Start(offset))?;
        let mut verified = vec![0; bytes.len()];
        reader.read_exact(&mut verified)?;
        if verified != bytes || sftp.stat(&stage_path)?.size != Some(offset + bytes.len() as u64) {
            bail!("Chunk verification failed; staged file may need to be aborted");
        }
        upload.offset += bytes.len() as u64;
        Ok(upload.status())
    }

    pub fn finish(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store,
    ) -> Result<UploadStatus> {
        credential.validate()?;
        let session = self.get(id)?;
        let upload = session.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        upload.check_identity(&target, &username)?;
        if upload.offset != upload.total_bytes {
            bail!("Upload is incomplete");
        }
        let ssh = connect(&target, &username, &credential, store)?;
        let sftp = ssh.open_sftp()?;
        let stage = checked_remote_stage(&sftp, &upload)?;
        if sftp.stat(&stage)?.size != Some(upload.total_bytes) {
            bail!("Remote stage size changed");
        }
        let mut input = sftp.open(&stage)?;
        let mut digest = Sha256::new();
        let mut total = 0u64;
        let mut buffer = [0u8; 32 * 1024];
        loop {
            let n = input.read(&mut buffer)?;
            if n == 0 { break; }
            total += n as u64;
            if total > MAX_UPLOAD_BYTES { bail!("Remote stage exceeds maximum size"); }
            digest.update(&buffer[..n]);
        }
        drop(input);
        let actual = format!("{:x}", digest.finalize());
        if total != upload.total_bytes || actual != upload.expected_sha256 {
            bail!("Final staged-file checksum did not match");
        }
        let final_path = resolve_new_file_parent(&sftp, &upload.relative_path)?;
        if sftp.lstat(&final_path).is_ok() {
            bail!("Destination file already exists");
        }
        // Important: None *defaults to OVERWRITE* in libssh2. Explicitly
        // pass no OVERWRITE flag; compliant SFTP servers refuse collisions.
        // This is NOT a guaranteed atomic no-replace operation on all servers.
        sftp.rename(&stage, &final_path, Some(RenameFlags::empty()))
            .context("Remote SFTP rename failed or destination exists")?;
        let status = upload.status();
        self.remove(id);
        Ok(status)
    }

    pub fn abort(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store,
    ) -> Result<bool> {
        credential.validate()?;
        let session = self.get(id)?;
        let upload = session.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        // Even an expired session can be aborted to remove its remote stage.
        upload.check_owner(&target, &username)?;
        let ssh = connect(&target, &username, &credential, store)?;
        let sftp = ssh.open_sftp()?;
        let stage = checked_remote_stage(&sftp, &upload)?;
        sftp.unlink(&stage)?;
        self.remove(id);
        Ok(true)
    }
}

fn connect(target: &SshTarget, username: &str, credential: &SshCredential, store: &Store) -> Result<VerifiedSshSession> {
    let ssh = VerifiedSshSession::connect(target.clone(), store)?;
    ssh.authenticate(username, credential)?;
    Ok(ssh)
}

fn checked_remote_stage(sftp: &ssh2::Sftp, upload: &Upload) -> Result<std::path::PathBuf> {
    let final_path = resolve_new_file_parent(sftp, &upload.relative_path)?;
    let stage = final_path.with_file_name(&upload.remote_stage_name);
    if !sftp.lstat(&stage)?.is_file() || sftp.realpath(&stage)? != stage {
        bail!("SFTP staging file is not an unchanged regular file");
    }
    Ok(stage)
}

pub fn validate_hex_sha256(hash: &str) -> Result<()> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        bail!("Expected a lowercase SHA-256 hex digest");
    }
    Ok(())
}

pub fn decode_chunk(encoded: &str, hash: &str) -> Result<Vec<u8>> {
    validate_hex_sha256(hash)?;
    if encoded.is_empty() || encoded.len() > (MAX_CHUNK_BYTES + 2) / 3 * 4 {
        bail!("SFTP chunk exceeds 256 KiB");
    }
    let bytes = STANDARD.decode(encoded).context("Invalid chunk base64")?;
    if bytes.is_empty() || bytes.len() > MAX_CHUNK_BYTES {
        bail!("SFTP chunk exceeds 256 KiB");
    }
    if format!("{:x}", Sha256::digest(&bytes)) != hash {
        bail!("SFTP chunk checksum mismatch");
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_chunks_and_bounds() {
        let hash = format!("{:x}", Sha256::digest(b"abc"));
        assert_eq!(decode_chunk("YWJj", &hash).unwrap(), b"abc");
        assert!(decode_chunk("YWJj", &"0".repeat(64)).is_err());
        assert!(decode_chunk("?", &hash).is_err());
        assert!(decode_chunk(&"A".repeat((MAX_CHUNK_BYTES + 2) / 3 * 4 + 4), &hash).is_err());
    }

    #[test]
    fn expired_uploads_can_still_be_cleaned_by_the_same_remote_identity() {
        let reg = UploadRegistry::default();
        let host = SshTarget { host: "example.org".into(), port: 22 };
        let (id, upload) = reg.reserve(&host, "alice", "notes.txt", 12, &"a".repeat(64)).unwrap();
        {
            let mut state = upload.lock().unwrap();
            state.started = Instant::now() - UPLOAD_LIFETIME - Duration::from_secs(1);
            assert!(state.check_identity(&host, "alice").is_err());
            assert!(state.check_owner(&host, "alice").is_ok());
            assert!(state.check_owner(&host, "eve").is_err());
        }
        assert!(reg.status(&id, &host, "alice").is_err());
    }

    #[test]
    fn session_limits_and_host_binding() {
        let reg = UploadRegistry::default();
        let target = SshTarget { host: "example.org".into(), port: 22 };
        for _ in 0..MAX_ACTIVE_UPLOADS {
            let (id, upload) = reg.reserve(&target, "alice", "folder/file", 1234, &"0".repeat(64)).unwrap();
            assert!(upload.lock().unwrap().check_identity(&target, "alice").is_ok());
            assert!(reg.status(&id, &target, "bob").is_err());
        }
        assert!(reg.reserve(&target, "alice", "last", 10, &"0".repeat(64)).is_err());
        assert!(reg.reserve(&target, "alice", "../bad", 10, &"0".repeat(64)).is_err());
    }
}
