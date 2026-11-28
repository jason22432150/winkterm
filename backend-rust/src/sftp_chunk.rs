//! Experimental bounded, resumable SFTP upload with remote staging.
//! The session registry persists only metadata, not SSH passwords or keys.
//! Resumption survives HTTP/network interruptions *within the same backend
//! process*. A backend restart loses the registry and may orphan the remote
//! .winkterm-upload-<UUID>.part file; do not use for production data.
use crate::{
    sftp::{resolve_new_file_parent, validate_relative_path},
    ssh::{SshCredential, SshTarget, VerifiedSshSession},
    storage::{Store, UploadCheckpoint},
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
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub const MAX_UPLOAD_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_CHUNK_BYTES: usize = 256 * 1024;
const MAX_ACTIVE_UPLOADS: usize = 4;
/// Includes unacknowledged and restored upload sessions; caps one
/// account's ability to exhaust the global SFTP staging registry.
const MAX_UPLOADS_PER_OWNER: usize = 2;
const UPLOAD_LIFETIME: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Serialize)]
pub struct UploadStatus {
    pub upload_id: String,
    pub owner_id: String,
    pub relative_path: String,
    pub expected_sha256: String,
    pub offset: u64,
    pub total_bytes: u64,
    pub chunk_bytes: usize,
    pub expires_in_seconds: u64,
}

struct Upload {
    id: String,
    owner_id: String,
    host: String,
    port: u16,
    username: String,
    relative_path: String,
    remote_stage_name: String,
    total_bytes: u64,
    expected_sha256: String,
    offset: u64,
    started: Instant,
    created_at_secs: u64,
}

impl Upload {
    fn checkpoint(&self) -> UploadCheckpoint {
        UploadCheckpoint {
            id: self.id.clone(),
            owner_id: self.owner_id.clone(),
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            relative_path: self.relative_path.clone(),
            remote_stage_name: self.remote_stage_name.clone(),
            total_bytes: self.total_bytes,
            expected_sha256: self.expected_sha256.clone(),
            offset: self.offset,
            created_at_secs: self.created_at_secs,
        }
    }

    fn status(&self) -> UploadStatus {
        UploadStatus {
            upload_id: self.id.clone(),
            owner_id: self.owner_id.clone(),
            relative_path: self.relative_path.clone(),
            expected_sha256: self.expected_sha256.clone(),
            offset: self.offset,
            total_bytes: self.total_bytes,
            chunk_bytes: MAX_CHUNK_BYTES,
            expires_in_seconds: UPLOAD_LIFETIME.saturating_sub(self.started.elapsed()).as_secs(),
        }
    }

    fn check_actor(&self, actor: UploadActor<'_>) -> Result<()> {
        if !actor.is_admin && self.owner_id != actor.id {
            bail!("Upload not found for authenticated WinkTerm account");
        }
        Ok(())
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

#[derive(Clone, Copy)]
pub struct UploadActor<'a> {
    pub id: &'a str,
    pub is_admin: bool,
}
impl UploadActor<'_> {
    fn legacy() -> Self { Self { id: "legacy-admin", is_admin: true } }
}

#[derive(Default)]
pub struct UploadRegistry {
    // Keep owner ID alongside the inner lock so quota checks are atomic
    // without taking an Upload mutex while holding the registry lock.
    uploads: Mutex<HashMap<String, (String, Arc<Mutex<Upload>>)>>,
    persistence: Option<Arc<Store>>,
}

impl UploadRegistry {
    /// Restore metadata after restart. Real SSH host trust and remote
    /// staging bytes must still be freshly verified on subsequent requests.
    /// No passwords, passphrases, private keys or live sockets are restored.
    pub fn persistent(store: Arc<Store>) -> Result<Self> {
        let checkpoints = store.list_upload_checkpoints()?;
        if checkpoints.len() > MAX_ACTIVE_UPLOADS {
            bail!("Persistent SFTP checkpoints exceed maximum active upload count");
        }
        let now_secs = unix_secs()?;
        let mut uploads = HashMap::new();
        for entry in checkpoints {
            let target = SshTarget { host: entry.host.clone(), port: entry.port };
            target.validate()?;
            validate_relative_path(&entry.relative_path)?;
            validate_hex_sha256(&entry.expected_sha256)?;
            if !valid_owner_id(&entry.owner_id) || Uuid::parse_str(&entry.id).is_err()
                || entry.remote_stage_name != format!(".winkterm-upload-{}.part", entry.id)
                || entry.host != target.canonical_host()
                || entry.relative_path == "."
                || entry.username.trim().is_empty() || entry.username.len() > 128
                || entry.username.contains(&['\r', '\n', '\0'][..])
                || !(1..=MAX_UPLOAD_BYTES).contains(&entry.total_bytes)
                || entry.offset > entry.total_bytes
                || entry.created_at_secs == 0 || entry.created_at_secs > now_secs + 60
            {
                bail!("Invalid persistent SFTP checkpoint; refusing untrusted recovery");
            }
            let age = now_secs.saturating_sub(entry.created_at_secs);
            let started = Instant::now().checked_sub(Duration::from_secs(age))
                .unwrap_or_else(|| Instant::now() - UPLOAD_LIFETIME);
            let upload = Upload {
                id: entry.id.clone(),
                owner_id: entry.owner_id,
                host: entry.host,
                port: entry.port,
                username: entry.username,
                relative_path: entry.relative_path,
                remote_stage_name: entry.remote_stage_name,
                total_bytes: entry.total_bytes,
                expected_sha256: entry.expected_sha256,
                offset: entry.offset,
                started,
                created_at_secs: entry.created_at_secs,
            };
            uploads.insert(upload.id.clone(), (upload.owner_id.clone(), Arc::new(Mutex::new(upload))));
        }
        Ok(Self { uploads: Mutex::new(uploads), persistence: Some(store) })
    }

    fn advance(&self, id: &str, old: u64, new: u64) -> Result<()> {
        if let Some(store) = &self.persistence {
            store.advance_upload_checkpoint(id, old, new)?;
        }
        Ok(())
    }

    fn remove_record(&self, id: &str) -> Result<()> {
        if let Some(store) = &self.persistence {
            store.remove_upload_checkpoint(id)?;
        }
        if let Ok(mut uploads) = self.uploads.lock() {
            uploads.remove(id);
        }
        Ok(())
    }

    fn reserve(
        &self, target: &SshTarget, username: &str, relative_path: &str,
        total_bytes: u64, expected_sha256: &str,
    ) -> Result<(String, Arc<Mutex<Upload>>)> {
        self.reserve_owned(target, username, relative_path, total_bytes, expected_sha256, "legacy-admin")
    }

    fn reserve_owned(
        &self, target: &SshTarget, username: &str, relative_path: &str,
        total_bytes: u64, expected_sha256: &str, owner_id: &str,
    ) -> Result<(String, Arc<Mutex<Upload>>)> {
        if !valid_owner_id(owner_id) { bail!("Invalid upload owner identity"); }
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
        if uploads.values().filter(|(owner, _)| owner == owner_id).count()
            >= MAX_UPLOADS_PER_OWNER {
            bail!("This WinkTerm account has reached its SFTP upload limit");
        }
        let id = Uuid::new_v4().to_string();
        let upload = Arc::new(Mutex::new(Upload {
            id: id.clone(),
            owner_id: owner_id.into(),
            host: target.canonical_host(),
            port: target.port,
            username: username.into(),
            relative_path: relative_path.into(),
            remote_stage_name: format!(".winkterm-upload-{id}.part"),
            total_bytes,
            expected_sha256: expected_sha256.into(),
            offset: 0,
            started: Instant::now(),
            created_at_secs: unix_secs()?,
        }));
        uploads.insert(id.clone(), (owner_id.into(), upload.clone()));
        Ok((id, upload))
    }

    fn get(&self, id: &str) -> Result<Arc<Mutex<Upload>>> {
        if Uuid::parse_str(id).is_err() {
            bail!("Invalid upload identifier");
        }
        self.uploads.lock().map_err(|_| anyhow!("Upload registry poisoned"))?
            .get(id).map(|(_, upload)| upload.clone())
            .ok_or_else(|| anyhow!("Upload session not found"))
    }

    fn remove(&self, id: &str) {
        if let Ok(mut sessions) = self.uploads.lock() {
            sessions.remove(id);
        }
    }

    /// Caller must authenticate to the SSH server before exposing these
    /// records over HTTP. The shared web access key alone is not sufficient
    /// to enumerate another remote account's staged upload metadata.
    pub fn list_for(&self, target: &SshTarget, username: &str) -> Result<Vec<UploadStatus>> {
        self.list_for_actor(target, username, UploadActor::legacy())
    }

    pub fn list_for_actor(
        &self, target: &SshTarget, username: &str, actor: UploadActor<'_>,
    ) -> Result<Vec<UploadStatus>> {
        target.validate()?;
        let items = self.uploads.lock()
            .map_err(|_| anyhow!("Upload registry poisoned"))?
            .values().map(|(_, upload)| upload.clone()).collect::<Vec<_>>();
        let mut statuses = Vec::new();
        for item in items {
            let upload = item.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
            if upload.check_owner(target, username).is_ok() && upload.check_actor(actor).is_ok() {
                statuses.push(upload.status());
            }
        }
        statuses.sort_by(|a, b| a.upload_id.cmp(&b.upload_id));
        Ok(statuses)
    }

    pub fn status(&self, id: &str, target: &SshTarget, username: &str) -> Result<UploadStatus> {
        self.status_as(id, target, username, UploadActor::legacy())
    }

    pub fn status_as(&self, id: &str, target: &SshTarget, username: &str, actor: UploadActor<'_>) -> Result<UploadStatus> {
        let state = self.get(id)?;
        let guard = state.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        guard.check_actor(actor)?;
        guard.check_identity(target, username)?;
        Ok(guard.status())
    }

    pub fn start(
        &self, target: SshTarget, username: String, credential: SshCredential,
        relative_path: String, total_bytes: u64, expected_sha256: String, store: &Store,
    ) -> Result<UploadStatus> {
        self.start_owned(target, username, credential, relative_path, total_bytes,
            expected_sha256, store, "legacy-admin")
    }

    pub fn start_owned(
        &self, target: SshTarget, username: String, credential: SshCredential,
        relative_path: String, total_bytes: u64, expected_sha256: String,
        store: &Store, owner_id: &str,
    ) -> Result<UploadStatus> {
        self.start_owned_checked(
            target, username, credential, relative_path, total_bytes,
            expected_sha256, store, owner_id, &|| Ok(()),
        )
    }

    pub fn start_owned_checked(
        &self, target: SshTarget, username: String, credential: SshCredential,
        relative_path: String, total_bytes: u64, expected_sha256: String,
        store: &Store, owner_id: &str, check: &dyn Fn() -> Result<()>,
    ) -> Result<UploadStatus> {
        check()?;
        credential.validate()?;
        let (id, upload) = self.reserve_owned(
            &target, &username, &relative_path, total_bytes, &expected_sha256, owner_id
        )?;
        let result = (|| -> Result<()> {
            let ssh = connect(&target, &username, &credential, store)?;
            check()?;
            let sftp = ssh.open_sftp()?;
            let final_path = resolve_new_file_parent(&sftp, &relative_path)?;
            if sftp.lstat(&final_path).is_ok() {
                bail!("Destination already exists");
            }
            let remote_stage = final_path.with_file_name(&upload.lock()
                .map_err(|_| anyhow!("Upload session poisoned"))?.remote_stage_name);
            check()?;
            let mut stage = sftp.open_mode(
                &remote_stage,
                OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
                0o600,
                OpenType::File,
            ).context("Unable to create exclusive SFTP stage file")?;
            stage.flush()?;
            drop(stage);
            if let Err(err) = check() {
                // No SQLite checkpoint exists yet; only unlink our own
                // exclusively created staging file.
                let _ = sftp.unlink(&remote_stage);
                return Err(err);
            }
            // Save only metadata after remote exclusive creation. If SQLite
            // fails, best-effort remove the stage instead of acknowledging it.
            let checkpoint = upload.lock()
                .map_err(|_| anyhow!("Upload session poisoned"))?.checkpoint();
            if let Some(store) = &self.persistence {
                if let Err(err) = store.save_upload_checkpoint(&checkpoint) {
                    let _ = sftp.unlink(&remote_stage);
                    return Err(err);
                }
            }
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
        self.write_as(id, target, username, credential, offset, encoded, chunk_sha256,
            store, UploadActor::legacy())
    }

    pub fn write_as(
        &self, id: &str, target: SshTarget, username: String, credential: SshCredential,
        offset: u64, encoded: &str, chunk_sha256: &str, store: &Store, actor: UploadActor<'_>,
    ) -> Result<UploadStatus> {
        self.write_as_checked(
            id, target, username, credential, offset, encoded, chunk_sha256,
            store, actor, &|| Ok(()),
        )
    }

    pub fn write_as_checked(
        &self, id: &str, target: SshTarget, username: String, credential: SshCredential,
        offset: u64, encoded: &str, chunk_sha256: &str, store: &Store, actor: UploadActor<'_>,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<UploadStatus> {
        check()?;
        credential.validate()?;
        let bytes = decode_chunk(encoded, chunk_sha256)?;
        let session = self.get(id)?;
        let mut upload = session.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        upload.check_actor(actor)?;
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
        check()?;
        let sftp = ssh.open_sftp()?;
        let stage_path = checked_remote_stage(&sftp, &upload)?;
        let stat = sftp.stat(&stage_path)?;
        if stat.size != Some(upload.offset) {
            // Crash window: SSH bytes can be durably written before the
            // SQLite offset transaction commits. Only accept a fully
            // matching retry of the entire unacknowledged chunk; never
            // silently adopt arbitrary remote data or partial writes.
            if offset == upload.offset
                && stat.size == Some(upload.offset + bytes.len() as u64)
            {
                let mut file = sftp.open(&stage_path)?;
                file.seek(SeekFrom::Start(offset))?;
                let mut remote = vec![0; bytes.len()];
                file.read_exact(&mut remote)?;
                if remote == bytes {
                    check()?;
                    self.advance(&upload.id, upload.offset, upload.offset + bytes.len() as u64)?;
                    upload.offset += bytes.len() as u64;
                    return Ok(upload.status());
                }
            }
            bail!("Remote stage length diverged; abort or retry exactly the last chunk");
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
        // A large remote write may span multiple blocking libssh2 calls.
        // Recheck before every bounded write rather than accepting an
        // entire 256 KiB chunk after a token is revoked.
        for part in bytes.chunks(16 * 1024) {
            check()?;
            writer.write_all(part)?;
        }
        check()?;
        writer.flush()?;
        drop(writer);
        let mut reader = sftp.open(&stage_path)?;
        reader.seek(SeekFrom::Start(offset))?;
        let mut verified = vec![0; bytes.len()];
        reader.read_exact(&mut verified)?;
        if verified != bytes || sftp.stat(&stage_path)?.size != Some(offset + bytes.len() as u64) {
            bail!("Chunk verification failed; staged file may need to be aborted");
        }
        check()?;
        self.advance(&upload.id, upload.offset, upload.offset + bytes.len() as u64)?;
        upload.offset += bytes.len() as u64;
        Ok(upload.status())
    }

    pub fn finish(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store,
    ) -> Result<UploadStatus> {
        self.finish_as(id, target, username, credential, store, UploadActor::legacy())
    }

    pub fn finish_as(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store, actor: UploadActor<'_>,
    ) -> Result<UploadStatus> {
        self.finish_as_checked(id, target, username, credential, store, actor, &|| Ok(()))
    }

    pub fn finish_as_checked(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store, actor: UploadActor<'_>,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<UploadStatus> {
        check()?;
        credential.validate()?;
        let session = self.get(id)?;
        let upload = session.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        upload.check_actor(actor)?;
        upload.check_identity(&target, &username)?;
        if upload.offset != upload.total_bytes {
            bail!("Upload is incomplete");
        }
        let ssh = connect(&target, &username, &credential, store)?;
        check()?;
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
            check()?;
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
        // Critical authorization boundary: never promote a staging file
        // after the key that initiated this request was revoked/rotated.
        // A revocation racing with the individual server-side rename
        // remains non-atomic and is documented as a residual limitation.
        check()?;
        // Important: None *defaults to OVERWRITE* in libssh2. Explicitly
        // pass no OVERWRITE flag; compliant SFTP servers refuse collisions.
        // This is NOT a guaranteed atomic no-replace operation on all servers.
        sftp.rename(&stage, &final_path, Some(RenameFlags::empty()))
            .context("Remote SFTP rename failed or destination exists")?;
        let status = upload.status();
        self.remove_record(id)?;
        Ok(status)
    }

    pub fn abort(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store,
    ) -> Result<bool> {
        self.abort_as(id, target, username, credential, store, UploadActor::legacy())
    }

    pub fn abort_as(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store, actor: UploadActor<'_>,
    ) -> Result<bool> {
        self.abort_as_checked(id, target, username, credential, store, actor, &|| Ok(()))
    }

    pub fn abort_as_checked(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store, actor: UploadActor<'_>,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<bool> {
        check()?;
        credential.validate()?;
        let session = self.get(id)?;
        let upload = session.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        upload.check_actor(actor)?;
        // Even an expired session can be aborted to remove its remote stage.
        upload.check_owner(&target, &username)?;
        let ssh = connect(&target, &username, &credential, store)?;
        check()?;
        let sftp = ssh.open_sftp()?;
        let remote_final = resolve_new_file_parent(&sftp, &upload.relative_path)?;
        let stage = remote_final.with_file_name(&upload.remote_stage_name);
        match sftp.lstat(&stage) {
            // If someone already deleted the staging file, clear the stale
            // checkpoint only after authenticating to the same SSH account.
            Err(err) if err.code() == ssh2::ErrorCode::SFTP(2) => {}
            Err(err) => return Err(err.into()),
            Ok(_) => {
                let checked = checked_remote_stage(&sftp, &upload)?;
                check()?;
                sftp.unlink(&checked)?;
            }
        }
        self.remove_record(id)?;
        Ok(true)
    }
}

fn valid_owner_id(id: &str) -> bool {
    (3..=64).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn unix_secs() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)
        .context("System time is before the Unix epoch")?.as_secs())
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
        // Distinct WinkTerm owners fill the global cap without violating
        // the per-owner quota, even while sharing one remote SSH login.
        for i in 0..MAX_ACTIVE_UPLOADS {
            let owner = format!("operator-{i}");
            let (id, upload) = reg.reserve_owned(
                &target, "alice", "folder/file", 1234, &"0".repeat(64), &owner
            ).unwrap();
            assert!(upload.lock().unwrap().check_identity(&target, "alice").is_ok());
            assert!(reg.status(&id, &target, "bob").is_err());
        }
        assert!(reg.reserve(&target, "alice", "last", 10, &"0".repeat(64)).is_err());
        assert!(reg.reserve(&target, "alice", "../bad", 10, &"0".repeat(64)).is_err());
    }
}


#[cfg(test)]
mod owner_access_tests {
    use super::*;

    #[test]
    fn web_owners_are_isolated_even_with_the_same_remote_ssh_account() {
        let registry = UploadRegistry::default();
        let ssh = SshTarget { host: "example.org".into(), port: 22 };
        let (id, upload) = registry.reserve_owned(
            &ssh, "shared-ssh-user", "notes.txt", 100, &"a".repeat(64), "alice"
        ).unwrap();
        assert_eq!(upload.lock().unwrap().owner_id, "alice");
        let alice = UploadActor { id: "alice", is_admin: false };
        let bob = UploadActor { id: "bob", is_admin: false };
        let admin = UploadActor { id: "root", is_admin: true };
        assert_eq!(registry.status_as(&id, &ssh, "shared-ssh-user", alice).unwrap().owner_id, "alice");
        assert!(registry.status_as(&id, &ssh, "shared-ssh-user", bob).is_err());
        assert!(registry.list_for_actor(&ssh, "shared-ssh-user", bob).unwrap().is_empty());
        assert_eq!(registry.list_for_actor(&ssh, "shared-ssh-user", alice).unwrap().len(), 1);
        assert_eq!(registry.list_for_actor(&ssh, "shared-ssh-user", admin).unwrap().len(), 1);
        assert!(upload.lock().unwrap().check_actor(bob).is_err());
        assert!(upload.lock().unwrap().check_actor(admin).is_ok());
    }

    #[test]
    fn migrated_upload_records_are_only_visible_to_admin() {
        let registry = UploadRegistry::default();
        let ssh = SshTarget { host: "example.org".into(), port: 22 };
        let (id, _) = registry.reserve(&ssh, "remote", "old.txt", 100, &"a".repeat(64)).unwrap();
        assert!(registry.status_as(
            &id, &ssh, "remote", UploadActor { id: "alice", is_admin: false },
        ).is_err());
        assert!(registry.status_as(
            &id, &ssh, "remote", UploadActor { id: "root", is_admin: true },
        ).is_ok());
    }
}


#[cfg(test)]
mod per_owner_quota_tests {
    use super::*;
    #[test]
    fn individual_upload_quota_cannot_exhaust_shared_capacity() {
        let registry = UploadRegistry::default();
        let target = SshTarget { host: "example.org".into(), port: 22 };
        let create = |owner: &str, filename: &str| {
            registry.reserve_owned(
                &target, "shared-remote", filename, 16, &"a".repeat(64), owner
            )
        };
        let (a1, _) = create("alice", "a1.txt").unwrap();
        let (a2, _) = create("alice", "a2.txt").unwrap();
        assert!(create("alice", "a3.txt").is_err());
        let (_, _) = create("bob", "b1.txt").unwrap();
        let (_, _) = create("bob", "b2.txt").unwrap();
        assert!(create("charlie", "c1.txt").is_err(), "Global cap must also apply");
        registry.remove(&a1);
        let (_, _) = create("charlie", "c1.txt").unwrap();
        assert!(registry.status_as(&a2, &target, "shared-remote",
            UploadActor { id: "alice", is_admin: false }).is_ok());
    }
}
