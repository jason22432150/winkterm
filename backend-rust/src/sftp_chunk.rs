//! Experimental bounded, resumable SFTP upload with remote staging.
//! The session registry persists only metadata, not SSH passwords or keys.
//! Persisted checkpoints survive restarts; expired checkpoints retain only
//! the authenticated abort path. Background retirement never connects to SSH
//! or deletes remote files. Do not use this Alpha for production data.
use crate::{
    sftp::{resolve_new_file_parent, validate_relative_path, remote_sibling,
        checked_regular_stat, open_checked_regular, require_missing, same_attributes},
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
// Include expired cleanup records in a separate hard cap. Never silently
// discard remote cleanup evidence or allow an unlimited orphan backlog.
const MAX_RETAINED_UPLOADS: usize = 16;
const MAX_RETAINED_PER_OWNER: usize = 4;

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
    restored_age: Duration,
    created_at_secs: u64,
    // Terminal intent is recorded before attempting a remote mutation.
    // Its outcome can be unknown after a crash or network failure.
    remote_done: bool,
}

impl Upload {
    fn age(&self) -> Duration {
        self.restored_age.saturating_add(self.started.elapsed())
    }

    fn expired(&self) -> bool { self.age() >= UPLOAD_LIFETIME }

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
            expires_in_seconds: if self.remote_done { 0 } else { UPLOAD_LIFETIME.saturating_sub(self.age()).as_secs() },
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
        if self.remote_done { bail!("Upload already ended; authenticate and abort to clear remaining metadata"); }
        if self.expired() {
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

struct Entry {
    owner: String,
    upload: Arc<Mutex<Upload>>,
    retired: bool,
    published: bool,
}

#[derive(Default)]
pub struct UploadRegistry {
    // The registry mutex serializes acquisition of handles and retirement.
    // Never wait for an Upload mutex while holding this registry mutex:
    // finish/abort take the locks in the opposite order.
    uploads: Mutex<HashMap<String, Entry>>,
    persistence: Option<Arc<Store>>,
}

fn retire_expired(entries: &mut HashMap<String, Entry>) -> usize {
    let mut count = 0;
    for entry in entries.values_mut() {
        if entry.retired || Arc::strong_count(&entry.upload) != 1 {
            continue;
        }
        if entry.upload.try_lock().is_ok_and(|upload| upload.remote_done || upload.expired()) {
            entry.retired = true;
            count += 1;
        }
    }
    count
}

impl UploadRegistry {
    /// Restore metadata after restart. Real SSH host trust and remote
    /// staging bytes must still be freshly verified on subsequent requests.
    /// No passwords, passphrases, private keys or live sockets are restored.
    pub fn persistent(store: Arc<Store>) -> Result<Self> {
        let checkpoints = store.list_upload_checkpoint_states()?;
        if checkpoints.len() > MAX_RETAINED_UPLOADS {
            bail!("Persistent SFTP checkpoints exceed maximum retained upload count");
        }
        let now_secs = unix_secs()?;
        let mut uploads = HashMap::new();
        for (entry, terminal_intent) in checkpoints {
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
            let age = Duration::from_secs(now_secs.saturating_sub(entry.created_at_secs));
            // Do not subtract wall-clock ages from a potentially recent
            // monotonic clock (e.g. an OS reboot). Add elapsed time instead.
            let retired = terminal_intent || age >= UPLOAD_LIFETIME;
            let started = Instant::now();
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
                restored_age: age,
                created_at_secs: entry.created_at_secs,
                remote_done: terminal_intent,
            };
            let owner = upload.owner_id.clone();
            if uploads.values().filter(|item: &&Entry| item.owner == owner).count()
                >= MAX_RETAINED_PER_OWNER
                || (!retired && (uploads.values().filter(|item| !item.retired).count() >= MAX_ACTIVE_UPLOADS
                    || uploads.values().filter(|item| !item.retired && item.owner == owner).count() >= MAX_UPLOADS_PER_OWNER))
            {
                bail!("Persistent SFTP checkpoints exceed account or active capacity");
            }
            uploads.insert(upload.id.clone(), Entry { owner, upload: Arc::new(Mutex::new(upload)), retired, published: true });
        }
        Ok(Self { uploads: Mutex::new(uploads), persistence: Some(store) })
    }

    /// Release expired active quota without touching the remote server or
    /// discarding cleanup metadata. Held handles protect in-flight work.
    pub fn reap_expired(&self) -> Result<usize> {
        let mut uploads = self.uploads.lock().map_err(|_| anyhow!("Upload registry poisoned"))?;
        Ok(retire_expired(&mut uploads))
    }

    fn advance(&self, id: &str, old: u64, new: u64) -> Result<()> {
        if let Some(store) = &self.persistence {
            store.advance_upload_checkpoint(id, old, new)?;
        }
        Ok(())
    }

    fn begin_terminal(&self, upload: &mut Upload) -> Result<()> {
        if upload.remote_done { bail!("Upload already terminal"); }
        if let Some(store) = &self.persistence {
            store.mark_upload_terminal(&upload.id)?;
        }
        upload.remote_done = true;
        Ok(())
    }

    fn remove_record(&self, id: &str) -> Result<()> {
        if let Some(store) = &self.persistence {
            store.remove_upload_checkpoint(id)?;
        }
        self.uploads.lock().map_err(|_| anyhow!("Upload registry poisoned"))?.remove(id);
        Ok(())
    }

    #[cfg(test)]
    fn reserve(
        &self, target: &SshTarget, username: &str, relative_path: &str,
        total_bytes: u64, expected_sha256: &str,
    ) -> Result<(String, Arc<Mutex<Upload>>)> {
        self.reserve_owned(target, username, relative_path, total_bytes, expected_sha256, "legacy-admin")
    }

    #[cfg(test)]
    fn reserve_owned(
        &self, target: &SshTarget, username: &str, relative_path: &str,
        total_bytes: u64, expected_sha256: &str, owner_id: &str,
    ) -> Result<(String, Arc<Mutex<Upload>>)> {
        self.reserve_inner(target, username, relative_path, total_bytes, expected_sha256, owner_id, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn reserve_inner(
        &self, target: &SshTarget, username: &str, relative_path: &str,
        total_bytes: u64, expected_sha256: &str, owner_id: &str, published: bool,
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
        retire_expired(&mut uploads);
        if uploads.len() >= MAX_RETAINED_UPLOADS
            || uploads.values().filter(|entry| entry.owner == owner_id).count() >= MAX_RETAINED_PER_OWNER
        {
            bail!("Retained SFTP cleanup capacity reached; authenticate and abort an expired upload");
        }
        if uploads.values().filter(|entry| !entry.retired).count() >= MAX_ACTIVE_UPLOADS {
            bail!("Too many active SFTP uploads; abort one before starting another");
        }
        if uploads.values().filter(|entry| !entry.retired && entry.owner == owner_id).count()
            >= MAX_UPLOADS_PER_OWNER {
            bail!("This WinkTerm account has reached its SFTP upload limit");
        }
        let id = Uuid::new_v4().to_string();
        if uploads.contains_key(&id) { bail!("Upload ID collision"); }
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
            restored_age: Duration::ZERO,
            created_at_secs: unix_secs()?,
            remote_done: false,
        }));
        uploads.insert(id.clone(), Entry { owner: owner_id.into(), upload: upload.clone(), retired: false, published });
        Ok((id, upload))
    }

    fn get(&self, id: &str) -> Result<Arc<Mutex<Upload>>> {
        if Uuid::parse_str(id).is_err() {
            bail!("Invalid upload identifier");
        }
        self.uploads.lock().map_err(|_| anyhow!("Upload registry poisoned"))?
            .get(id).filter(|entry| entry.published).map(|entry| entry.upload.clone())
            .ok_or_else(|| anyhow!("Upload session not found"))
    }

    // Caller holds the upload mutex. The registry never waits for it
    // while holding the registry mutex (retirement uses try_lock).
    fn ensure_current(&self, id: &str, handle: &Arc<Mutex<Upload>>) -> Result<()> {
        let uploads = self.uploads.lock().map_err(|_| anyhow!("Upload registry poisoned"))?;
        if !uploads.get(id).is_some_and(|entry| entry.published && Arc::ptr_eq(&entry.upload, handle)) {
            bail!("Upload session no longer exists");
        }
        Ok(())
    }

    fn publish(&self, id: &str, handle: &Arc<Mutex<Upload>>) -> Result<()> {
        let mut uploads = self.uploads.lock().map_err(|_| anyhow!("Upload registry poisoned"))?;
        let entry = uploads.get_mut(id).filter(|entry| !entry.published && Arc::ptr_eq(&entry.upload, handle))
            .ok_or_else(|| anyhow!("Upload reservation no longer exists"))?;
        entry.published = true;
        Ok(())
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
            .values().filter(|entry| entry.published).map(|entry| entry.upload.clone()).collect::<Vec<_>>();
        let mut statuses = Vec::new();
        for item in items {
            let upload = item.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
            if self.ensure_current(&upload.id, &item).is_ok()
                && upload.check_owner(target, username).is_ok() && upload.check_actor(actor).is_ok() {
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
        self.ensure_current(id, &state)?;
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
        let (id, upload) = self.reserve_inner(
            &target, &username, &relative_path, total_bytes, &expected_sha256, owner_id, false
        )?;
        let result = (|| -> Result<()> {
            let ssh = connect(&target, &username, &credential, store)?;
            check()?;
            let sftp = ssh.open_sftp()?;
            let final_path = resolve_new_file_parent(&sftp, &relative_path)?;
            require_missing(&sftp, &final_path)?;
            let remote_stage = remote_sibling(&final_path, &upload.lock()
                .map_err(|_| anyhow!("Upload session poisoned"))?.remote_stage_name)?;
            check()?;
            let mut stage = sftp.open_mode(
                &remote_stage,
                OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
                0o600,
                OpenType::File,
            ).context("Unable to create exclusive SFTP stage file")?;
            stage.flush()?;
            if !stage.stat()?.is_file() || checked_regular_stat(&sftp, &remote_stage)?.size != Some(0) {
                bail!("Remote stage changed during creation");
            }
            drop(stage);
            check()?;
            // Do not unlink on failure: exclusive creation does not prove
            // the path still names our file. An orphan requires inspection.
            let checkpoint = upload.lock()
                .map_err(|_| anyhow!("Upload session poisoned"))?.checkpoint();
            if let Some(store) = &self.persistence {
                store.save_upload_checkpoint(&checkpoint)?;
            }
            Ok(())
        })();
        if let Err(err) = result {
            self.remove(&id);
            return Err(err);
        }
        let status = upload.lock().map_err(|_| anyhow!("Upload session poisoned"))?.status();
        self.publish(&id, &upload)?;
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
        self.ensure_current(id, &session)?;
        check()?;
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
        let stat = checked_regular_stat(&sftp, &stage_path)?;
        if stat.size != Some(upload.offset) {
            // Crash window: SSH bytes can be durably written before the
            // SQLite offset transaction commits. Only accept a fully
            // matching retry of the entire unacknowledged chunk; never
            // silently adopt arbitrary remote data or partial writes.
            if offset == upload.offset
                && stat.size == Some(upload.offset + bytes.len() as u64)
            {
                let mut file = open_checked_regular(&sftp, &stage_path, OpenFlags::READ)?;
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
            let mut file = open_checked_regular(&sftp, &stage_path, OpenFlags::READ)?;
            file.seek(SeekFrom::Start(offset))?;
            let mut remote = vec![0; bytes.len()];
            file.read_exact(&mut remote)?;
            if remote != bytes {
                bail!("Conflicting replayed chunk");
            }
            return Ok(upload.status());
        }
        let mut writer = open_checked_regular(&sftp, &stage_path, OpenFlags::WRITE)?;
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
        let mut reader = open_checked_regular(&sftp, &stage_path, OpenFlags::READ)?;
        reader.seek(SeekFrom::Start(offset))?;
        let mut verified = vec![0; bytes.len()];
        reader.read_exact(&mut verified)?;
        if verified != bytes || checked_regular_stat(&sftp, &stage_path)?.size != Some(offset + bytes.len() as u64) {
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
        self.finish_observed(id, target, username, credential, store, actor, check, &|_| {})
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_observed(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store, actor: UploadActor<'_>,
        check: &dyn Fn() -> Result<()>, observe: &dyn Fn(bool),
    ) -> Result<UploadStatus> {
        check()?;
        credential.validate()?;
        let session = self.get(id)?;
        let mut upload = session.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        self.ensure_current(id, &session)?;
        check()?;
        upload.check_actor(actor)?;
        upload.check_identity(&target, &username)?;
        if upload.offset != upload.total_bytes {
            bail!("Upload is incomplete");
        }
        let ssh = connect(&target, &username, &credential, store)?;
        check()?;
        let sftp = ssh.open_sftp()?;
        let stage = checked_remote_stage(&sftp, &upload)?;
        if checked_regular_stat(&sftp, &stage)?.size != Some(upload.total_bytes) {
            bail!("Remote stage size changed");
        }
        let mut input = open_checked_regular(&sftp, &stage, OpenFlags::READ)?;
        let verified_stat = input.stat()?;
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
        if !same_attributes(&verified_stat, &input.stat()?)
            || !same_attributes(&verified_stat, &checked_regular_stat(&sftp, &stage)?) {
            bail!("Remote stage changed during final verification");
        }
        drop(input);
        let actual = format!("{:x}", digest.finalize());
        if total != upload.total_bytes || actual != upload.expected_sha256 {
            bail!("Final staged-file checksum did not match");
        }
        let final_path = resolve_new_file_parent(&sftp, &upload.relative_path)?;
        if remote_sibling(&final_path, &upload.remote_stage_name)?.as_os_str() != stage.as_os_str() {
            bail!("Remote staging parent changed");
        }
        if !same_attributes(&verified_stat, &checked_regular_stat(&sftp, &stage)?) {
            bail!("Remote stage changed after final verification");
        }
        require_missing(&sftp, &final_path)?;
        // Critical authorization boundary: never promote a staging file
        // after the key that initiated this request was revoked/rotated.
        // A revocation racing with the individual server-side rename
        // remains non-atomic and is documented as a residual limitation.
        check()?;
        // Important: None *defaults to OVERWRITE* in libssh2. Explicitly
        // pass no OVERWRITE flag; compliant SFTP servers refuse collisions.
        // This is NOT a guaranteed atomic no-replace operation on all servers.
        let status = upload.status();
        self.begin_terminal(&mut upload)?;
        observe(false);
        check()?;
        // Recheck after persisting intent, immediately before the remote
        // mutation. A remaining SFTP v3 TOCTOU window is unavoidable.
        if !same_attributes(&verified_stat, &checked_regular_stat(&sftp, &stage)?) {
            bail!("Remote stage changed before publication");
        }
        require_missing(&sftp, &final_path)?;
        check()?;
        sftp.rename(&stage, &final_path, Some(RenameFlags::empty()))
            .context("Remote SFTP rename failed or destination exists")?;
        observe(true);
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
        self.abort_observed(id, target, username, credential, store, actor, check, &|_| {})
    }

    #[allow(clippy::too_many_arguments)]
    fn abort_observed(
        &self, id: &str, target: SshTarget, username: String,
        credential: SshCredential, store: &Store, actor: UploadActor<'_>,
        check: &dyn Fn() -> Result<()>, observe: &dyn Fn(bool),
    ) -> Result<bool> {
        check()?;
        credential.validate()?;
        let session = self.get(id)?;
        let mut upload = session.lock().map_err(|_| anyhow!("Upload session poisoned"))?;
        self.ensure_current(id, &session)?;
        check()?;
        upload.check_actor(actor)?;
        // Even an expired session can be aborted to remove its remote stage.
        upload.check_owner(&target, &username)?;
        let ssh = connect(&target, &username, &credential, store)?;
        check()?;
        if upload.remote_done {
            // The prior mutation may or may not have succeeded remotely.
            // Authenticate, then remove metadata only. Never touch a path
            // that might have been recreated since the terminal intent.
            self.remove_record(id)?;
            return Ok(true);
        }
        let sftp = ssh.open_sftp()?;
        let remote_final = resolve_new_file_parent(&sftp, &upload.relative_path)?;
        let stage = remote_sibling(&remote_final, &upload.remote_stage_name)?;
        match sftp.lstat(&stage) {
            // If someone already deleted the staging file, clear the stale
            // checkpoint only after authenticating to the same SSH account.
            Err(err) if err.code() == ssh2::ErrorCode::SFTP(2) => {
                check()?;
                self.begin_terminal(&mut upload)?;
            }
            Err(err) => return Err(err.into()),
            Ok(_) => {
                let checked = checked_remote_stage(&sftp, &upload)?;
                let before = checked_regular_stat(&sftp, &checked)?;
                check()?;
                self.begin_terminal(&mut upload)?;
                observe(false);
                check()?;
                if !same_attributes(&before, &checked_regular_stat(&sftp, &checked)?) {
                    bail!("Remote stage changed before abort");
                }
                check()?;
                sftp.unlink(&checked)?;
                observe(true);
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
    let stage = remote_sibling(&final_path, &upload.remote_stage_name)?;
    checked_regular_stat(sftp, &stage)?;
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
            state.restored_age = UPLOAD_LIFETIME + Duration::from_secs(1);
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

#[cfg(test)]
mod retirement_tests {
    use super::*;

    #[test]
    fn retirement_skips_held_work_and_keeps_authenticated_cleanup_record() {
        let registry = UploadRegistry::default();
        let target = SshTarget { host: "example.org".into(), port: 22 };
        let (id, held) = registry.reserve_owned(&target, "remote", "one.txt", 10, &"a".repeat(64), "alice").unwrap();
        held.lock().unwrap().restored_age = UPLOAD_LIFETIME;
        assert_eq!(registry.reap_expired().unwrap(), 0);
        drop(held);
        assert_eq!(registry.reap_expired().unwrap(), 1);
        assert_eq!(registry.reap_expired().unwrap(), 0);
        let alice = UploadActor { id: "alice", is_admin: false };
        let bob = UploadActor { id: "bob", is_admin: false };
        let records = registry.list_for_actor(&target, "remote", alice).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].expires_in_seconds, 0);
        assert!(registry.list_for_actor(&target, "remote", bob).unwrap().is_empty());
        assert!(registry.status_as(&id, &target, "remote", alice).is_err());
        assert!(registry.get(&id).unwrap().lock().unwrap().check_owner(&target, "remote").is_ok());
        for name in ["two.txt", "three.txt"] {
            registry.reserve_owned(&target, "remote", name, 10, &"a".repeat(64), "alice").unwrap();
        }
        assert!(registry.reserve_owned(&target, "remote", "four.txt", 10, &"a".repeat(64), "alice").is_err());
    }

    #[test]
    fn expired_checkpoint_retention_survives_restart_and_stays_bounded() {
        let store = Arc::new(Store::in_memory().unwrap());
        let target = SshTarget { host: "example.org".into(), port: 22 };
        let registry = UploadRegistry::persistent(store.clone()).unwrap();
        for i in 0..MAX_RETAINED_PER_OWNER {
            let (_, upload) = registry.reserve_owned(&target, "remote", &format!("file-{i}"), 10, &"a".repeat(64), "alice").unwrap();
            {
                let mut entry = upload.lock().unwrap();
                entry.restored_age = UPLOAD_LIFETIME;
                entry.created_at_secs = unix_secs().unwrap() - UPLOAD_LIFETIME.as_secs() - 1;
                store.save_upload_checkpoint(&entry.checkpoint()).unwrap();
            }
            drop(upload);
            assert_eq!(registry.reap_expired().unwrap(), 1);
        }
        assert!(registry.reserve_owned(&target, "remote", "extra", 10, &"a".repeat(64), "alice").is_err());
        drop(registry);
        let restored = UploadRegistry::persistent(store.clone()).unwrap();
        assert_eq!(restored.reap_expired().unwrap(), 0);
        assert_eq!(store.list_upload_checkpoints().unwrap().len(), MAX_RETAINED_PER_OWNER);
        assert!(restored.reserve_owned(&target, "remote", "extra", 10, &"a".repeat(64), "alice").is_err());
        assert!(restored.reserve_owned(&target, "remote", "other", 10, &"a".repeat(64), "bob").is_ok());
        let id = store.list_upload_checkpoints().unwrap()[0].id.clone();
        // Simulate the metadata commit after a successful authenticated abort.
        restored.remove_record(&id).unwrap();
        assert_eq!(store.list_upload_checkpoints().unwrap().len(), MAX_RETAINED_PER_OWNER - 1);
        assert!(restored.reserve_owned(&target, "remote", "extra", 10, &"a".repeat(64), "alice").is_ok());
    }
}

#[cfg(test)]
mod publication_tests {
    use super::*;

    #[test]
    fn unpublished_reservation_counts_capacity_but_is_invisible() {
        let registry = UploadRegistry::default();
        let target = SshTarget { host: "example.org".into(), port: 22 };
        let (id, pending) = registry.reserve_inner(&target, "remote", "file", 10, &"a".repeat(64), "alice", false).unwrap();
        let actor = UploadActor { id: "alice", is_admin: false };
        assert!(registry.get(&id).is_err());
        assert!(registry.status_as(&id, &target, "remote", actor).is_err());
        assert!(registry.list_for_actor(&target, "remote", actor).unwrap().is_empty());
        registry.reserve_owned(&target, "remote", "another", 10, &"a".repeat(64), "alice").unwrap();
        assert!(registry.reserve_owned(&target, "remote", "third", 10, &"a".repeat(64), "alice").is_err());
        registry.publish(&id, &pending).unwrap();
        assert!(registry.publish(&id, &pending).is_err());
        assert!(registry.status_as(&id, &target, "remote", actor).is_ok());
    }

    #[test]
    fn queued_handle_is_rejected_after_record_removed() {
        let registry = Arc::new(UploadRegistry::default());
        let target = SshTarget { host: "example.org".into(), port: 22 };
        let (id, handle) = registry.reserve_owned(&target, "remote", "file", 10, &"a".repeat(64), "alice").unwrap();
        let mut held = handle.lock().unwrap();
        let queued = registry.get(&id).unwrap();
        let worker_registry = registry.clone();
        let worker_id = id.clone();
        let worker = std::thread::spawn(move || {
            let _guard = queued.lock().unwrap();
            worker_registry.ensure_current(&worker_id, &queued).is_err()
        });
        held.remote_done = true;
        registry.remove_record(&id).unwrap();
        drop(held);
        assert!(worker.join().unwrap());
        assert!(registry.get(&id).is_err());
    }

    #[test]
    fn completed_remote_operation_is_cleanup_only_on_metadata_failure() {
        let store = Arc::new(Store::in_memory().unwrap());
        let registry = UploadRegistry::persistent(store.clone()).unwrap();
        let target = SshTarget { host: "example.org".into(), port: 22 };
        let (id, handle) = registry.reserve_owned(&target, "remote", "file", 10, &"a".repeat(64), "alice").unwrap();
        let mut upload = handle.lock().unwrap();
        store.save_upload_checkpoint(&upload.checkpoint()).unwrap();
        // Persist intent before simulating a remote rename/unlink whose
        // outcome is unknown, or whose metadata cleanup subsequently fails.
        registry.begin_terminal(&mut upload).unwrap();
        assert!(upload.check_identity(&target, "remote").is_err());
        assert_eq!(upload.status().expires_in_seconds, 0);
        drop(upload);
        drop(handle);
        assert_eq!(registry.reap_expired().unwrap(), 1);
        assert!(registry.status(&id, &target, "remote").is_err());
        assert_eq!(registry.list_for(&target, "remote").unwrap().len(), 1);
        assert_eq!(store.list_upload_checkpoints().unwrap().len(), 1);
        assert!(store.advance_upload_checkpoint(&id, 0, 1).is_err());
        assert!(store.mark_upload_terminal(&id).is_err());
        // Rebuild the registry exactly as startup does: terminal rows
        // must remain cleanup-only, without consuming active quota.
        drop(registry);
        let restored = UploadRegistry::persistent(store.clone()).unwrap();
        assert_eq!(restored.reap_expired().unwrap(), 0);
        assert!(restored.status(&id, &target, "remote").is_err());
        assert_eq!(restored.list_for(&target, "remote").unwrap()[0].expires_in_seconds, 0);
        assert!(restored.get(&id).unwrap().lock().unwrap().remote_done);
        for path in ["second", "third"] {
            restored.reserve_owned(&target, "remote", path, 10, &"a".repeat(64), "alice").unwrap();
        }
        restored.remove_record(&id).unwrap();
        assert!(store.list_upload_checkpoints().unwrap().is_empty());
    }

    #[test]
    fn failed_intent_does_not_allow_remote_mutation() {
        let store = Arc::new(Store::in_memory().unwrap());
        let registry = UploadRegistry::persistent(store.clone()).unwrap();
        let target = SshTarget { host: "example.org".into(), port: 22 };
        let (_, handle) = registry.reserve_owned(&target, "remote", "file", 10, &"a".repeat(64), "alice").unwrap();
        let mut upload = handle.lock().unwrap();
        // A missing durable row must reject the intent before any SFTP call.
        assert!(registry.begin_terminal(&mut upload).is_err());
        assert!(!upload.remote_done);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod terminal_crash_tests {
    use super::*;
    use std::{env, fs, process::{Child, Command, Stdio}, thread};
    use zeroize::Zeroizing;

    const TEST: &str = "sftp_chunk::terminal_crash_tests::real_terminal_crash_recovery";
    const USER: &str = "winktermtest";
    const PAYLOAD: &[u8] = b"durable remote terminal intent fixture";
    const SENTINEL: &[u8] = b"replacement stage must survive metadata-only abort";

    struct KillChild(Child);
    impl Drop for KillChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn credential() -> SshCredential {
        SshCredential::Password(Zeroizing::new(env::var("WINKTERM_SSH_E2E_PASSWORD").unwrap()))
    }

    fn read_remote(sftp: &ssh2::Sftp, path: &Path) -> Vec<u8> {
        let mut result = Vec::new();
        sftp.open(path).unwrap().read_to_end(&mut result).unwrap();
        result
    }

    fn assert_absent(sftp: &ssh2::Sftp, path: &Path) {
        assert!(matches!(sftp.lstat(path), Err(err) if err.code() == ssh2::ErrorCode::SFTP(2)));
    }

    #[test]
    fn real_terminal_stage_replacement_is_rejected() {
        if env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") { return; }
        let target = SshTarget { host: "127.0.0.1".into(), port: 23222 };
        let store = Arc::new(Store::in_memory().unwrap());
        let observed = crate::ssh::probe_host(target.clone()).unwrap();
        assert_eq!(observed.fingerprint_sha256, env::var("WINKTERM_SSH_E2E_FINGERPRINT").unwrap());
        store.pin_ssh_host_key(&observed).unwrap();
        let ssh = connect(&target, USER, &credential(), &store).unwrap();
        let sftp = ssh.open_sftp().unwrap();
        let registry = UploadRegistry::persistent(store.clone()).unwrap();
        let hash = format!("{:x}", Sha256::digest(PAYLOAD));
        for finish in [true, false] {
            let name = format!("terminal-replacement-{}.bin", Uuid::new_v4());
            let status = registry.start(target.clone(), USER.into(), credential(), name.clone(),
                PAYLOAD.len() as u64, hash.clone(), &store).unwrap();
            let id = status.upload_id;
            registry.write(&id, target.clone(), USER.into(), credential(), 0,
                &STANDARD.encode(PAYLOAD), &hash, &store).unwrap();
            let stage = std::path::PathBuf::from(format!("/home/{USER}/.winkterm-upload-{id}.part"));
            let final_path = std::path::PathBuf::from(format!("/home/{USER}/{name}"));
            let replace = |completed: bool| {
                assert!(!completed, "unexpected remote mutation");
                sftp.unlink(&stage).unwrap();
                let mut file = sftp.open_mode(&stage, OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
                    0o600, OpenType::File).unwrap();
                file.write_all(SENTINEL).unwrap();
                file.flush().unwrap();
            };
            let failed = if finish {
                registry.finish_observed(&id, target.clone(), USER.into(), credential(), &store,
                    UploadActor::legacy(), &|| Ok(()), &replace).is_err()
            } else {
                registry.abort_observed(&id, target.clone(), USER.into(), credential(), &store,
                    UploadActor::legacy(), &|| Ok(()), &replace).is_err()
            };
            assert!(failed);
            assert_eq!(read_remote(&sftp, &stage), SENTINEL);
            assert_absent(&sftp, &final_path);
            assert!(store.list_upload_checkpoint_states().unwrap()[0].1);
            assert!(registry.abort(&id, target.clone(), USER.into(), credential(), &store).unwrap());
            assert!(store.list_upload_checkpoints().unwrap().is_empty());
            assert_eq!(read_remote(&sftp, &stage), SENTINEL);
            sftp.unlink(&stage).unwrap();
        }
    }

    #[test]
    fn real_terminal_crash_recovery() {
        if env::var("WINKTERM_SSH_E2E").ok().as_deref() != Some("1") {
            return;
        }
        let target = SshTarget { host: "127.0.0.1".into(), port: 23222 };
        if let Ok(phase) = env::var("WINKTERM_TEST_TERMINAL_CRASH_PHASE") {
            let root = std::path::PathBuf::from(env::var_os("WINKTERM_TEST_TERMINAL_CRASH_DIR").unwrap());
            let id = env::var("WINKTERM_TEST_TERMINAL_CRASH_ID").unwrap();
            let store = Arc::new(Store::open(&root.join("upload.sqlite3")).unwrap());
            let registry = UploadRegistry::persistent(store.clone()).unwrap();
            let after = phase.ends_with("-after");
            let observe = |completed: bool| {
                if completed == after {
                    fs::write(root.join("ready.tmp"), b"ready").unwrap();
                    fs::rename(root.join("ready.tmp"), root.join("ready")).unwrap();
                    // Parent kills this process, not a cooperative drop.
                    // A deadline avoids hanging CI if the parent fails.
                    thread::sleep(Duration::from_secs(30));
                    panic!("crash fixture was not terminated");
                }
            };
            if phase.starts_with("finish-") {
                registry.finish_observed(&id, target, USER.into(), credential(), &store,
                    UploadActor::legacy(), &|| Ok(()), &observe).unwrap();
            } else {
                assert!(phase.starts_with("abort-"));
                registry.abort_observed(&id, target, USER.into(), credential(), &store,
                    UploadActor::legacy(), &|| Ok(()), &observe).unwrap();
            }
            panic!("crash observation was not reached");
        }

        for phase in ["finish-before", "finish-after", "abort-before", "abort-after"] {
            let root = env::temp_dir().join(format!("winkterm-terminal-crash-{}", Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            let _scratch = Scratch(root.clone());
            let db = root.join("upload.sqlite3");
            let store = Arc::new(Store::open(&db).unwrap());
            let observed = crate::ssh::probe_host(target.clone()).unwrap();
            assert_eq!(observed.fingerprint_sha256, env::var("WINKTERM_SSH_E2E_FINGERPRINT").unwrap());
            store.pin_ssh_host_key(&observed).unwrap();
            let registry = UploadRegistry::persistent(store.clone()).unwrap();
            let name = format!("terminal-crash-{}.bin", Uuid::new_v4());
            let hash = format!("{:x}", Sha256::digest(PAYLOAD));
            let status = registry.start(target.clone(), USER.into(), credential(),
                name.clone(), PAYLOAD.len() as u64, hash.clone(), &store).unwrap();
            let id = status.upload_id;
            registry.write(&id, target.clone(), USER.into(), credential(), 0,
                &STANDARD.encode(PAYLOAD), &hash, &store).unwrap();
            let stage = std::path::PathBuf::from(format!("/home/{USER}/.winkterm-upload-{id}.part"));
            let final_path = std::path::PathBuf::from(format!("/home/{USER}/{name}"));
            drop(registry);
            drop(store);

            let mut child = KillChild(Command::new(env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture"])
                .env("WINKTERM_TEST_TERMINAL_CRASH_PHASE", phase)
                .env("WINKTERM_TEST_TERMINAL_CRASH_DIR", &root)
                .env("WINKTERM_TEST_TERMINAL_CRASH_ID", &id)
                .stdin(Stdio::null()).spawn().unwrap());
            let deadline = Instant::now() + Duration::from_secs(20);
            while !root.join("ready").exists() {
                assert!(child.0.try_wait().unwrap().is_none(), "child exited before {phase}");
                assert!(Instant::now() < deadline, "child did not reach {phase}");
                thread::sleep(Duration::from_millis(25));
            }
            child.0.kill().unwrap();
            assert!(!child.0.wait().unwrap().success());

            // Reopen the actual on-disk WAL database after SIGKILL.
            let store = Arc::new(Store::open(&db).unwrap());
            let states = store.list_upload_checkpoint_states().unwrap();
            assert_eq!(states.len(), 1);
            assert_eq!(states[0].0.id, id);
            assert!(states[0].1);
            let registry = UploadRegistry::persistent(store.clone()).unwrap();
            assert!(registry.status(&id, &target, USER).is_err());
            assert_eq!(registry.list_for(&target, USER).unwrap()[0].expires_in_seconds, 0);
            assert!(registry.write(&id, target.clone(), USER.into(), credential(), 0,
                &STANDARD.encode(PAYLOAD), &hash, &store).is_err());
            assert!(registry.finish(&id, target.clone(), USER.into(), credential(), &store).is_err());

            let ssh = connect(&target, USER, &credential(), &store).unwrap();
            let sftp = ssh.open_sftp().unwrap();
            if phase.ends_with("-before") {
                assert_eq!(read_remote(&sftp, &stage), PAYLOAD);
                assert_absent(&sftp, &final_path);
            } else {
                assert_absent(&sftp, &stage);
                if phase.starts_with("finish-") {
                    assert_eq!(read_remote(&sftp, &final_path), PAYLOAD);
                } else {
                    assert_absent(&sftp, &final_path);
                }
            }

            // Independently recreate the old stage path to prove abort
            // of an uncertain checkpoint can never delete a replacement.
            if phase.ends_with("-before") { sftp.unlink(&stage).unwrap(); }
            let mut file = sftp.open_mode(&stage, OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
                0o600, OpenType::File).unwrap();
            file.write_all(SENTINEL).unwrap();
            file.flush().unwrap();
            drop(file);
            assert!(registry.abort(&id, target.clone(), USER.into(), credential(), &store).unwrap());
            assert!(store.list_upload_checkpoints().unwrap().is_empty());
            assert_eq!(read_remote(&sftp, &stage), SENTINEL);
            if phase == "finish-after" {
                assert_eq!(read_remote(&sftp, &final_path), PAYLOAD);
                sftp.unlink(&final_path).unwrap();
            } else {
                assert_absent(&sftp, &final_path);
            }
            sftp.unlink(&stage).unwrap();
            println!("PASS terminal intent SIGKILL recovery: {phase}");
        }
    }
}
